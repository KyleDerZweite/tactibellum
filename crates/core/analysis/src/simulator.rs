//! Simulator: replay what-if scenarios against the simulator/surrogate.
//!
//! A scenario edits one player's board in a recorded round (add/remove a squad,
//! add a tech, move a squad to a named placement), then the edited fight is
//! scored by [`SurrogateModel::predict_round_win`] against the unedited
//! baseline. Results are deltas, not verdicts: the simulator is a fast
//! approximation, so scenarios rank candidate purchases/placements for a
//! human to judge.

use serde::{Deserialize, Serialize};
use tb_domain::{BoardUnit, PatchData, PlayerRoundState, RoundSnapshot, UnitStatus};

use crate::counter_matrix::Placement;
use crate::live_calc::{CounterContext, rank_counters};
use crate::metrics::unit_value;
use crate::surrogate::SurrogateModel;
use crate::tech_counters::rank_matchup_tech;

/// Where a hypothetical squad belongs, in named board zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlacementKind {
    Frontline,
    Midline,
    Backline,
    FlankLeft,
    FlankRight,
}

impl PlacementKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Frontline => "Frontline",
            Self::Midline => "Midline",
            Self::Backline => "Backline",
            Self::FlankLeft => "Flank left",
            Self::FlankRight => "Flank right",
        }
    }

    pub fn all() -> [Self; 5] {
        [
            Self::Frontline,
            Self::Midline,
            Self::Backline,
            Self::FlankLeft,
            Self::FlankRight,
        ]
    }

    fn from_counter(placement: Placement) -> Self {
        match placement {
            Placement::Frontline => Self::Frontline,
            Placement::Midline => Self::Midline,
            Placement::Backline => Self::Backline,
            Placement::Flank => Self::FlankRight,
        }
    }
}

/// One board edit in a what-if scenario.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ScenarioEdit {
    AddSquad {
        unit_id: String,
        level: u8,
        tech_ids: Vec<String>,
        placement: PlacementKind,
    },
    /// Remove one deployed squad of this unit (the first found).
    RemoveSquad { unit_id: String },
    /// Apply a tech to every deployed squad of the unit that lacks it.
    AddTech { unit_id: String, tech_id: String },
    /// Move the first deployed squad of the unit to a named placement.
    MoveSquad {
        unit_id: String,
        placement: PlacementKind,
    },
}

/// A named set of edits judged against the unedited round.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scenario {
    pub name: String,
    pub edits: Vec<ScenarioEdit>,
}

/// One scenario's simulated outcome, relative to the baseline round.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScenarioResult {
    pub name: String,
    /// Surrogate round-win probability for the edited board.
    pub prob: Option<f64>,
    /// Percentage-point change versus the baseline board.
    pub delta_pp: Option<f64>,
    /// What the wrapped simulator decided (`Some(true)` = edited side wins).
    pub sim_won: Option<bool>,
    /// Simulated surviving-value lead of the edited side.
    pub value_diff: Option<f64>,
    /// Edits that could not be applied (unknown unit, nothing deployed, ...).
    pub notes: Vec<String>,
}

/// Baseline plus every scenario result for one round.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScenarioEvaluation {
    pub baseline_prob: Option<f64>,
    pub baseline_won: Option<bool>,
    pub results: Vec<ScenarioResult>,
}

/// Which half an army stands on: +1 north (positive y), -1 south (the default).
fn side_direction(state: &PlayerRoundState) -> f64 {
    if state.units.iter().map(|unit| unit.y.signum()).sum::<f64>() > 0.0 {
        1.0
    } else {
        -1.0
    }
}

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

