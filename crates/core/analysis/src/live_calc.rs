//! Catalog-only counter recommendations for manually entered armies, plus an opt-in
//! experimental fight estimate for legacy tests and benchmarks.

use std::collections::{BTreeMap, BTreeSet};

use tb_domain::catalog::UnitReferenceData;
use tb_domain::{
    ActionRef, BoardUnit, FightResult, MatchSnapshot, PatchData, PatchTech, PlayerRoundState,
    Position, RoundSnapshot, UnitStatus,
};

use crate::armory::{ArmoryUnit, roster};
use crate::counter_matrix::{CounterMatrix, MAX_SCORE, Placement, Timing};
use crate::counters::{MAX_SQUADS, matchup};
use crate::metrics::unit_value;
use crate::tech_counters::{MAX_RECOMMENDATIONS, rank_matchup_tech};
use crate::{CounterAction, CounterRecommendation, SurrogateModel};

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
    /// Equipped item ID on this squad, when known.
    pub item_id: Option<u32>,
}

/// One placed battlefield device (shield generator, sentry missile, interceptor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveDeviceInput {
    pub id: u32,
    pub position: (f64, f64),
}

/// One side of the calculator: squads plus what is known about its techs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveSide {
    pub squads: Vec<LiveSquadInput>,
    /// Techs the player brought into the match, by unit.
    pub loadout: Option<LiveLoadout>,
    /// Techs the player bought this match, by unit.
    pub bought_techs: LiveLoadout,
    /// Reactor HP before the fight, when known.
    pub reactor_hp: Option<i64>,
    /// Supply left to spend this round, when known.
    pub remaining_supply: Option<i32>,
    /// Units unlocked this match, so their unlock cost is not charged again.
    pub unlocked_units: Vec<UnitId>,
    /// Battlefield devices placed for this round.
    pub devices: Vec<LiveDeviceInput>,
    /// Simulate what-if deltas for the top counters/techs. Expensive (up to
    /// twenty extra fights); enable only for user-driven manual evaluation,
    /// not for streaming live updates.
    pub compute_deltas: bool,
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
                            item_id: None,
                        },
                        count as usize,
                    )
                })
                .collect(),
            loadout: loadout.cloned(),
            ..Self::default()
        }
    }
}

/// Bound the quadratic fight simulation for interactive use.
pub const SIM_SQUADS_PER_SIDE: usize = 96;

/// Most counters returned for one enemy army.
pub const MAX_COUNTERS: usize = 10;

/// How one candidate answers one enemy unit type.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetAnswer {
    pub target_name: String,
    /// Curated/heuristic score for this pair, 0 to 5.
    pub score: f64,
    pub reason: String,
}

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
    /// Ranking score on the `eff_pct` scale, after own coverage, play style, budget and
    /// enemy units that punish the candidate.
    pub score: f64,
    /// One squad costs more than the player can spend this round.
    pub over_budget: bool,
    /// From the curated matrix for the enemy unit this answers best.
    pub placement: Option<Placement>,
    pub timing: Option<Timing>,
    /// Enemy unit this answers best.
    pub target_name: String,
    pub reason: String,
    /// Every enemy unit this candidate answers, strongest first.
    pub answers: Vec<TargetAnswer>,
    /// Enemy units that punish this candidate, by enemy supply descending.
    pub punishers: Vec<String>,
    /// Points (0-100 scale) removed because the own board already covers part of the army.
    pub gap_discount_pts: f64,
    /// Points (0-100 scale) removed for enemy units that punish the candidate.
    pub avoid_penalty_pts: f64,
    /// The placement of the best target suits the inferred play style (+10%).
    pub style_bonus: bool,
    /// Own chaff is saturated, so more chaff ranked lower (×0.8).
    pub chaff_saturated: bool,
    /// Supply cost of one squad and its unlock (0 when already fielded/unlocked).
    pub unit_cost: f64,
    pub unlock_cost: f64,
    /// Win-probability change in percentage points from adding one squad, when simulated.
    pub delta_pp: Option<f64>,
    /// Win probability with the added squad, when simulated.
    pub prob_with: Option<f64>,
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

#[derive(Debug, Clone, PartialEq)]
pub struct LiveTechRecommendation {
    pub recommendation: CounterRecommendation,
    /// None means the slot configuration is unknown.
    pub equipped: Option<bool>,
    /// Total supply for the tech plus, for a new unit, the squad and its unlock.
    /// None when the catalog has no verified tech cost.
    pub cost: Option<f64>,
    /// The purchase exceeds the remaining supply this round.
    pub over_budget: bool,
    /// Win-probability change in percentage points from applying the recommendation.
    pub delta_pp: Option<f64>,
    /// Win probability after applying it.
    pub prob_with: Option<f64>,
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
    /// Squads that arrived with a position (logged, manual or estimated layout).
    pub placed_squads: usize,
    /// Total squads on both sides of the estimate.
    pub total_squads: usize,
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
    /// Wilson 95% interval around the smoothed rate (small samples stay wide).
    pub win_rate_lo: f64,
    pub win_rate_hi: f64,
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
            // Both sides fielded the candidate against the enemy units: no signal either way.
            if has(winner) && faces(loser) && has(loser) && faces(winner) {
                continue;
            }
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
        // Wilson score interval on the raw counts; with few rounds it stays wide.
        let (raw_rate, n) = (f64::from(wins) / f64::from(rounds), f64::from(rounds));
        let z = 1.96f64;
        let denom = 1.0 + z * z / n;
        let centre = (raw_rate + z * z / (2.0 * n)) / denom;
        let margin = z * (raw_rate * (1.0 - raw_rate) / n + z * z / (4.0 * n * n)).sqrt() / denom;
        Some(EmpiricalMatchup {
            win_rate,
            delta_pct: (win_rate - 0.5) * 100.0,
            rounds,
            win_rate_lo: (centre - margin).clamp(0.0, 1.0),
            win_rate_hi: (centre + margin).clamp(0.0, 1.0),
        })
    }
}

