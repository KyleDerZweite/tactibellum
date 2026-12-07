//! Counter recommendations and a synthetic fight estimate for manually entered armies.

use std::collections::{BTreeMap, BTreeSet};

use tb_domain::catalog::UnitReferenceData;
use tb_domain::{
    BoardUnit, FightResult, MatchSnapshot, PatchData, PatchTech, PlayerRoundState, RoundSnapshot,
    UnitStatus,
};

use crate::armory::{ArmoryUnit, roster};
use crate::counter_matrix::{CounterMatrix, MAX_SCORE, Placement, Timing};
use crate::counters::{Army, MAX_SQUADS, matchup};
use crate::metrics::unit_value;
use crate::{CounterRecommendation, SurrogateModel, analyze_matchup_tech};

pub type UnitId = u32;
pub type LiveArmy = Vec<(UnitId, u32, u8)>;
pub type LiveLoadout = BTreeMap<UnitId, Vec<u32>>;

/// Bound the quadratic fight simulation for interactive use.
pub const SIM_SQUADS_PER_SIDE: usize = 96;

/// Most counters returned for one enemy army.
pub const MAX_COUNTERS: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub struct LiveCounter {
    pub unit_id: UnitId,
    pub unit_name: String,
    /// Supply-weighted counter score, 0 to 5.
    pub fit: f64,
    /// `fit` as a percentage of a hard counter to the whole army.
    pub eff_pct: f64,
    /// `eff_pct` per 100 supply spent on one squad.
    pub val_per_100: f64,
    /// From the curated matrix for the enemy unit this answers best.
    pub placement: Option<Placement>,
    pub timing: Option<Timing>,
    pub reason: String,
}

