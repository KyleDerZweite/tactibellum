//! Rule findings. Each rule explains its formula and links to board evidence.

use std::collections::BTreeMap;

use tb_board::{
    FLANK_OPENS_IN_ROUND, Rect, Side, TOWER_DEFENSE_RADIUS, TOWERS, board_side, flank_zones,
    has_standard_board,
};
use tb_domain::{ActionKind, BoardUnit, MatchSnapshot, PatchData, PlayerRoundState, Text, text};

use crate::metrics::{
    Lane, composition, flank_lane, has_role, lane_region, positioned_units, spatial, unit_value,
    world_lane,
};
use crate::report::{CompositionRole, Highlight, RuleFinding, RuleId, Severity, UnitHighlight};
use crate::rounds::{PlayerRound, analysis_rounds, supports_rules};

/// A rule: findings for a whole match.
pub type Rule = fn(&MatchSnapshot, &PatchData, &[PlayerRound<'_>]) -> Vec<RuleFinding>;

pub const RULES: [Rule; 6] = [
    anti_air_gap,
    chaff_ratio,
    deployment_waste,
    tech_overcommit,
    flank_exposure,
    lane_imbalance,
];

struct Details<'a> {
    rule_id: RuleId,
    severity: Severity,
    title: Text,
    message: Text,
    formula: &'a str,
    evidence: &'a [(&'a str, f64)],
    highlight: Highlight,
}

fn finding(
    round_number: u32,
    player_id: &str,
    details: Details<'_>,
    qualifier: Option<&str>,
) -> RuleFinding {
    let qualifier = qualifier.map_or("null".to_owned(), |q| format!("{q:?}"));
    RuleFinding {
        id: format!(
            "[{round_number},{player_id:?},{:?},{qualifier}]",
            details.rule_id.key()
        ),
        rule_id: details.rule_id,
        severity: details.severity,
        round_number,
        player_id: player_id.to_owned(),
        title: details.title,
        message: details.message,
        formula: details.formula.to_owned(),
        evidence: details
            .evidence
            .iter()
            .map(|(k, v)| ((*k).to_owned(), *v))
            .collect::<BTreeMap<_, _>>(),
        highlight: details.highlight,
    }
}

fn highlights<'a>(
    player_id: &str,
    units: impl IntoIterator<Item = &'a BoardUnit>,
) -> Vec<UnitHighlight> {
    units
        .into_iter()
        .map(|u| UnitHighlight {
            player_id: player_id.to_owned(),
            instance_id: u.instance_id.clone(),
        })
        .collect()
}

fn with_role<'a>(
    state: &'a PlayerRoundState,
    patch: &'a PatchData,
    role: CompositionRole,
) -> impl Iterator<Item = &'a BoardUnit> {
    state.units.iter().filter(move |u| has_role(u, patch, role))
}

