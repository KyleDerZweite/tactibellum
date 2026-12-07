//! Counter recommendations and a synthetic fight estimate for manually entered armies.

use std::collections::{BTreeMap, BTreeSet};

use tb_domain::catalog::UnitReferenceData;
use tb_domain::{BoardUnit, PatchData, PatchTech, PlayerRoundState, RoundSnapshot, UnitStatus};

use crate::armory::roster;
use crate::counters::{Army, MAX_SQUADS, counter_report_with, matchup};
use crate::metrics::unit_value;
use crate::{CounterRecommendation, SurrogateModel, analyze_matchup_tech};

pub type UnitId = u32;
pub type LiveArmy = Vec<(UnitId, u32, u8)>;
pub type LiveLoadout = BTreeMap<UnitId, Vec<u32>>;

/// Bound the quadratic fight simulation for interactive use.
pub const SIM_SQUADS_PER_SIDE: usize = 96;

#[derive(Debug, Clone, PartialEq)]
pub struct LiveCounter {
    pub unit_id: UnitId,
    pub unit_name: String,
    pub fit: f64,
    pub reason: String,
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
    pub tech_recommendations: Vec<LiveTechRecommendation>,
    pub enemy_techs: Vec<EnemyCounterTech>,
    pub round_win_prob: Option<f64>,
    /// Side 0 is your army. With a probability and no winner, both sides survived or both fell.
    pub sim_winner: Option<usize>,
    pub sim_value_diff: Option<f64>,
    pub simulation_over_limit: bool,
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
    let counter_report = counter_report_with(&roster(patch, refs), &army, |candidate, target| {
        let mut pairing = matchup(candidate, target);
        if candidate.unit.is_air && candidate.reaches(target) {
            let id = target.unit.id.as_str();
            if air_upgrades.contains(id) {
                pairing.fit -= 1;
            } else if air_gaps.contains(id) {
                pairing.fit += 1;
            }
        }
        pairing
    });

    report.counters = counter_report
        .counters
        .into_iter()
        .filter_map(|counter| {
            let unit = counter.unit.unit;
            if tech_report
                .suppressed_units
                .iter()
                .any(|(id, _)| id == &unit.id)
            {
                return None;
            }
            Some(LiveCounter {
                unit_id: unit.id.parse().ok()?,
                unit_name: unit.name.clone(),
                fit: counter.fit,
                reason: counter.answers.first()?.matchup.reason.clone(),
            })
        })
        .collect();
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
