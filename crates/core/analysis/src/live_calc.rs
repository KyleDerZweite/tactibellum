//! Counter recommendations and a synthetic fight estimate for manually entered armies.

use std::collections::{BTreeMap, BTreeSet};

use tb_domain::catalog::UnitReferenceData;
use tb_domain::{
    BoardUnit, FightResult, MatchSnapshot, PatchData, PatchTech, PlayerRoundState, RoundSnapshot,
    UnitStatus,
};

use crate::armory::{ArmoryUnit, roster};
use crate::counter_matrix::{CounterMatrix, MAX_SCORE, Placement, Timing};
use crate::counters::{MAX_SQUADS, matchup};
use crate::metrics::unit_value;
use crate::{CounterRecommendation, SurrogateModel, analyze_matchup_tech};

pub type UnitId = u32;
pub type LiveArmy = Vec<(UnitId, u32, u8)>;
pub type LiveLoadout = BTreeMap<UnitId, Vec<u32>>;

/// One squad on either side of the calculator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveSquadInput {
    pub unit_id: UnitId,
    pub level: u8,
    /// Board position in game coordinates, when known.
    pub position: Option<(f64, f64)>,
    /// `position` is a layout estimate rather than a logged or manual placement.
    pub estimated: bool,
}

/// One side of the calculator: squads plus what is known about its techs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveSide {
    pub squads: Vec<LiveSquadInput>,
    /// Techs the player brought into the match, by unit.
    pub loadout: Option<LiveLoadout>,
    /// Techs the player bought this match, by unit.
    pub bought_techs: LiveLoadout,
}

impl LiveSide {
    /// Squads without positions from `(unit, count, level)` entries.
    pub fn from_army(army: &[(UnitId, u32, u8)], loadout: Option<&LiveLoadout>) -> Self {
        Self {
            squads: army
                .iter()
                .flat_map(|&(unit_id, count, level)| {
                    std::iter::repeat_n(
                        LiveSquadInput {
                            unit_id,
                            level,
                            position: None,
                            estimated: false,
                        },
                        count as usize,
                    )
                })
                .collect(),
            loadout: loadout.cloned(),
            bought_techs: LiveLoadout::new(),
        }
    }
}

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
    /// Enemy unit this answers best.
    pub target_name: String,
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
    /// Bought this match. Implies `equipped`.
    pub bought: bool,
}

impl EnemyCounterTech {
    pub fn note(&self) -> String {
        if self.bought {
            format!("Enemy {} bought {}", self.unit_name, self.tech_name)
        } else if self.equipped {
            format!("Enemy {} can buy {}", self.unit_name, self.tech_name)
        } else {
            format!("Enemy {} has no {}", self.unit_name, self.tech_name)
        }
    }
}

/// Ranked responses to one enemy army, shared by Live, Counter and replay analysis.
#[derive(Debug, Default, PartialEq)]
pub struct CounterRanking {
    pub counters: Vec<LiveCounter>,
    pub avoid: Vec<AvoidRecommendation>,
    pub enemy_techs: Vec<EnemyCounterTech>,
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
    /// Positions the fight estimate used.
    pub sim_positions: SimPositions,
}

/// Where the fight estimate placed the squads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SimPositions {
    /// Default formations, because some squad had no position.
    #[default]
    DefaultFormations,
    /// Board positions, some of them estimated for unplaced squads.
    Mixed,
    /// Logged or manually placed positions only.
    Exact,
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

/// The enemy unit a candidate answers best, by weighted score.
struct BestTarget<'a> {
    weight: f64,
    name: &'a str,
    reason: String,
    placement: Option<Placement>,
    timing: Option<Timing>,
}