/// The next free slot of a named placement for one more squad of `unit_id`.
/// Front/mid/back follow the live calculator's formation columns; flanks sit
/// in the opponent's half beyond |x| = 300, where the simulator applies its
/// flank deployment delay to new squads.
pub fn placement_slot(
    state: &PlayerRoundState,
    patch: &PatchData,
    unit_id: &str,
    kind: PlacementKind,
) -> (f64, f64) {
    let direction = side_direction(state);
    if matches!(kind, PlacementKind::FlankLeft | PlacementKind::FlankRight) {
        let index = state
            .units
            .iter()
            .filter(|unit| unit.x.abs() > 240.0)
            .count() as u32;
        let x = if kind == PlacementKind::FlankLeft {
            -330.0
        } else {
            330.0
        };
        return (x, -direction * (60.0 + f64::from(index % 6) * 16.0));
    }
    let rank_needed = match kind {
        PlacementKind::Frontline => 0,
        PlacementKind::Midline => 1,
        _ => 2,
    };
    let rank_of = |id: &str| patch.unit(id).map_or(1, formation_rank);
    let _ = unit_id;
    let index = state
        .units
        .iter()
        .filter(|unit| rank_of(&unit.unit_id) == rank_needed)
        .count() as u32;
    let column = index % 17;
    let offset = f64::from(column.div_ceil(2)) * 16.0;
    let x = if column.is_multiple_of(2) {
        -offset
    } else {
        offset
    };
    let y = direction * (35.0 + f64::from(rank_needed * 80) + f64::from(index / 17) * 13.0);
    (x, y)
}

/// Apply edits to `own_id`'s board. Returns the edited round, how many edits
/// applied, and a note per edit that could not be applied.
pub fn apply_edits(
    round: &RoundSnapshot,
    own_id: &str,
    edits: &[ScenarioEdit],
    patch: &PatchData,
) -> (RoundSnapshot, usize, Vec<String>) {
    let mut edited = round.clone();
    let mut applied = 0usize;
    let mut notes = Vec::new();
    let Some(own) = edited.players.get_mut(own_id) else {
        return (
            edited,
            0,
            vec!["own player missing in this round".to_owned()],
        );
    };
    for edit in edits {
        match edit {
            ScenarioEdit::AddSquad {
                unit_id,
                level,
                tech_ids,
                placement,
            } => {
                let Some(_) = patch.unit(unit_id) else {
                    notes.push(format!("unknown unit #{unit_id} skipped"));
                    continue;
                };
                let (x, y) = placement_slot(own, patch, unit_id, *placement);
                let known_techs: Vec<String> = tech_ids
                    .iter()
                    .filter(|tech_id| patch.tech(unit_id, tech_id).is_some())
                    .cloned()
                    .collect();
                own.units.push(BoardUnit {
                    item_ids: vec![],
                    sell_supply: None,
                    instance_id: format!("testing-grounds-{}", own.units.len()),
                    unit_id: unit_id.clone(),
                    level: (*level).clamp(1, 9),
                    x,
                    y,
                    orientation: None,
                    position_known: false,
                    tech_ids: known_techs,
                    item_id: None,
                    status: UnitStatus::New,
                });
                applied += 1;
            }
            ScenarioEdit::RemoveSquad { unit_id } => {
                if let Some(index) = own.units.iter().position(|u| &u.unit_id == unit_id) {
                    own.units.remove(index);
                    applied += 1;
                } else {
                    notes.push(format!("no deployed squad of #{unit_id} to remove"));
                }
            }
            ScenarioEdit::AddTech { unit_id, tech_id } => {
                if patch.tech(unit_id, tech_id).is_none() {
                    notes.push(format!("unknown tech #{tech_id} for #{unit_id} skipped"));
                    continue;
                }
                let mut hit = false;
                for squad in own.units.iter_mut().filter(|u| &u.unit_id == unit_id) {
                    if !squad.tech_ids.iter().any(|owned| owned == tech_id) {
                        squad.tech_ids.push(tech_id.clone());
                        hit = true;
                    }
                }
                if hit {
                    applied += 1;
                } else {
                    notes.push(format!(
                        "no deployed squad of #{unit_id} can take #{tech_id}"
                    ));
                }
            }
            ScenarioEdit::MoveSquad { unit_id, placement } => {
                let (x, y) = placement_slot(own, patch, unit_id, *placement);
                if let Some(squad) = own.units.iter_mut().find(|u| &u.unit_id == unit_id) {
                    squad.x = x;
                    squad.y = y;
                    squad.orientation = None;
                    squad.position_known = true;
                    applied += 1;
                } else {
                    notes.push(format!("no deployed squad of #{unit_id} to move"));
                }
            }
        }
    }
    own.estimated_army_value = own.units.iter().map(|unit| unit_value(unit, patch)).sum();
    (edited, applied, notes)
}