/// Catalog anti-air upgrades and the specialized air damage upgrade, which retains base targeting.
pub fn is_air_counter_tech(tech: &PatchTech) -> bool {
    tech.name == "Aerial Specialization" || tech.added_roles.iter().any(|role| role == "anti-air")
}

/// What the ranking knows about the side that answers the enemy army.
#[derive(Debug, Clone, Copy, Default)]
pub struct CounterContext<'a> {
    /// The answering player's board. Its squads count as coverage the enemy army already
    /// faces, and its known positions set the play style.
    pub own: Option<&'a PlayerRoundState>,
    pub round: Option<u32>,
    /// Supply the answering player can still spend this round.
    pub remaining_supply: Option<f64>,
    /// Units the answering player already unlocked this match.
    pub unlocked_units: &'a [UnitId],
}

/// How the answering player lays out the board, from known squad positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayStyle {
    Standard,
    /// Most squads stand in the front third of the deployment zone.
    Aggressive,
    /// Squads on a flank or the army shifted to one side.
    Asymmetric,
}

impl PlayStyle {
    /// `None` with fewer than [`STYLE_MIN_SQUADS`] placed squads.
    pub fn of(state: &PlayerRoundState) -> Option<Self> {
        let positions: Vec<(f64, f64)> = state
            .units
            .iter()
            .filter(|unit| unit.position_known)
            .map(|unit| (unit.x, unit.y))
            .collect();
        if positions.len() < STYLE_MIN_SQUADS {
            return None;
        }
        let count = positions.len() as f64;
        let mean_x = positions.iter().map(|(x, _)| x).sum::<f64>() / count;
        // Positions are game coordinates for either side, so depth is the distance from
        // the centre line.
        let mean_depth = positions.iter().map(|(_, y)| y.abs()).sum::<f64>() / count;
        Some(
            if mean_x.abs() > SHIFTED_X || positions.iter().any(|(x, _)| x.abs() > FLANK_X) {
                Self::Asymmetric
            } else if mean_depth < AGGRESSIVE_DEPTH {
                Self::Aggressive
            } else {
                Self::Standard
            },
        )
    }

    fn suits(self, placement: Placement) -> bool {
        matches!(
            (self, placement),
            (Self::Aggressive, Placement::Frontline) | (Self::Asymmetric, Placement::Flank)
        )
    }
}

/// Placed squads needed before the ranking reads a play style.
const STYLE_MIN_SQUADS: usize = 3;
/// Main deployment zones end at |x| = 300; flank zones lie beyond.
const FLANK_X: f64 = 300.0;
const SHIFTED_X: f64 = 80.0;
/// Main deployment zones reach from |y| = 10 to 310.
const AGGRESSIVE_DEPTH: f64 = 110.0;
/// Score factor for answers whose placement suits the play style.
const STYLE_BONUS: f64 = 1.1;
/// Share of an enemy unit's answer the ranking discounts once the own board covers it.
const COVERED_DISCOUNT: f64 = 0.6;
/// Own chaff value share from which more chaff ranks lower.
const CHAFF_SATURATION: f64 = 0.3;
const SATURATED_CHAFF_FACTOR: f64 = 0.8;
/// Score points an enemy unit that punishes a candidate takes off, weighted by its supply.
const AVOID_PENALTY: f64 = 3.0;
const OVER_BUDGET_FACTOR: f64 = 0.5;
/// Titans rarely fit the budget before this round when the remaining supply is unknown.
const TITAN_ROUND: u32 = 4;