/// Rank responses to an enemy army. Squads weigh by level-scaled value. Bought techs come
/// from `tech_ids`; `loadout` adds what the enemy could still buy.
pub fn rank_counters(
    enemy: &PlayerRoundState,
    suppressed: &[String],
    loadout: Option<&LiveLoadout>,
    patch: &PatchData,
) -> CounterRanking {
    let refs = UnitReferenceData::bundled();
    let mut ranking = CounterRanking::default();
    // Unit ID -> (squads, level-scaled value, bought tech IDs).
    let mut army = BTreeMap::<&str, (u32, f64, BTreeSet<&str>)>::new();
    for unit in &enemy.units {
        if patch.unit(&unit.unit_id).is_none() {
            continue;
        }
        let entry = army.entry(unit.unit_id.as_str()).or_default();
        entry.0 += 1;
        entry.1 += unit_value(unit, patch);
        entry.2.extend(unit.tech_ids.iter().map(String::as_str));
    }

    // Enemy unit ID -> score change for air candidates that reach it.
    let mut air_adjustment = BTreeMap::<&str, (i16, String)>::new();
    for (&id, (_, _, bought)) in &army {
        let unit = &patch.units[id];
        for (tech_id, tech) in unit
            .techs
            .iter()
            .filter(|(_, tech)| is_air_counter_tech(tech))
        {
            let bought = bought.contains(tech_id.as_str());
            let equipped = bought || loadout.is_some_and(|l| tech_is_equipped(l, id, tech_id));
            if !bought && loadout.is_none() {
                continue;
            }
            let tech_note = EnemyCounterTech {
                unit_name: unit.name.clone(),
                tech_name: tech.name.clone(),
                equipped,
                bought,
            };
            let adjustment = match (bought, equipped) {
                (true, _) => -2,
                (false, true) => -1,
                (false, false) => 1,
            };
            let current = air_adjustment.entry(id).or_insert((0, String::new()));
            // A bought or equipped upgrade outweighs a missing one on the same unit.
            if current.1.is_empty() || adjustment < current.0 {
                *current = (adjustment, tech_note.note());
            }
            ranking.enemy_techs.push(tech_note);
        }
    }
    ranking
        .enemy_techs
        .sort_by_key(|tech| (!tech.bought, !tech.equipped));

    let roster = roster(patch, refs);
    let enemies: Vec<(&ArmoryUnit<'_>, f64)> = roster
        .iter()
        .filter_map(|unit| Some((unit, army.get(unit.unit.id.as_str())?.1)))
        .collect();
    let supply: f64 = enemies.iter().map(|(_, spend)| spend).sum();
    if supply <= 0.0 {
        return ranking;
    }
    let matrix = CounterMatrix::bundled();
    let mut counters: Vec<LiveCounter> = roster
        .iter()
        .filter(|unit| unit.unit.cost > 0.0 && !suppressed.contains(&unit.unit.id))
        .filter_map(|candidate| {
            let mut best: Option<BestTarget<'_>> = None;
            let mut weighted = 0.0;
            for &(target, spend) in &enemies {
                let target_id = target.unit.id.as_str();
                let (mut score, mut reason, placement, timing) = if matrix.covers(target_id) {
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
                if candidate.unit.is_air
                    && candidate.reaches(target)
                    && let Some((adjustment, note)) = air_adjustment.get(target_id)
                {
                    score += adjustment;
                    if reason.is_empty() || *adjustment < 0 {
                        reason = if reason.is_empty() {
                            note.clone()
                        } else {
                            format!("{reason}. {note}")
                        };
                    }
                }
                let score = f64::from(score.clamp(0, i16::from(MAX_SCORE)));
                if score <= 0.0 {
                    continue;
                }
                weighted += score * spend;
                if best.as_ref().is_none_or(|best| score * spend > best.weight) {
                    best = Some(BestTarget {
                        weight: score * spend,
                        name: &target.unit.name,
                        reason,
                        placement,
                        timing,
                    });
                }
            }
            let BestTarget {
                name: target_name,
                reason,
                placement,
                timing,
                ..
            } = best?;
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
                target_name: target_name.to_owned(),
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
    ranking.counters = counters;
    ranking.avoid = avoid_recommendations(&enemies, supply, matrix, patch);
    ranking
}

/// Rank responses to the enemy side and estimate the fight. The estimate uses the given
/// positions, exact or estimated, when every squad has one and default formations otherwise.
pub fn evaluate_live(enemy_side: &LiveSide, own_side: &LiveSide) -> LiveEvaluation {
    let patch = PatchData::bundled();
    let mut enemy = build_state("enemy", enemy_side, patch);
    let mut own = build_state("own", own_side, patch);
    let mut report = LiveEvaluation::default();
    if enemy.units.is_empty() {
        return report;
    }
    let tech_report = analyze_matchup_tech(&own, &enemy, patch);
    let suppressed: Vec<String> = tech_report
        .suppressed_units
        .iter()
        .map(|(id, _)| id.clone())
        .collect();
    let ranking = rank_counters(&enemy, &suppressed, enemy_side.loadout.as_ref(), patch);
    report.counters = ranking.counters;
    report.avoid = ranking.avoid;
    report.enemy_techs = ranking.enemy_techs;
    let own_loadout = own_side.loadout.as_ref();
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
        let squads = || own_side.squads.iter().chain(&enemy_side.squads);
        report.sim_positions = if !squads().all(|squad| squad.position.is_some()) {
            position_army(&mut own, -1.0, patch);
            position_army(&mut enemy, 1.0, patch);
            SimPositions::DefaultFormations
        } else if squads().any(|squad| squad.estimated) {
            SimPositions::Mixed
        } else {
            SimPositions::Exact
        };
        for state in [&mut own, &mut enemy] {
            state.estimated_army_value =
                state.units.iter().map(|unit| unit_value(unit, patch)).sum();
        }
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
}

fn tech_is_equipped(loadout: &LiveLoadout, unit_id: &str, tech_id: &str) -> bool {
    unit_id
        .parse::<UnitId>()
        .ok()
        .and_then(|id| loadout.get(&id))
        .is_some_and(|techs| tech_id.parse().is_ok_and(|id| techs.contains(&id)))
}

fn build_state(id: &str, side: &LiveSide, patch: &PatchData) -> PlayerRoundState {
    let mut counts = BTreeMap::<UnitId, u32>::new();
    let mut units = Vec::new();
    for squad in &side.squads {
        let unit_id = squad.unit_id.to_string();
        let total = counts.entry(squad.unit_id).or_default();
        if patch.unit(&unit_id).is_none() || *total >= MAX_SQUADS {
            continue;
        }
        *total += 1;
        let (x, y) = squad.position.unwrap_or_default();
        let tech_ids = side
            .bought_techs
            .get(&squad.unit_id)
            .into_iter()
            .flatten()
            .map(u32::to_string)
            .collect();
        units.push(BoardUnit {
            instance_id: units.len().to_string(),
            level: squad.level.clamp(1, 9),
            x,
            y,
            orientation: None,
            position_known: squad.position.is_some() && !squad.estimated,
            tech_ids,
            item_id: None,
            status: UnitStatus::New,
            unit_id,
        });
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