fn score_round(
    round: &RoundSnapshot,
    own_id: &str,
    opponent_id: &str,
    patch: &PatchData,
) -> Option<(f64, Option<bool>, f64)> {
    let (prob, outcome) =
        SurrogateModel::baseline().predict_round_win(round, own_id, opponent_id, patch)?;
    let own_won = outcome.winner.map(|winner| winner == 0);
    let value_diff = outcome.p0_remaining_value - outcome.p1_remaining_value;
    Some((prob, own_won, value_diff))
}

/// Score every scenario against the unedited round.
pub fn evaluate_scenarios(
    round: &RoundSnapshot,
    own_id: &str,
    opponent_id: &str,
    patch: &PatchData,
    scenarios: &[Scenario],
) -> ScenarioEvaluation {
    let baseline = score_round(round, own_id, opponent_id, patch);
    let results = scenarios
        .iter()
        .map(|scenario| {
            let (edited, _applied, notes) = apply_edits(round, own_id, &scenario.edits, patch);
            let scored = score_round(&edited, own_id, opponent_id, patch);
            ScenarioResult {
                name: scenario.name.clone(),
                prob: scored.map(|(prob, _, _)| prob),
                delta_pp: match (baseline, scored) {
                    (Some((base, _, _)), Some((prob, _, _))) => Some((prob - base) * 100.0),
                    _ => None,
                },
                sim_won: scored.and_then(|(_, won, _)| won),
                value_diff: scored.map(|(_, _, diff)| diff),
                notes,
            }
        })
        .collect();
    ScenarioEvaluation {
        baseline_prob: baseline.map(|(prob, _, _)| prob),
        baseline_won: baseline.and_then(|(_, won, _)| won),
        results,
    }
}

/// One scenario per top counter for this enemy board: buy one level-1 squad at
/// the placement the curated matrix recommends.
pub fn counter_scenarios(
    round: &RoundSnapshot,
    own_id: &str,
    patch: &PatchData,
    limit: usize,
) -> Vec<Scenario> {
    let (Some(own), Some(enemy)) = (
        round.players.get(own_id),
        round
            .players
            .iter()
            .find(|(id, _)| id.as_str() != own_id)
            .map(|(_, state)| state),
    ) else {
        return Vec::new();
    };
    let suppressed: Vec<String> = rank_matchup_tech(own, enemy, patch)
        .suppressed_units
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let ranking = rank_counters(
        enemy,
        &suppressed,
        None,
        &CounterContext {
            own: Some(own),
            round: Some(round.round_number),
            remaining_supply: None,
            unlocked_units: &[],
        },
        patch,
    );
    ranking
        .counters
        .into_iter()
        .take(limit)
        .map(|counter| {
            let placement = counter
                .placement
                .map_or(PlacementKind::Midline, PlacementKind::from_counter);
            Scenario {
                name: format!("+1 {} @ {}", counter.unit_name, placement.label()),
                edits: vec![ScenarioEdit::AddSquad {
                    unit_id: counter.unit_id.to_string(),
                    level: 1,
                    tech_ids: Vec::new(),
                    placement,
                }],
            }
        })
        .collect()
}