pub fn anti_air_gap(
    snapshot: &MatchSnapshot,
    patch: &PatchData,
    rounds: &[PlayerRound<'_>],
) -> Vec<RuleFinding> {
    if !supports_rules(snapshot) {
        return Vec::new();
    }
    let mut findings = Vec::new();
    for round in rounds {
        let Some(opponent) = round.opponent else {
            continue;
        };
        if !round.composition.roles_complete {
            continue;
        }
        let enemy = composition(opponent, patch);
        if !enemy.roles_complete {
            continue;
        }
        let enemy_air_value = enemy.values[&CompositionRole::Air];
        let enemy_air_share = enemy.metrics.shares[&CompositionRole::Air];
        let anti_air_share = round.composition.metrics.shares[&CompositionRole::AntiAir];
        if enemy_air_value < 300.0 || enemy_air_share < 0.25 || anti_air_share >= 0.2 {
            continue;
        }
        let mut units = highlights(
            &opponent.player_id,
            with_role(opponent, patch, CompositionRole::Air),
        );
        units.extend(highlights(
            round.player_id,
            with_role(round.state, patch, CompositionRole::AntiAir),
        ));
        findings.push(finding(
            round.round_number,
            round.player_id,
            Details {
                rule_id: RuleId::AntiAirGap,
                severity: Severity::Warning,
                title: text!("Low anti-air coverage"),
                message: text!("The opponent has substantial air value while few of your units can target air."),
                formula: "Enemy air value ≥ 300 and ≥ 25% of their board value, with friendly anti-air below 20% of friendly board value.",
                evidence: &[
                    ("enemyAirValue", enemy_air_value),
                    ("enemyAirShare", enemy_air_share),
                    ("antiAirShare", anti_air_share),
                    ("antiAirValue", round.composition.values[&CompositionRole::AntiAir]),
                ],
                highlight: Highlight { region: None, units },
            },
            None,
        ));
    }
    findings
}

pub fn chaff_ratio(
    snapshot: &MatchSnapshot,
    patch: &PatchData,
    rounds: &[PlayerRound<'_>],
) -> Vec<RuleFinding> {
    if !supports_rules(snapshot) {
        return Vec::new();
    }
    let mut findings = Vec::new();
    for round in rounds {
        let c = &round.composition;
        if round.round_number < 3 || !c.roles_complete || c.total == 0.0 {
            continue;
        }
        let chaff_share = c.metrics.shares[&CompositionRole::Chaff];
        let low = chaff_share < 0.15;
        if !low && chaff_share <= 0.5 {
            continue;
        }
        findings.push(finding(
            round.round_number,
            round.player_id,
            Details {
                rule_id: RuleId::ChaffRatio,
                severity: Severity::Info,
                title: if low {
                    text!("Low chaff share")
                } else {
                    text!("High chaff share")
                },
                message: if low {
                    text!("Chaff makes up less than 15% of your board value.")
                } else {
                    text!("Chaff makes up more than half of your board value.")
                },
                formula: "From round 3, chaff value ÷ board value is below 15% or above 50%.",
                evidence: &[
                    ("chaffShare", chaff_share),
                    ("chaffValue", c.values[&CompositionRole::Chaff]),
                    ("boardValue", c.total),
                ],
                highlight: Highlight {
                    region: None,
                    units: highlights(
                        round.player_id,
                        with_role(round.state, patch, CompositionRole::Chaff),
                    ),
                },
            },
            None,
        ));
    }
    findings
}

pub fn deployment_waste(
    snapshot: &MatchSnapshot,
    _patch: &PatchData,
    rounds: &[PlayerRound<'_>],
) -> Vec<RuleFinding> {
    if !supports_rules(snapshot) {
        return Vec::new();
    }
    let mut findings = Vec::new();
    for round in rounds {
        let e = &round.economy;
        let Some(carryover) = e.carryover_after_round else {
            continue;
        };
        let unused_slots = f64::from(e.deployment_capacity) - f64::from(e.deployments_used);
        let buys: Vec<_> = round
            .state
            .actions
            .iter()
            .filter(|a| a.kind == ActionKind::Buy && !a.undone)
            .collect();
        if carryover < 200.0
            || unused_slots < 1.0
            || buys.len() != e.deployments_used as usize
            || buys
                .iter()
                .any(|a| a.unit_id.is_none() || a.instance_id.is_none())
        {
            continue;
        }
        findings.push(finding(
            round.round_number,
            round.player_id,
            Details {
                rule_id: RuleId::DeploymentWaste,
                severity: Severity::Info,
                title: text!("Estimated unused deployment slot"),
                message: text!("The next ordinary checkpoint recorded at least 200 supply carried over after this round."),
                formula: "Two-slot capacity estimate − deployments used ≥ 1, and next adjacent ordinary checkpoint supply ≥ 200. Each live buy must match a counted deployment with a unit type and instance.",
                evidence: &[
                    ("carryoverAfterRound", carryover),
                    ("deploymentsUsed", f64::from(e.deployments_used)),
                    ("deploymentCapacity", f64::from(e.deployment_capacity)),
                    ("unusedSlots", unused_slots),
                ],
                highlight: Highlight::default(),
            },
            None,
        ));
    }
    findings
}

pub fn tech_overcommit(
    snapshot: &MatchSnapshot,
    patch: &PatchData,
    rounds: &[PlayerRound<'_>],
) -> Vec<RuleFinding> {
    if !supports_rules(snapshot) {
        return Vec::new();
    }
    let mut findings = Vec::new();
    for round in rounds {
        let Some(opponent) = round.opponent else {
            continue;
        };
        if !round.tech.complete
            || !round.composition.roles_complete
            || round.economy.tech_share < 0.2
        {
            continue;
        }
        let enemy = composition(opponent, patch);
        if !enemy.roles_complete {
            continue;
        }
        for (unit_id, &unit_tech_value) in &round.tech.by_unit {
            let Some(definition) = patch.unit(unit_id) else {
                continue;
            };
            if unit_tech_value < 400.0 {
                continue;
            }
            let concentration = unit_tech_value / round.tech.total;
            if concentration < 0.6 {
                continue;
            }
            let units: Vec<_> = round
                .state
                .units
                .iter()
                .filter(|u| &u.unit_id == unit_id)
                .collect();
            let counter = if units
                .iter()
                .all(|u| has_role(u, patch, CompositionRole::Air))
            {
                CompositionRole::AntiAir
            } else {
                CompositionRole::Chaff
            };
            let soft = |u: &&BoardUnit| {
                has_role(u, patch, CompositionRole::SingleTarget)
                    && !has_role(u, patch, CompositionRole::ChaffClear)
            };
            if units.is_empty() || (counter == CompositionRole::Chaff && !units.iter().all(soft)) {
                continue;
            }
            let enemy_counter_share = enemy.metrics.shares[&counter];
            if enemy_counter_share < 0.2 {
                continue;
            }
            let mut highlighted = highlights(round.player_id, units.iter().copied());
            highlighted.extend(highlights(
                &opponent.player_id,
                with_role(opponent, patch, counter),
            ));
            let message = if counter == CompositionRole::AntiAir {
                text!(
                    "Tech spending is concentrated on {}. The opposing board has substantial anti-air value.",
                    &definition.name
                )
            } else {
                text!(
                    "Tech spending is concentrated on {}. The opposing board has substantial chaff value.",
                    &definition.name
                )
            };
            findings.push(finding(
                round.round_number,
                round.player_id,
                Details {
                    rule_id: RuleId::TechOvercommit,
                    severity: Severity::Warning,
                    title: text!("Concentrated tech investment"),
                    message,
                    formula: "One deployed unit type has ≥ 400 tech value and ≥ 60% of researched tech value. Tech is ≥ 20% of army plus tech value. Enemy anti-air against air, or chaff against single-target units without chaff-clear, is ≥ 20% of enemy board value.",
                    evidence: &[
                        ("unitTechValue", unit_tech_value),
                        ("totalTechValue", round.tech.total),
                        ("techConcentration", concentration),
                        ("techShare", round.economy.tech_share),
                        ("enemyCounterShare", enemy_counter_share),
                        ("enemyCounterValue", enemy.values[&counter]),
                    ],
                    highlight: Highlight { region: None, units: highlighted },
                },
                Some(unit_id),
            ));
        }
    }
    findings
}

/// A 1v1 round where both boards are fully positioned and known to the catalog.
struct SpatialPair<'a> {
    round_number: u32,
    player_id: &'a str,
    side: Side,
    opponent_id: &'a str,
    friendly: Vec<&'a BoardUnit>,
    enemy: Vec<&'a BoardUnit>,
    state: &'a PlayerRoundState,
    opponent: &'a PlayerRoundState,
}

fn spatial_pairs<'a>(snapshot: &'a MatchSnapshot, patch: &PatchData) -> Vec<SpatialPair<'a>> {
    if !supports_rules(snapshot) || !has_standard_board(snapshot) {
        return Vec::new();
    }
    let players: Vec<(&str, Side)> = snapshot
        .meta
        .players
        .iter()
        .map(|p| (p.id.as_str(), board_side(snapshot, &p.id)))
        .collect();
    let mut pairs = Vec::new();
    for round in analysis_rounds(snapshot) {
        for (index, &(player_id, side)) in players.iter().enumerate() {
            let (opponent_id, _) = players[1 - index];
            let (Some(state), Some(opponent)) =
                (round.players.get(player_id), round.players.get(opponent_id))
            else {
                continue;
            };
            let (friendly, enemy) = (positioned_units(state), positioned_units(opponent));
            if friendly.len() != state.units.len()
                || enemy.len() != opponent.units.len()
                || friendly
                    .iter()
                    .chain(&enemy)
                    .any(|u| patch.unit(&u.unit_id).is_none())
            {
                continue;
            }
            pairs.push(SpatialPair {
                round_number: round.round_number,
                player_id,
                side,
                opponent_id,
                friendly,
                enemy,
                state,
                opponent,
            });
        }
    }
    pairs
}

fn value_of<'a>(units: impl IntoIterator<Item = &'a &'a BoardUnit>, patch: &PatchData) -> f64 {
    units.into_iter().map(|u| unit_value(u, patch)).sum()
}