/// How a candidate answers one enemy unit.
enum Answer {
    /// The enemy unit punishes the candidate.
    Avoid,
    Counter {
        score: f64,
        reason: String,
        placement: Option<Placement>,
        timing: Option<Timing>,
    },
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
/// from `tech_ids`; `loadout` adds what the enemy could still buy. `context` lowers answers
/// to enemy units the own board already covers, favours answers that suit the play style
/// and marks answers over budget.
pub fn rank_counters(
    enemy: &PlayerRoundState,
    suppressed: &[String],
    loadout: Option<&LiveLoadout>,
    context: &CounterContext<'_>,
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
    let answer = |candidate: &ArmoryUnit<'_>, target: &ArmoryUnit<'_>| -> Option<Answer> {
        let target_id = target.unit.id.as_str();
        let (mut score, mut reason, placement, timing) = if matrix.covers(target_id) {
            if matrix.avoid(target_id, &candidate.unit.id).is_some() {
                return Some(Answer::Avoid);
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
        (score > 0.0).then_some(Answer::Counter {
            score,
            reason,
            placement,
            timing,
        })
    };

    // Own unit ID -> level-scaled value on the board.
    let mut own_army = BTreeMap::<&str, f64>::new();
    for unit in context.own.into_iter().flat_map(|own| &own.units) {
        *own_army.entry(unit.unit_id.as_str()).or_default() += unit_value(unit, patch);
    }
    let own_value: f64 = own_army.values().sum();
    let own_units: Vec<(&ArmoryUnit<'_>, f64)> = roster
        .iter()
        .filter_map(|unit| Some((unit, *own_army.get(unit.unit.id.as_str())?)))
        .collect();
    let chaff_saturated = own_value > 0.0
        && own_units
            .iter()
            .filter(|(unit, _)| unit.has_role("chaff"))
            .map(|(_, value)| value)
            .sum::<f64>()
            / own_value
            >= CHAFF_SATURATION;
    // Enemy unit ID -> weight of a new answer to it, lower where the own board answers it.
    let gap_weight: BTreeMap<&str, f64> = enemies
        .iter()
        .map(|&(target, spend)| {
            let covered: f64 = own_units
                .iter()
                .filter_map(|&(own, value)| match answer(own, target)? {
                    Answer::Counter { score, .. } => Some(score / f64::from(MAX_SCORE) * value),
                    Answer::Avoid => None,
                })
                .sum();
            let saturation = (covered / spend).min(1.0);
            (target.unit.id.as_str(), 1.0 - COVERED_DISCOUNT * saturation)
        })
        .collect();
    let style = context.own.and_then(PlayStyle::of);

    let mut counters: Vec<LiveCounter> = roster
        .iter()
        .filter(|unit| unit.unit.cost > 0.0 && !suppressed.contains(&unit.unit.id))
        .filter_map(|candidate| {
            let mut best: Option<BestTarget<'_>> = None;
            let (mut weighted, mut gap_weighted, mut punished) = (0.0, 0.0, 0.0);
            let mut answers: Vec<(f64, TargetAnswer)> = Vec::new();
            let mut punishers: Vec<(f64, String)> = Vec::new();
            for &(target, spend) in &enemies {
                let (score, reason, placement, timing) = match answer(candidate, target) {
                    None => continue,
                    Some(Answer::Avoid) => {
                        punished += spend;
                        punishers.push((spend, target.unit.name.clone()));
                        continue;
                    }
                    Some(Answer::Counter {
                        score,
                        reason,
                        placement,
                        timing,
                    }) => (score, reason, placement, timing),
                };
                weighted += score * spend;
                gap_weighted += score * spend * gap_weight[target.unit.id.as_str()];
                answers.push((
                    score * spend,
                    TargetAnswer {
                        target_name: target.unit.name.clone(),
                        score,
                        reason: reason.clone(),
                    },
                ));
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
            answers.sort_by(|a, b| b.0.total_cmp(&a.0));
            punishers.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let BestTarget {
                name: target_name,
                reason,
                placement,
                timing,
                ..
            } = best?;
            let fit = weighted / supply;
            let eff_pct = fit / f64::from(MAX_SCORE) * 100.0;
            let mut score = (gap_weighted - AVOID_PENALTY * punished) / supply;
            if score <= 0.0 {
                return None;
            }
            let chaff_applied = chaff_saturated && candidate.has_role("chaff");
            if chaff_applied {
                score *= SATURATED_CHAFF_FACTOR;
            }
            let style_applied = style
                .zip(placement)
                .is_some_and(|(style, at)| style.suits(at));
            if style_applied {
                score *= STYLE_BONUS;
            }
            let over_budget = is_over_budget(candidate, &own_army, context);
            if over_budget {
                score *= OVER_BUDGET_FACTOR;
            }
            let pts = 100.0 / f64::from(MAX_SCORE);
            Some(LiveCounter {
                unit_id: candidate.unit.id.parse().ok()?,
                unit_name: candidate.unit.name.clone(),
                fit,
                eff_pct,
                val_per_100: eff_pct * 100.0 / candidate.unit.cost,
                score: score / f64::from(MAX_SCORE) * 100.0,
                over_budget,
                placement,
                timing,
                target_name: target_name.to_owned(),
                reason,
                answers: answers.into_iter().map(|(_, answer)| answer).collect(),
                punishers: punishers.into_iter().map(|(_, name)| name).collect(),
                gap_discount_pts: (weighted - gap_weighted) / supply * pts,
                avoid_penalty_pts: AVOID_PENALTY * punished / supply * pts,
                style_bonus: style_applied,
                chaff_saturated: chaff_applied,
                unit_cost: candidate.unit.cost,
                unlock_cost: unlock_cost(candidate, &own_army, context),
                delta_pp: None,
                prob_with: None,
            })
        })
        .collect();
    counters.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.val_per_100.total_cmp(&a.val_per_100))
            .then_with(|| a.unit_name.cmp(&b.unit_name))
    });
    counters.truncate(MAX_COUNTERS);
    ranking.counters = counters;
    ranking.avoid = avoid_recommendations(&enemies, supply, matrix, patch);
    ranking
}

/// One squad plus its unlock, unless the own board fields or already unlocked the unit, exceeds the
/// remaining supply. Without a known supply, only titans before [`TITAN_ROUND`] count.
/// Unlock already paid when the own board fields the unit or it was unlocked this match.
fn unlock_cost(
    candidate: &ArmoryUnit<'_>,
    own_army: &BTreeMap<&str, f64>,
    context: &CounterContext<'_>,
) -> f64 {
    let unit = candidate.unit;
    let unlocked = context
        .unlocked_units
        .iter()
        .any(|id| id.to_string() == unit.id);
    if unlocked || own_army.contains_key(unit.id.as_str()) {
        0.0
    } else {
        unit.unlock_cost.unwrap_or(0.0)
    }
}

fn is_over_budget(
    candidate: &ArmoryUnit<'_>,
    own_army: &BTreeMap<&str, f64>,
    context: &CounterContext<'_>,
) -> bool {
    let unit = candidate.unit;
    match (context.remaining_supply, context.round) {
        (Some(remaining), _) => unit.cost + unlock_cost(candidate, own_army, context) > remaining,
        (None, Some(round)) => round < TITAN_ROUND && unit.has_role("titan"),
        (None, None) => false,
    }
}

/// Rank catalog-only responses to the enemy side without running fight simulation or
/// surrogate models. `round_number` defaults to `None` when unknown.
pub fn evaluate_live(
    enemy_side: &LiveSide,
    own_side: &LiveSide,
    round_number: Option<u32>,
) -> LiveEvaluation {
    let (report, _, _) =
        evaluate_live_catalog(enemy_side, own_side, round_number, PatchData::bundled());
    report
}

/// Opt-in experimental extension of [`evaluate_live`] that adds a legacy surrogate/fast
/// fight estimate and optional what-if deltas. Intended for legacy tests and benchmarks
/// only; active app callers should use [`evaluate_live`].
pub fn evaluate_live_experimental(
    enemy_side: &LiveSide,
    own_side: &LiveSide,
    round_number: Option<u32>,
) -> LiveEvaluation {
    let patch = PatchData::bundled();
    let (mut report, mut enemy, mut own) =
        evaluate_live_catalog(enemy_side, own_side, round_number, patch);
    if enemy.units.is_empty() || own.units.is_empty() {
        return report;
    }
    report.simulation_over_limit = own.units.len().max(enemy.units.len()) > SIM_SQUADS_PER_SIDE;
    if !report.simulation_over_limit {
        let squads = || own_side.squads.iter().chain(&enemy_side.squads);
        report.placed_squads = squads().filter(|squad| squad.position.is_some()).count();
        report.total_squads = squads().count();
        report.sim_positions = if !squads().all(|squad| squad.position.is_some()) {
            // Keep every known/estimated position; only unplaced squads get a default slot.
            // The live board may be the north side, so derive both halves from the own army.
            let own_direction = side_direction(&own);
            position_unplaced(&mut own, own_direction, patch);
            position_unplaced(&mut enemy, -own_direction, patch);
            if squads().all(|squad| squad.position.is_none()) {
                SimPositions::DefaultFormations
            } else {
                SimPositions::Mixed
            }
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
            round_number: round_number.unwrap_or(1),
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
            if own_side.compute_deltas {
                apply_deltas(&mut report, &round, own_side, patch, probability);
            }
        }
    }
    report
}

fn evaluate_live_catalog(
    enemy_side: &LiveSide,
    own_side: &LiveSide,
    round_number: Option<u32>,
    patch: &PatchData,
) -> (LiveEvaluation, PlayerRoundState, PlayerRoundState) {
    let enemy = build_state("enemy", enemy_side, patch);
    let own = build_state("own", own_side, patch);
    let mut report = LiveEvaluation::default();
    if enemy.units.is_empty() {
        return (report, enemy, own);
    }
    let tech_report = rank_matchup_tech(&own, &enemy, patch);
    let suppressed: Vec<String> = tech_report
        .suppressed_units
        .iter()
        .map(|(id, _)| id.clone())
        .collect();
    let context = CounterContext {
        own: Some(&own),
        round: round_number,
        remaining_supply: own_side.remaining_supply.map(f64::from),
        unlocked_units: &own_side.unlocked_units,
    };
    let ranking = rank_counters(
        &enemy,
        &suppressed,
        enemy_side.loadout.as_ref(),
        &context,
        patch,
    );
    report.counters = ranking.counters;
    report.avoid = ranking.avoid;
    report.enemy_techs = ranking.enemy_techs;
    let own_loadout = own_side.loadout.as_ref();
    report.tech_recommendations = tech_report
        .recommendations
        .into_iter()
        .filter_map(|recommendation| {
            let name = recommendation.suggested_tech.as_ref()?;
            let unit = patch.unit(&recommendation.unit_id)?;
            let (tech_id, tech) = unit.techs.iter().find(|(_, tech)| &tech.name == name)?;
            let equipped = own_loadout
                .map(|loadout| tech_is_equipped(loadout, &recommendation.unit_id, tech_id));
            let already_fielded = own_side
                .squads
                .iter()
                .any(|squad| squad.unit_id.to_string() == recommendation.unit_id)
                || recommendation
                    .unit_id
                    .parse()
                    .is_ok_and(|id| own_side.unlocked_units.contains(&id));
            let new_unit_cost = if recommendation.action == CounterAction::Buy {
                unit.cost
                    + if already_fielded {
                        0.0
                    } else {
                        unit.unlock_cost.unwrap_or(0.0)
                    }
            } else {
                0.0
            };
            let cost = tech.cost.map(|tech_cost| tech_cost + new_unit_cost);
            let over_budget = own_side
                .remaining_supply
                .is_some_and(|supply| cost.is_some_and(|value| value > f64::from(supply)));
            Some(LiveTechRecommendation {
                recommendation,
                equipped,
                cost,
                over_budget,
                delta_pp: None,
                prob_with: None,
            })
        })
        .collect();
    report
        .tech_recommendations
        .sort_by_key(|tech| tech.equipped == Some(false));
    report.tech_recommendations.truncate(MAX_RECOMMENDATIONS);
    (report, enemy, own)
}

/// What-if deltas for the shown counters and tech upgrades (top 5 each, matching the UI).
/// Each hypothetical re-runs the surrogate/simulation with one squad or tech added.
fn apply_deltas(
    report: &mut LiveEvaluation,
    round: &RoundSnapshot,
    own_side: &LiveSide,
    patch: &PatchData,
    baseline_prob: f64,
) {
    let Some(base_own) = round.players.get("own") else {
        return;
    };
    let prob_with = |own: &PlayerRoundState| {
        let mut hypothetical = round.clone();
        hypothetical.players.insert("own".to_owned(), own.clone());
        SurrogateModel::baseline()
            .predict_round_win(&hypothetical, "own", "enemy", patch)
            .map(|(prob, _)| prob)
    };
    // Hypothetical purchases are new level-1 squads at the plain squad cost shown in the UI.
    let own_direction = side_direction(base_own);
    let bought_techs = |unit_id: UnitId| {
        own_side
            .bought_techs
            .get(&unit_id)
            .into_iter()
            .flatten()
            .map(u32::to_string)
            .collect::<Vec<_>>()
    };

    for counter in report.counters.iter_mut().take(5) {
        let unit_id = counter.unit_id.to_string();
        let Some(unit) = patch.unit(&unit_id) else {
            continue;
        };
        let (x, y) = slot_position(base_own, unit, counter.placement, own_direction, patch);
        let squad = BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            instance_id: "hypothetical".to_owned(),
            unit_id: unit_id.clone(),
            level: 1,
            x,
            y,
            orientation: None,
            position_known: false,
            tech_ids: bought_techs(counter.unit_id),
            item_id: None,
            status: UnitStatus::New,
        };
        let mut own = base_own.clone();
        own.estimated_army_value += unit_value(&squad, patch);
        own.units.push(squad);
        if let Some(prob) = prob_with(&own) {
            counter.delta_pp = Some((prob - baseline_prob) * 100.0);
            counter.prob_with = Some(prob);
        }
    }

    for tech_rec in report.tech_recommendations.iter_mut().take(5) {
        let recommendation = &tech_rec.recommendation;
        let (Some(unit), Some(tech_name)) = (
            patch.unit(&recommendation.unit_id),
            recommendation.suggested_tech.as_ref(),
        ) else {
            continue;
        };
        let Some((tech_id, _)) = unit.techs.iter().find(|(_, tech)| &tech.name == tech_name) else {
            continue;
        };
        let mut own = base_own.clone();
        let applied = match recommendation.action {
            // A bought tech applies to every squad of the unit, not just the first.
            CounterAction::OnBoardTech => {
                let mut applied = false;
                for squad in own.units.iter_mut().filter(|squad| {
                    squad.unit_id == recommendation.unit_id
                        && !squad.tech_ids.iter().any(|owned| owned == tech_id)
                }) {
                    squad.tech_ids.push(tech_id.clone());
                    applied = true;
                }
                applied
            }
            CounterAction::Buy => {
                let (x, y) = slot_position(base_own, unit, None, own_direction, patch);
                let squad = BoardUnit {
                    item_ids: vec![],
                    sell_supply: None,
                    instance_id: "hypothetical".to_owned(),
                    unit_id: recommendation.unit_id.clone(),
                    level: 1,
                    x,
                    y,
                    orientation: None,
                    position_known: false,
                    tech_ids: vec![tech_id.clone()],
                    item_id: None,
                    status: UnitStatus::New,
                };
                own.estimated_army_value += unit_value(&squad, patch);
                own.units.push(squad);
                true
            }
        };
        if applied && let Some(prob) = prob_with(&own) {
            tech_rec.delta_pp = Some((prob - baseline_prob) * 100.0);
            tech_rec.prob_with = Some(prob);
        }
    }
}

/// Which half an army stands on: +1 north (positive y), -1 south (the default).
fn side_direction(state: &PlayerRoundState) -> f64 {
    if state.units.iter().map(|unit| unit.y.signum()).sum::<f64>() > 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// Formation rank by role/range, mirroring `position_army`.
fn formation_rank(unit: &tb_domain::PatchUnit) -> u32 {
    let range = unit.range.unwrap_or_default();
    if unit.has_role("chaff") || range < 60.0 {
        0
    } else if range < 110.0 {
        1
    } else {
        2
    }
}

/// Next free default slot for one additional squad, by placement or formation rank.
fn slot_position(
    state: &PlayerRoundState,
    unit: &tb_domain::PatchUnit,
    placement: Option<Placement>,
    direction: f64,
    patch: &PatchData,
) -> (f64, f64) {
    let rank = match placement {
        Some(Placement::Frontline) => 0,
        Some(Placement::Midline) => 1,
        Some(Placement::Backline) => 2,
        _ => formation_rank(unit),
    };
    let index = state
        .units
        .iter()
        .filter(|squad| {
            patch
                .unit(&squad.unit_id)
                .is_some_and(|existing| formation_rank(existing) == rank)
        })
        .count() as u32;
    let y = direction * (35.0 + f64::from(rank * 80) + f64::from(index / 17) * 13.0);
    if placement == Some(Placement::Flank) {
        // Flank zones lie in the opponent's half beyond |x| = 300 (see tb-board), so a
        // flank purchase also carries the sim's flank deployment delay.
        let side = if index.is_multiple_of(2) {
            -330.0
        } else {
            330.0
        };
        let flank_y = -direction * (50.0 + f64::from(index % 8) * 13.0);
        return (side, flank_y);
    }
    let column = index % 17;
    let offset = f64::from(column.div_ceil(2)) * 16.0;
    let x = if column.is_multiple_of(2) {
        -offset
    } else {
        offset
    };
    (x, y)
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

/// Give squads without any position a default slot; squads that already carry a logged,
/// manual or estimated position keep it.
fn position_unplaced(state: &mut PlayerRoundState, direction: f64, patch: &PatchData) {
    let mut ranks = [0u32; 3];
    for squad in &mut state.units {
        let Some(unit) = patch.unit(&squad.unit_id) else {
            continue;
        };
        let rank = formation_rank(unit) as usize;
        let index = ranks[rank];
        ranks[rank] += 1;
        if squad.position_known || squad.x != 0.0 || squad.y != 0.0 {
            continue;
        }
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

pub fn tech_is_equipped(loadout: &LiveLoadout, unit_id: &str, tech_id: &str) -> bool {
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
            item_ids: vec![],
            sell_supply: None,
            instance_id: units.len().to_string(),
            level: squad.level.clamp(1, 9),
            x,
            y,
            orientation: None,
            position_known: squad.position.is_some() && !squad.estimated,
            tech_ids,
            item_id: squad.item_id.map(|id| id.to_string()),
            status: UnitStatus::New,
            unit_id,
        });
    }
    let devices = side
        .devices
        .iter()
        .map(|device| {
            let id = device.id.to_string();
            let known = patch.devices.get(&id);
            ActionRef {
                additional_positions: Vec::new(),
                id,
                name: known.map(|d| d.name.clone()).unwrap_or_default(),
                is_unknown: known.is_none(),
                position: Some(Position {
                    x: device.position.0,
                    y: device.position.1,
                }),
            }
        })
        .collect();
    PlayerRoundState {
        checkpoint: Default::default(),
        player_id: id.to_owned(),
        specialist_id: None,
        active_officer_ids: Vec::new(),
        supply_spent: 0.0,
        checkpoint_supply: None,
        supply_available: None,
        estimated_army_value: 0.0,
        deployments_used: 0,
        reactor_hp: side.reactor_hp,
        unlocked_units: Vec::new(),
        active_spells: Vec::new(),
        tower_upgrades: Vec::new(),
        devices,
        units,
        removed_units: Vec::new(),
        actions: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORTRESS: UnitId = 1;
    const MARKSMAN: UnitId = 2;
    const WASP: UnitId = 6;
    const STEEL_BALL: UnitId = 8;
    const CRAWLER: UnitId = 10;
    const STORMCALLER: UnitId = 12;
    const WRAITH: UnitId = 18;
    const FIRE_BADGER: UnitId = 20;
    const TYPHOON: UnitId = 22;
    const DEATH_KNELL: UnitId = 2001;
    const MOUNTAIN: UnitId = 2002;

    fn state(army: &[(UnitId, u32, u8)]) -> PlayerRoundState {
        build_state(
            "side",
            &LiveSide::from_army(army, None),
            PatchData::bundled(),
        )
    }

    /// Own squads of one unit at the given positions.
    fn placed(unit_id: UnitId, positions: &[(f64, f64)]) -> PlayerRoundState {
        let side = LiveSide {
            squads: positions
                .iter()
                .map(|&position| LiveSquadInput {
                    unit_id,
                    level: 1,
                    position: Some(position),
                    estimated: false,
                    item_id: None,
                })
                .collect(),
            ..LiveSide::default()
        };
        build_state("own", &side, PatchData::bundled())
    }

    fn rank(enemy: &[(UnitId, u32, u8)], context: &CounterContext<'_>) -> Vec<LiveCounter> {
        rank_counters(&state(enemy), &[], None, context, PatchData::bundled()).counters
    }

    fn find(counters: &[LiveCounter], unit_id: UnitId) -> &LiveCounter {
        counters
            .iter()
            .find(|counter| counter.unit_id == unit_id)
            .unwrap_or_else(|| panic!("unit {unit_id} not ranked"))
    }

    fn position(counters: &[LiveCounter], unit_id: UnitId) -> usize {
        counters
            .iter()
            .position(|counter| counter.unit_id == unit_id)
            .unwrap_or(usize::MAX)
    }

    #[test]
    fn without_context_the_score_follows_efficiency() {
        let counters = rank(&[(FORTRESS, 2, 1)], &CounterContext::default());
        assert!(counters.iter().all(|c| (c.score - c.eff_pct).abs() < 1e-9));
        assert!(counters.iter().all(|c| !c.over_budget));
    }

    #[test]
    fn answers_the_own_board_already_covers_rank_lower() {
        let enemy = [(WASP, 1, 1), (CRAWLER, 2, 1)];
        let open = rank(&enemy, &CounterContext::default());
        // Two Typhoons already answer the Wasp, nothing answers the Crawlers.
        let own = state(&[(TYPHOON, 2, 1)]);
        let covered = rank(
            &enemy,
            &CounterContext {
                own: Some(&own),
                ..CounterContext::default()
            },
        );
        let typhoon = |counters: &[LiveCounter]| find(counters, TYPHOON).score;
        let badger = |counters: &[LiveCounter]| find(counters, FIRE_BADGER).score;
        assert!(typhoon(&covered) < typhoon(&open));
        assert!((badger(&covered) - badger(&open)).abs() < 1e-9);
        assert_eq!(
            find(&covered, TYPHOON).eff_pct,
            find(&open, TYPHOON).eff_pct
        );
    }

    #[test]
    fn saturated_chaff_ranks_more_chaff_lower() {
        let enemy = [(MARKSMAN, 4, 1)];
        // Crawler and Stormcaller answer Marksman equally; the cheaper Crawler wins the tie.
        let open = rank(&enemy, &CounterContext::default());
        assert!(position(&open, CRAWLER) < position(&open, STORMCALLER));
        let own = state(&[(CRAWLER, 2, 1), (FORTRESS, 1, 1)]);
        let chaff_heavy = rank(
            &enemy,
            &CounterContext {
                own: Some(&own),
                ..CounterContext::default()
            },
        );
        assert!(position(&chaff_heavy, STORMCALLER) < position(&chaff_heavy, CRAWLER));
    }

    #[test]
    fn flank_slots_land_in_the_opponent_half_on_the_own_side() {
        let patch = PatchData::bundled();
        let wasp = patch.unit("6").unwrap();
        let south = placed(WASP, &[(0.0, -200.0)]);
        let (x, y) = slot_position(&south, wasp, Some(Placement::Flank), -1.0, patch);
        assert!(y > 0.0 && x.abs() > 300.0, "south flank slot ({x}, {y})");
        let north = placed(WASP, &[(0.0, 200.0)]);
        assert_eq!(side_direction(&north), 1.0);
        let (x, y) = slot_position(&north, wasp, Some(Placement::Flank), 1.0, patch);
        assert!(y < 0.0 && x.abs() > 300.0, "north flank slot ({x}, {y})");
        // A north-side army's default slots stay in the north half.
        let (front_x, front_y) =
            slot_position(&north, wasp, Some(Placement::Frontline), 1.0, patch);
        assert!(front_y > 0.0, "north frontline slot ({front_x}, {front_y})");
    }

    #[test]
    fn play_style_reads_known_positions() {
        let standard = [(-40.0, -200.0), (0.0, -220.0), (40.0, -180.0)];
        let aggressive = [(-40.0, -40.0), (0.0, -60.0), (40.0, -50.0)];
        let shifted = [(120.0, -200.0), (160.0, -220.0), (200.0, -180.0)];
        let flank = [(-40.0, -200.0), (0.0, -220.0), (330.0, 150.0)];
        assert_eq!(
            PlayStyle::of(&placed(WASP, &standard)),
            Some(PlayStyle::Standard)
        );
        assert_eq!(
            PlayStyle::of(&placed(WASP, &aggressive)),
            Some(PlayStyle::Aggressive)
        );
        assert_eq!(
            PlayStyle::of(&placed(WASP, &shifted)),
            Some(PlayStyle::Asymmetric)
        );
        assert_eq!(
            PlayStyle::of(&placed(WASP, &flank)),
            Some(PlayStyle::Asymmetric)
        );
        // North-side coordinates read the same.
        let north = aggressive.map(|(x, y)| (x, -y));
        assert_eq!(
            PlayStyle::of(&placed(WASP, &north)),
            Some(PlayStyle::Aggressive)
        );
        assert_eq!(PlayStyle::of(&placed(WASP, &standard[..2])), None);
        assert_eq!(PlayStyle::of(&state(&[(WASP, 3, 1)])), None);
    }

    #[test]
    fn answers_that_suit_the_play_style_get_a_bonus() {
        // Marksman: Crawler answers from the front, Wasp from the flank.
        let enemy = [(MARKSMAN, 4, 1)];
        let score = |positions: &[(f64, f64)], unit| {
            let own = placed(FORTRESS, positions);
            let context = CounterContext {
                own: Some(&own),
                ..CounterContext::default()
            };
            find(&rank(&enemy, &context), unit).score
        };
        let standard = [(-40.0, -200.0), (0.0, -220.0), (40.0, -180.0)];
        let aggressive = [(-40.0, -40.0), (0.0, -60.0), (40.0, -50.0)];
        let flank = [(-40.0, -200.0), (0.0, -220.0), (330.0, 150.0)];
        let bonus = |styled: f64, plain: f64| styled / plain;
        assert!(
            (bonus(score(&aggressive, CRAWLER), score(&standard, CRAWLER)) - STYLE_BONUS).abs()
                < 1e-9
        );
        assert!((bonus(score(&flank, WASP), score(&standard, WASP)) - STYLE_BONUS).abs() < 1e-9);
        assert_eq!(score(&aggressive, WASP), score(&standard, WASP));
    }

    #[test]
    fn unaffordable_answers_drop_and_are_marked() {
        let enemy = [(FORTRESS, 2, 1)];
        let budget = |remaining_supply, round| CounterContext {
            round,
            remaining_supply,
            ..CounterContext::default()
        };
        let open = rank(&enemy, &CounterContext::default());
        let tight = rank(&enemy, &budget(Some(400.0), None));
        let knell = find(&tight, DEATH_KNELL);
        assert!(knell.over_budget);
        assert!((knell.score - find(&open, DEATH_KNELL).score * OVER_BUDGET_FACTOR).abs() < 1e-9);
        // Steel Ball needs no unlock and fits; Melting Point plus its unlock does not.
        assert!(!find(&tight, STEEL_BALL).over_budget);
        assert!(find(&tight, 4).over_budget);
        // An earlier unlock of Melting Point means only the squad cost counts.
        let unlocked = rank(
            &enemy,
            &CounterContext {
                unlocked_units: &[4],
                ..budget(Some(400.0), None)
            },
        );
        assert!(!find(&unlocked, 4).over_budget);
        assert!(position(&tight, STEEL_BALL) < position(&tight, DEATH_KNELL));
        // Without supply, titans count as over budget in early rounds only.
        assert!(find(&rank(&enemy, &budget(None, Some(2))), MOUNTAIN).over_budget);
        assert!(!find(&rank(&enemy, &budget(None, Some(6))), MOUNTAIN).over_budget);
    }

    #[test]
    fn units_that_punish_a_candidate_cost_it_score() {
        // Steel Ball and Mountain both hard-counter Fortress, but Crawlers punish Steel Ball.
        let enemy = [(FORTRESS, 1, 1), (CRAWLER, 1, 1)];
        let counters = rank(&enemy, &CounterContext::default());
        let steel_ball = find(&counters, STEEL_BALL);
        let mountain = find(&counters, MOUNTAIN);
        assert_eq!(steel_ball.eff_pct, mountain.eff_pct);
        assert!(steel_ball.score < steel_ball.eff_pct);
        assert!(position(&counters, MOUNTAIN) < position(&counters, STEEL_BALL));
        // Candidates whose punishment outweighs their answers are not recommended.
        let swarm = rank(
            &[(FORTRESS, 1, 1), (CRAWLER, 8, 1)],
            &CounterContext::default(),
        );
        assert!(!swarm.is_empty() && swarm.iter().all(|counter| counter.score > 0.0));
    }

    fn every_unit() -> LiveSide {
        let army: LiveArmy = PatchData::bundled()
            .units
            .keys()
            .filter_map(|id| id.parse().ok())
            .filter(|&id: &UnitId| id < 40)
            .map(|id| (id, 1, 1))
            .collect();
        LiveSide::from_army(&army, None)
    }

    #[test]
    fn equipped_upgrades_are_not_crowded_out_by_the_limit() {
        let tech_id = |name: &str| -> u32 {
            let unit = PatchData::bundled().unit(&FORTRESS.to_string()).unwrap();
            let (id, _) = unit.techs.iter().find(|(_, t)| t.name == name).unwrap();
            id.parse().unwrap()
        };
        let mut own = every_unit();
        // Only a low-ranked recommendation is equipped.
        own.loadout = Some(BTreeMap::from([(
            FORTRESS,
            vec![tech_id("Anti-Air Barrage")],
        )]));
        let report = evaluate_live(&every_unit(), &own, None);
        assert!(report.tech_recommendations.len() <= MAX_RECOMMENDATIONS);
        let first = &report.tech_recommendations[0];
        assert_eq!(first.equipped, Some(true));
        assert_eq!(first.recommendation.unit_id, FORTRESS.to_string());
    }

    #[test]
    fn evaluate_live_is_catalog_only_and_skips_simulation() {
        let enemy = LiveSide::from_army(&[(FORTRESS, 2, 1), (WASP, 2, 1)], None);
        let mut own = LiveSide::from_army(&[(CRAWLER, 2, 1)], None);
        own.compute_deltas = true;
        let report = evaluate_live(&enemy, &own, Some(3));
        assert!(!report.counters.is_empty());
        assert_eq!(report.round_win_prob, None);
        assert_eq!(report.sim_winner, None);
        assert_eq!(report.sim_value_diff, None);
        assert!(!report.simulation_over_limit);
        assert_eq!(report.sim_positions, SimPositions::DefaultFormations);
        assert_eq!(report.placed_squads, 0);
        assert_eq!(report.total_squads, 0);
        assert!(
            report
                .counters
                .iter()
                .all(|counter| counter.delta_pp.is_none() && counter.prob_with.is_none())
        );
        assert!(
            report
                .tech_recommendations
                .iter()
                .all(|tech| tech.delta_pp.is_none() && tech.prob_with.is_none())
        );
    }

    #[test]
    fn round_number_and_reactor_hp_reach_the_experimental_estimate() {
        let side = |unit, hp| LiveSide {
            reactor_hp: hp,
            ..LiveSide::from_army(&[(unit, 2, 1)], None)
        };
        let prob = |own_hp, enemy_hp, round| {
            evaluate_live_experimental(&side(CRAWLER, enemy_hp), &side(WRAITH, own_hp), round)
                .round_win_prob
                .unwrap()
        };
        let unknown = prob(None, None, None);
        let ahead = prob(Some(4000), Some(1000), Some(1));
        let behind = prob(Some(1000), Some(4000), Some(1));
        assert!(
            behind < unknown && unknown < ahead,
            "{behind} {unknown} {ahead}"
        );
        assert_ne!(prob(Some(4000), Some(1000), Some(9)), ahead);
    }

    #[test]
    fn mirror_rounds_do_not_count_as_wins() {
        let mut index = ReplayMatchupIndex::default();
        for _ in 0..3 {
            index.record_round(vec![FORTRESS, CRAWLER], vec![FORTRESS, CRAWLER]);
        }
        assert_eq!(index.empirical_delta(FORTRESS, &[CRAWLER]), None);
        for _ in 0..3 {
            index.record_round(vec![FORTRESS], vec![CRAWLER]);
        }
        let matchup = index.empirical_delta(FORTRESS, &[CRAWLER]).unwrap();
        assert_eq!(matchup.rounds, 3);
    }
}