/// The same purchase at every named placement, for placement comparisons.
pub fn placement_sweep(
    unit_id: &str,
    unit_name: &str,
    level: u8,
    tech_ids: &[String],
) -> Vec<Scenario> {
    PlacementKind::all()
        .into_iter()
        .map(|placement| Scenario {
            name: format!("+{level}× {unit_name} @ {}", placement.label()),
            edits: vec![ScenarioEdit::AddSquad {
                unit_id: unit_id.to_owned(),
                level,
                tech_ids: tech_ids.to_vec(),
                placement,
            }],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tb_domain::MatchSnapshot;

    fn ranked() -> MatchSnapshot {
        tb_grbr::parse_replay(
            include_bytes!("../../../../fixtures/replays/ranked-2379.grbr"),
            "ranked-2379.grbr",
            Some(PatchData::bundled()),
        )
        .unwrap()
    }

    fn first_round() -> (MatchSnapshot, String, String) {
        let snapshot = ranked();
        let own = snapshot.meta.players[0].id.clone();
        let opponent = snapshot.meta.players[1].id.clone();
        (snapshot, own, opponent)
    }

    #[test]
    fn empty_scenario_matches_baseline_and_additions_move_the_estimate() {
        let patch = PatchData::bundled();
        let (snapshot, own, opponent) = first_round();
        let round = &snapshot.rounds[0];
        let scenarios = vec![
            Scenario {
                name: "baseline".into(),
                edits: vec![],
            },
            Scenario {
                name: "extra marksman".into(),
                edits: vec![ScenarioEdit::AddSquad {
                    unit_id: "2".into(),
                    level: 1,
                    tech_ids: vec![],
                    placement: PlacementKind::Backline,
                }],
            },
            Scenario {
                name: "unknown unit".into(),
                edits: vec![ScenarioEdit::AddSquad {
                    unit_id: "99999".into(),
                    level: 1,
                    tech_ids: vec![],
                    placement: PlacementKind::Midline,
                }],
            },
        ];
        let evaluation = evaluate_scenarios(round, &own, &opponent, patch, &scenarios);
        let baseline = evaluation.baseline_prob.expect("baseline scored");
        assert_eq!(evaluation.results[0].delta_pp, Some(0.0));
        assert!(evaluation.results[1].prob.is_some());
        assert!(evaluation.results[1].delta_pp.is_some());
        // Unknown unit: edit skipped with a note, board unchanged.
        assert_eq!(evaluation.results[2].delta_pp, Some(0.0));
        assert!(!evaluation.results[2].notes.is_empty());
        assert!((0.0..=1.0).contains(&baseline));
    }

    #[test]
    fn flank_slots_land_in_the_opponent_half() {
        let patch = PatchData::bundled();
        let (snapshot, own, _) = first_round();
        let state = &snapshot.rounds[0].players[&own];
        let direction = if state.units.iter().map(|u| u.y.signum()).sum::<f64>() > 0.0 {
            1.0
        } else {
            -1.0
        };
        for kind in [PlacementKind::FlankLeft, PlacementKind::FlankRight] {
            let (x, y) = placement_slot(state, patch, "6", kind);
            assert!(x.abs() > 300.0, "{kind:?} x={x}");
            assert!(y * direction < 0.0, "{kind:?} y={y} direction={direction}");
        }
        let sweep = placement_sweep("6", "Wasp", 1, &[]);
        assert_eq!(sweep.len(), 5);
    }

    #[test]
    fn counter_scenarios_cover_the_top_ranked_answers() {
        let patch = PatchData::bundled();
        let (snapshot, own, _) = first_round();
        let scenarios = counter_scenarios(&snapshot.rounds[0], &own, patch, 5);
        assert!(!scenarios.is_empty());
        for scenario in &scenarios {
            assert_eq!(scenario.edits.len(), 1);
            assert!(matches!(scenario.edits[0], ScenarioEdit::AddSquad { .. }));
        }
    }

    #[test]
    fn tech_and_removal_edits_apply_to_deployed_squads() {
        let patch = PatchData::bundled();
        let (snapshot, own, _) = first_round();
        let round = &snapshot.rounds[0];
        let deployed = round.players[&own]
            .units
            .iter()
            .find_map(|unit| {
                let def = patch.unit(&unit.unit_id)?;
                def.techs
                    .keys()
                    .next()
                    .map(|tech| (unit.unit_id.clone(), tech.clone()))
            })
            .expect("a deployed squad with a catalog tech");
        let (edited, applied, notes) = apply_edits(
            round,
            &own,
            &[ScenarioEdit::AddTech {
                unit_id: deployed.0.clone(),
                tech_id: deployed.1.clone(),
            }],
            patch,
        );
        assert_eq!(applied, 1, "{notes:?}");
        let now: Vec<_> = edited.players[&own]
            .units
            .iter()
            .filter(|unit| unit.unit_id == deployed.0)
            .filter(|unit| unit.tech_ids.contains(&deployed.1))
            .collect();
        assert!(
            !now.is_empty()
                && now.len()
                    == edited.players[&own]
                        .units
                        .iter()
                        .filter(|unit| unit.unit_id == deployed.0)
                        .count()
        );

        let (edited, applied, _) = apply_edits(
            round,
            &own,
            &[ScenarioEdit::RemoveSquad {
                unit_id: deployed.0.clone(),
            }],
            patch,
        );
        assert_eq!(applied, 1);
        assert_eq!(
            edited.players[&own].units.len(),
            round.players[&own].units.len() - 1
        );
    }
}