pub fn flank_exposure(
    snapshot: &MatchSnapshot,
    patch: &PatchData,
    _rounds: &[PlayerRound<'_>],
) -> Vec<RuleFinding> {
    let mut findings = Vec::new();
    for pair in spatial_pairs(snapshot, patch) {
        if pair.round_number < FLANK_OPENS_IN_ROUND {
            continue;
        }
        let enemy_side = pair.side.opposite();
        let defenses = spatial(
            pair.state,
            Some(pair.opponent),
            pair.side,
            pair.round_number,
            patch,
        )
        .map(|s| s.tower_defense)
        .unwrap_or_default();
        for defense in &defenses {
            let Some(tower) = TOWERS.iter().find(|t| t.id == defense.tower_id) else {
                continue;
            };
            let lane = world_lane(tower.at.x);
            let flank_units: Vec<_> = pair
                .enemy
                .iter()
                .filter(|u| flank_lane(enemy_side, u) == Some(lane))
                .collect();
            let frontal_units: Vec<_> = pair
                .enemy
                .iter()
                .filter(|u| world_lane(u.x) == lane && flank_lane(enemy_side, u).is_none())
                .collect();
            let opposing_lane_value: f64 = frontal_units.iter().map(|u| unit_value(u, patch)).sum();
            let other_tower_value = defenses
                .iter()
                .find(|d| d.tower_id != tower.id)
                .map_or(0.0, |d| d.friendly_value);
            let (friendly, flank_value) = (defense.friendly_value, defense.opposing_flank_value);
            let flank_threat = flank_value >= 300.0 && friendly < flank_value / 2.0;
            let tower_gap = opposing_lane_value >= 300.0
                && other_tower_value >= 300.0
                && friendly < other_tower_value / 4.0;
            if !flank_threat && !tower_gap {
                continue;
            }
            let tower_name = Text::new(tower.kind.label(), Vec::new());
            let radius = TOWER_DEFENSE_RADIUS;
            let region = if flank_threat {
                flank_zones(enemy_side)[usize::from(lane == Lane::Right)]
            } else {
                Rect {
                    x: tower.at.x - radius,
                    y: tower.at.y - radius,
                    width: 2.0 * radius,
                    height: 2.0 * radius,
                }
            };
            let units = if flank_threat {
                flank_units
            } else {
                frontal_units
            };
            findings.push(finding(
                pair.round_number,
                pair.player_id,
                Details {
                    rule_id: RuleId::FlankExposure,
                    severity: Severity::Warning,
                    title: match lane {
                        Lane::Left => text!("{} exposed on the world left", tower_name),
                        Lane::Right => text!("{} exposed on the world right", tower_name),
                    },
                    message: if flank_threat {
                        text!("Enemy flank value exceeds twice the friendly value near this tower.")
                    } else {
                        text!("The opponent has value on this half, while nearby friendly value is concentrated around your other tower.")
                    },
                    formula: if flank_threat {
                        "Enemy flank value on this world half ≥ 300 and friendly value within 100 m of the tower < half that value."
                    } else {
                        "Enemy non-flank value on this world half ≥ 300, other tower defense ≥ 300, and this tower defense < 25% of the other tower defense. Defense counts friendly value within 100 m."
                    },
                    evidence: &[
                        ("friendlyValue", friendly),
                        ("opposingFlankValue", flank_value),
                        ("opposingLaneValue", opposing_lane_value),
                        ("otherTowerFriendlyValue", other_tower_value),
                    ],
                    highlight: Highlight { region: Some(region), units: highlights(pair.opponent_id, units.into_iter().copied()) },
                },
                Some(tower.id),
            ));
        }
    }
    findings
}

pub fn lane_imbalance(
    snapshot: &MatchSnapshot,
    patch: &PatchData,
    _rounds: &[PlayerRound<'_>],
) -> Vec<RuleFinding> {
    let mut findings = Vec::new();
    for pair in spatial_pairs(snapshot, patch) {
        let flank_open = pair.round_number >= FLANK_OPENS_IN_ROUND;
        let enemy_side = pair.side.opposite();
        let own_main: Vec<_> = pair
            .friendly
            .iter()
            .filter(|u| !flank_open || flank_lane(pair.side, u).is_none())
            .collect();
        let enemy_main: Vec<_> = pair
            .enemy
            .iter()
            .filter(|u| !flank_open || flank_lane(enemy_side, u).is_none())
            .collect();
        let total: f64 = own_main.iter().map(|u| unit_value(u, patch)).sum();
        if total < 400.0 {
            continue;
        }
        for lane in [Lane::Left, Lane::Right] {
            let own_value: f64 = own_main
                .iter()
                .filter(|u| world_lane(u.x) == lane)
                .map(|u| unit_value(u, patch))
                .sum();
            let pressure: Vec<_> = enemy_main
                .iter()
                .filter(|u| world_lane(u.x) == lane)
                .map(|u| **u)
                .collect();
            let enemy_value = value_of(&pressure, patch);
            let other_lane_share = (total - own_value) / total;
            let gap = enemy_value - own_value;
            if other_lane_share < 0.8 || gap < 300.0 {
                continue;
            }
            findings.push(finding(
                pair.round_number,
                pair.player_id,
                Details {
                    rule_id: RuleId::LaneImbalance,
                    severity: Severity::Warning,
                    title: match lane {
                        Lane::Left => text!("Open world left lane"),
                        Lane::Right => text!("Open world right lane"),
                    },
                    message: text!("Most of your non-flank value is on the other half, while the opponent has a value advantage here."),
                    formula: "Friendly non-flank value ≥ 400, ≥ 80% of it on the opposite world half, and enemy non-flank value exceeds friendly value here by ≥ 300.",
                    evidence: &[
                        ("otherLaneShare", other_lane_share),
                        ("friendlyLaneValue", own_value),
                        ("enemyLaneValue", enemy_value),
                        ("laneValueGap", gap),
                        ("friendlyNonFlankValue", total),
                    ],
                    highlight: Highlight {
                        region: Some(lane_region(pair.side, lane)),
                        units: highlights(pair.opponent_id, pressure.iter().copied()),
                    },
                },
                None,
            ));
        }
    }
    findings
}