/// A unit not to build into the selected enemy army.
#[derive(Debug, Clone, PartialEq)]
pub struct AvoidRecommendation {
    pub unit_id: UnitId,
    pub unit_name: String,
    /// Reason against the enemy unit with the most supply.
    pub reason: String,
    /// Enemy units that punish it, most supply first.
    pub enemy_names: Vec<String>,
    /// Percent of enemy supply that punishes it.
    pub share_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveTechRecommendation {
    pub recommendation: CounterRecommendation,
    /// None means the slot configuration is unknown.
    pub equipped: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnemyCounterTech {
    pub unit_name: String,
    pub tech_name: String,
    pub equipped: bool,
}

impl EnemyCounterTech {
    pub fn note(&self) -> String {
        if self.equipped {
            format!("Enemy {} can buy {}", self.unit_name, self.tech_name)
        } else {
            format!("Enemy {} has no {}", self.unit_name, self.tech_name)
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct LiveEvaluation {
    pub counters: Vec<LiveCounter>,
    pub avoid: Vec<AvoidRecommendation>,
    pub tech_recommendations: Vec<LiveTechRecommendation>,
    pub enemy_techs: Vec<EnemyCounterTech>,
    pub round_win_prob: Option<f64>,
    /// Side 0 is your army. With a probability and no winner, both sides survived or both fell.
    pub sim_winner: Option<usize>,
    pub sim_value_diff: Option<f64>,
    pub simulation_over_limit: bool,
}

/// Fewest decided rounds before a replay matchup is shown.
pub const MIN_EMPIRICAL_ROUNDS: u32 = 3;

/// Round results of one unit against a set of enemy units in loaded replays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmpiricalMatchup {
    /// Laplace-smoothed round win rate, 0 to 1.
    pub win_rate: f64,
    /// `win_rate` minus 50%, in percentage points.
    pub delta_pct: f64,
    pub rounds: u32,
}

/// Unit types on each side of decided 1v1 rounds in loaded replays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayMatchupIndex {
    /// (winner unit types, loser unit types), each sorted and deduplicated.
    rounds: Vec<(Vec<UnitId>, Vec<UnitId>)>,
}

impl ReplayMatchupIndex {
    pub fn from_snapshots<'a>(snapshots: impl IntoIterator<Item = &'a MatchSnapshot>) -> Self {
        let mut index = Self::default();
        for snapshot in snapshots {
            if !snapshot.is_one_vs_one() {
                continue;
            }
            let ids = [&snapshot.meta.players[0].id, &snapshot.meta.players[1].id];
            for round in &snapshot.rounds {
                let Some(outcome) = &round.outcome else {
                    continue;
                };
                let result = |id: &str| outcome.player(id).and_then(|p| p.result);
                let (winner, loser) = match (result(ids[0]), result(ids[1])) {
                    (Some(FightResult::Win), Some(FightResult::Lose)) => (ids[0], ids[1]),
                    (Some(FightResult::Lose), Some(FightResult::Win)) => (ids[1], ids[0]),
                    _ => continue,
                };
                let units = |id: &str| -> Vec<UnitId> {
                    round.players.get(id).map_or_else(Vec::new, |state| {
                        state
                            .units
                            .iter()
                            .filter_map(|unit| unit.unit_id.parse().ok())
                            .collect()
                    })
                };
                index.record_round(units(winner), units(loser));
            }
        }
        index
    }

    /// Add one decided round. Each unit type counts once per side.
    pub fn record_round(&mut self, mut winner: Vec<UnitId>, mut loser: Vec<UnitId>) {
        for side in [&mut winner, &mut loser] {
            side.sort_unstable();
            side.dedup();
        }
        if !winner.is_empty() && !loser.is_empty() {
            self.rounds.push((winner, loser));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rounds.is_empty()
    }

    /// Rounds where `candidate` fought any of `enemy_units`, or `None` below
    /// [`MIN_EMPIRICAL_ROUNDS`].
    pub fn empirical_delta(
        &self,
        candidate: UnitId,
        enemy_units: &[UnitId],
    ) -> Option<EmpiricalMatchup> {
        let faces = |side: &[UnitId]| enemy_units.iter().any(|id| side.binary_search(id).is_ok());
        let has = |side: &[UnitId]| side.binary_search(&candidate).is_ok();
        let (mut wins, mut rounds) = (0u32, 0u32);
        for (winner, loser) in &self.rounds {
            if has(winner) && faces(loser) {
                wins += 1;
                rounds += 1;
            } else if has(loser) && faces(winner) {
                rounds += 1;
            }
        }
        if rounds < MIN_EMPIRICAL_ROUNDS {
            return None;
        }
        let win_rate = (f64::from(wins) + 1.0) / (f64::from(rounds) + 2.0);
        Some(EmpiricalMatchup {
            win_rate,
            delta_pct: (win_rate - 0.5) * 100.0,
            rounds,
        })
    }
}

/// Catalog anti-air upgrades and the specialized air damage upgrade, which retains base targeting.
pub fn is_air_counter_tech(tech: &PatchTech) -> bool {
    tech.name == "Aerial Specialization" || tech.added_roles.iter().any(|role| role == "anti-air")
}

/// Rank responses to the selected army and estimate the fight with default formations.
/// Loadouts describe available techs. The simulation uses base stats because loadouts do
/// not record which upgrades were purchased.
pub fn evaluate_live_calculator(
    enemy_units: &[(UnitId, u32, u8)],
    own_units: &[(UnitId, u32, u8)],
    enemy_loadout: Option<&LiveLoadout>,
    own_loadout: Option<&LiveLoadout>,
) -> LiveEvaluation {
    let patch = PatchData::bundled();
    let refs = UnitReferenceData::bundled();
    let mut enemy = build_state("enemy", enemy_units, patch);
    let mut own = build_state("own", own_units, patch);
    let mut report = LiveEvaluation::default();
    if enemy.units.is_empty() {
        return report;
    }

    let mut army = Army::new();
    for unit in &enemy.units {
        *army.entry(unit.unit_id.clone()).or_default() += 1;
    }
    let mut air_gaps = BTreeSet::new();
    let mut air_upgrades = BTreeSet::new();
    if let Some(loadout) = enemy_loadout {
        for id in army.keys() {
            let unit = &patch.units[id];
            let techs = unit
                .techs
                .iter()
                .filter(|(_, tech)| is_air_counter_tech(tech));
            for (tech_id, tech) in techs {
                let equipped = tech_is_equipped(loadout, id, tech_id);
                if equipped {
                    air_upgrades.insert(id.as_str());
                } else {
                    air_gaps.insert(id.as_str());
                }
                report.enemy_techs.push(EnemyCounterTech {
                    unit_name: unit.name.clone(),
                    tech_name: tech.name.clone(),
                    equipped,
                });
            }
        }
    }

    let tech_report = analyze_matchup_tech(&own, &enemy, patch);
    let roster = roster(patch, refs);
    let enemies: Vec<(&ArmoryUnit<'_>, f64)> = roster
        .iter()
        .filter_map(|unit| {
            let count = *army.get(&unit.unit.id)?;
            Some((unit, unit.unit.cost * f64::from(count)))
        })
        .collect();
    let supply: f64 = enemies.iter().map(|(_, spend)| spend).sum();
    if supply <= 0.0 {
        return report;
    }
    let matrix = CounterMatrix::bundled();
    let suppressed = |id: &str| tech_report.suppressed_units.iter().any(|(s, _)| s == id);
    let mut counters: Vec<LiveCounter> = roster
        .iter()
        .filter(|unit| unit.unit.cost > 0.0 && !suppressed(&unit.unit.id))
        .filter_map(|candidate| {
            // (weighted score, reason, placement, timing) of the best-answered enemy unit.
            let mut best: Option<(f64, String, Option<Placement>, Option<Timing>)> = None;
            let mut weighted = 0.0;
            for &(target, spend) in &enemies {
                let target_id = target.unit.id.as_str();
                let (mut score, reason, placement, timing) = if matrix.covers(target_id) {
                    if matrix.avoid(target_id, &candidate.unit.id).is_some() {
                        continue;
                    }
                    match matrix.counter(target_id, &candidate.unit.id) {
                        Some(c) => (
                            i16::from(c.score),
                            c.reason.clone(),
                            Some(c.placement),
                            Some(c.timing),
                        ),
                        None => (0, String::new(), None, None),
                    }
                } else {
                    let m = matchup(candidate, target);
                    (i16::from(m.fit.max(0)), m.reason, None, None)
                };
                if candidate.unit.is_air && candidate.reaches(target) {
                    if air_upgrades.contains(target_id) {
                        score -= 1;
                    } else if air_gaps.contains(target_id) {
                        score += 1;
                    }
                }
                let score = f64::from(score.clamp(0, i16::from(MAX_SCORE)));
                if score <= 0.0 {
                    continue;
                }
                weighted += score * spend;
                let reason = if reason.is_empty() {
                    format!("{} lacks anti-air upgrades", target.unit.name)
                } else {
                    reason
                };
                if best.as_ref().is_none_or(|(w, ..)| score * spend > *w) {
                    best = Some((score * spend, reason, placement, timing));
                }
            }
            let (_, reason, placement, timing) = best?;
            let fit = weighted / supply;
            let eff_pct = fit / f64::from(MAX_SCORE) * 100.0;
            Some(LiveCounter {
                unit_id: candidate.unit.id.parse().ok()?,
                unit_name: candidate.unit.name.clone(),
                fit,
                eff_pct,
                val_per_100: eff_pct * 100.0 / candidate.unit.cost,
                placement,
                timing,
                reason,
            })
        })
        .collect();
    counters.sort_by(|a, b| {
        b.eff_pct
            .total_cmp(&a.eff_pct)
            .then(b.val_per_100.total_cmp(&a.val_per_100))
            .then_with(|| a.unit_name.cmp(&b.unit_name))
    });
    counters.truncate(MAX_COUNTERS);
    report.counters = counters;
    report.avoid = avoid_recommendations(&enemies, supply, matrix, patch);

    report.tech_recommendations = tech_report
        .recommendations
        .into_iter()
        .filter_map(|recommendation| {
            let name = recommendation.suggested_tech.as_ref()?;
            let (tech_id, _) = patch
                .unit(&recommendation.unit_id)?
                .techs
                .iter()
                .find(|(_, tech)| &tech.name == name)?;
            let equipped = own_loadout
                .map(|loadout| tech_is_equipped(loadout, &recommendation.unit_id, tech_id));
            Some(LiveTechRecommendation {
                recommendation,
                equipped,
            })
        })
        .collect();
    report
        .tech_recommendations
        .sort_by_key(|tech| tech.equipped == Some(false));
    if own.units.is_empty() {
        return report;
    }
    report.simulation_over_limit = own.units.len().max(enemy.units.len()) > SIM_SQUADS_PER_SIDE;
    if !report.simulation_over_limit {
        position_army(&mut own, -1.0, patch);
        position_army(&mut enemy, 1.0, patch);
        let round = RoundSnapshot {
            round_number: 1,
            players: BTreeMap::from([
                (own.player_id.clone(), own),
                (enemy.player_id.clone(), enemy),
            ]),
            outcome: None,
        };
        if let Some((probability, outcome)) =
            SurrogateModel::baseline().predict_round_win(&round, "own", "enemy", patch)
        {
            report.round_win_prob = Some(probability);
            report.sim_winner = outcome.winner;
            report.sim_value_diff = Some(outcome.p0_remaining_value - outcome.p1_remaining_value);
        }
    }
    report
}

fn avoid_recommendations(
    enemies: &[(&ArmoryUnit<'_>, f64)],
    supply: f64,
    matrix: &CounterMatrix,
    patch: &PatchData,
) -> Vec<AvoidRecommendation> {
    let mut by_enemy: Vec<_> = enemies.to_vec();
    by_enemy.sort_by(|a, b| b.1.total_cmp(&a.1));
    // Unit ID -> (punishing spend, reason, enemy names).
    let mut grouped = BTreeMap::<&str, (f64, &str, Vec<String>)>::new();
    for (enemy, spend) in by_enemy {
        let Some(entry) = matrix.units.get(&enemy.unit.id) else {
            continue;
        };
        for avoid in &entry.avoid {
            let group = grouped.entry(avoid.unit.as_str()).or_insert((
                0.0,
                avoid.reason.as_str(),
                Vec::new(),
            ));
            group.0 += spend;
            group.2.push(enemy.unit.name.clone());
        }
    }
    let mut avoid: Vec<_> = grouped
        .into_iter()
        .filter_map(|(id, (spend, reason, enemy_names))| {
            Some(AvoidRecommendation {
                unit_id: id.parse().ok()?,
                unit_name: patch.unit(id)?.name.clone(),
                reason: reason.to_owned(),
                enemy_names,
                share_pct: spend / supply * 100.0,
            })
        })
        .collect();
    avoid.sort_by(|a, b| {
        b.share_pct
            .total_cmp(&a.share_pct)
            .then_with(|| a.unit_name.cmp(&b.unit_name))
    });
    avoid
}

fn position_army(state: &mut PlayerRoundState, direction: f64, patch: &PatchData) {
    let mut ranks = [0u32; 3];
    for squad in &mut state.units {
        let unit = &patch.units[&squad.unit_id];
        let range = unit.range.unwrap_or_default();
        let rank = if unit.has_role("chaff") || range < 60.0 {
            0
        } else if range < 110.0 {
            1
        } else {
            2
        };
        let index = ranks[rank];
        ranks[rank] += 1;
        // Start on the centre lane, then alternate out to either side in each rank.
        let column = index % 17;
        let offset = f64::from(column.div_ceil(2)) * 16.0;
        squad.x = if column.is_multiple_of(2) {
            -offset
        } else {
            offset
        };
        squad.y = direction * (35.0 + rank as f64 * 80.0 + f64::from(index / 17) * 13.0);
    }
    state.estimated_army_value = state.units.iter().map(|unit| unit_value(unit, patch)).sum();
}

fn tech_is_equipped(loadout: &LiveLoadout, unit_id: &str, tech_id: &str) -> bool {
    unit_id
        .parse::<UnitId>()
        .ok()
        .and_then(|id| loadout.get(&id))
        .is_some_and(|techs| tech_id.parse().is_ok_and(|id| techs.contains(&id)))
}

fn build_state(id: &str, army: &[(UnitId, u32, u8)], patch: &PatchData) -> PlayerRoundState {
    let mut counts = BTreeMap::<UnitId, u32>::new();
    let mut units = Vec::new();
    for &(unit_id, count, level) in army {
        let unit_id_str = unit_id.to_string();
        if patch.unit(&unit_id_str).is_none() {
            continue;
        }
        let total = counts.entry(unit_id).or_default();
        let count = count.min(MAX_SQUADS - *total);
        *total += count;
        for _ in 0..count {
            units.push(BoardUnit {
                instance_id: units.len().to_string(),
                unit_id: unit_id_str.clone(),
                level: level.clamp(1, 9),
                x: 0.0,
                y: 0.0,
                orientation: None,
                position_known: true,
                tech_ids: Vec::new(),
                item_id: None,
                status: UnitStatus::New,
            });
        }
    }
    PlayerRoundState {
        player_id: id.to_owned(),
        specialist_id: None,
        active_officer_ids: Vec::new(),
        supply_spent: 0.0,
        checkpoint_supply: None,
        supply_available: None,
        estimated_army_value: 0.0,
        deployments_used: 0,
        reactor_hp: None,
        unlocked_units: Vec::new(),
        active_spells: Vec::new(),
        tower_upgrades: Vec::new(),
        devices: Vec::new(),
        units,
        removed_units: Vec::new(),
        actions: Vec::new(),
    }
}
