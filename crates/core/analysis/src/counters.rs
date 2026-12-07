//! Counter analysis: rank responses to an enemy army from the curated matrix and base stats.

use std::collections::{BTreeMap, BTreeSet};

use tb_domain::PatchData;

use crate::armory::{ArmoryUnit, id_order};
use crate::counter_matrix::CounterMatrix;

/// Most squads of one unit type in a composition.
pub const MAX_SQUADS: u32 = 99;
pub const COUNTERS_PREFIX: &str = "#counters=";

/// Squad counts by unit ID.
pub type Army = BTreeMap<String, u32>;

/// Count squads per catalog unit. Unknown units and squads above the limit are skipped.
pub fn count_squads<'a>(
    unit_ids: impl IntoIterator<Item = &'a str>,
    patch: &PatchData,
) -> (Army, u32) {
    let (mut army, mut skipped) = (Army::new(), 0);
    for id in unit_ids {
        let count = army.get(id).copied().unwrap_or(0);
        if patch.unit(id).is_none() || count >= MAX_SQUADS {
            skipped += 1;
        } else {
            army.insert(id.to_owned(), count + 1);
        }
    }
    (army, skipped)
}

fn valid_count(n: u32) -> bool {
    (1..=MAX_SQUADS).contains(&n)
}

/// `#counters=<catalog>;<id>:<count>,…` in roster order.
pub fn encode_counters(army: &Army, patch: &PatchData) -> String {
    let mut ids: Vec<&String> = patch.units.keys().collect();
    ids.sort_by(|a, b| id_order(a).cmp(&id_order(b)));
    let entries: Vec<String> = ids
        .into_iter()
        .filter_map(|id| {
            army.get(id)
                .filter(|n| valid_count(**n))
                .map(|n| format!("{id}:{n}"))
        })
        .collect();
    format!("{COUNTERS_PREFIX}{};{}", patch.version, entries.join(","))
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CounterLinkError {
    #[error("Invalid counter link.")]
    Invalid,
    #[error("Counter link requires catalog {0}.")]
    Catalog(String),
    #[error("Counter link contains an invalid unit or quantity.")]
    Entry,
}

pub fn decode_counters(fragment: &str, patch: &PatchData) -> Result<Army, CounterLinkError> {
    let body = fragment
        .strip_prefix(COUNTERS_PREFIX)
        .filter(|_| fragment.len() <= 4096);
    let mut parts = body.ok_or(CounterLinkError::Invalid)?.split(';');
    let (Some(version), Some(army), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(CounterLinkError::Invalid);
    };
    if version != patch.version {
        return Err(CounterLinkError::Catalog(version.to_owned()));
    }
    let mut entries = Army::new();
    for pair in army.split(',').filter(|_| !army.is_empty()) {
        let (id, count) = pair.split_once(':').ok_or(CounterLinkError::Entry)?;
        let count_ok = !count.is_empty()
            && count.len() <= 2
            && !count.starts_with('0')
            && count.bytes().all(|b| b.is_ascii_digit());
        if !count_ok || entries.contains_key(id) || patch.unit(id).is_none() {
            return Err(CounterLinkError::Entry);
        }
        entries.insert(
            id.to_owned(),
            count.parse().map_err(|_| CounterLinkError::Entry)?,
        );
    }
    Ok(entries)
}

/// How well a candidate answers one enemy unit: −3 (cannot hit it) to 3 (strong answer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matchup {
    pub fit: i8,
    pub reason: String,
}

fn result(fit: i8, reason: impl Into<String>) -> Matchup {
    Matchup {
        fit,
        reason: reason.into(),
    }
}

/// Beam units whose damage ramps on one target.
const RAMPING_BEAMS: [&str; 2] = ["4", "8"];

pub fn matchup(candidate: &ArmoryUnit<'_>, enemy: &ArmoryUnit<'_>) -> Matchup {
    let (c, e) = (candidate.unit, enemy.unit);
    if !candidate.reaches(enemy) {
        return result(
            -3,
            format!(
                "Base attack cannot target {}",
                if e.is_air { "air" } else { "ground" }
            ),
        );
    }
    if c.id == e.id {
        return result(0, "Mirror matchup");
    }
    let swarm = enemy.has_role("chaff") || enemy.reference.is_some_and(|r| r.members >= 8);
    let clear = candidate.has_role("chaff-clear");
    let concentrated = candidate.has_role("single-target");
    let control = candidate.has_role("control");
    let enemy_hp = enemy.hp();
    let heavy = enemy.has_role("giant") || enemy.has_role("titan") || enemy_hp >= 14_000;
    let range = c.range.unwrap_or(0.0) - e.range.unwrap_or(0.0);
    let unanswered = !enemy.reaches(candidate);
    if swarm && clear {
        return result(3, "Clears groups of small units");
    }
    if swarm && concentrated {
        let reason = if control {
            "Many targets can tie up the control beam"
        } else {
            "Many targets can absorb single-target fire"
        };
        return result(if unanswered { 0 } else { -2 }, reason);
    }
    if unanswered {
        return result(3, "Enemy base attack cannot return fire");
    }
    if candidate.has_role("chaff") && enemy.has_role("chaff-clear") {
        return result(-2, "Enemy is equipped to clear groups");
    }
    if heavy && control {
        return if enemy_hp > 20_000 {
            result(
                1,
                "Needs protection while the control beam builds on a high-HP target",
            )
        } else {
            result(
                3,
                "Can take control of a valuable target after chaff clears",
            )
        };
    }
    if heavy && concentrated {
        if enemy_hp > 20_000 {
            if RAMPING_BEAMS.contains(&c.id.as_str()) && range >= -35.0 {
                return result(3, "Ramping beam damage rewards staying on one large target");
            }
            return result(
                if range >= 0.0 { 2 } else { 1 },
                "Needs a screen to sustain fire against a high-HP target",
            );
        }
        if candidate.hp() < 3_000 && range < 25.0 {
            return result(1, "Needs a screen to keep firing at a heavy target");
        }
        return result(3, "Concentrates fire on high-HP targets");
    }
    if heavy && clear && !concentrated {
        return result(-2, "Group damage can struggle against high HP");
    }
    let (c_speed, e_speed) = (c.speed.unwrap_or(0.0), e.speed.unwrap_or(0.0));
    let ranged = c.range.is_some() && e.range.is_some();
    if ranged && range >= 25.0 && e_speed <= c_speed + 3.0 {
        return result(2, format!("Opens fire {range} m earlier at base range"));
    }
    if ranged && range <= -30.0 && c_speed <= e_speed + 3.0 {
        return result(-1, format!("Enemy outranges this unit by {} m", -range));
    }
    result(0, "No clear base-stat advantage")
}

/// Most entries in each Armory matchup list.
pub const ARMORY_MATCHUPS: usize = 5;

/// Units the inspected unit beats and loses to, as `(id, name)` pairs, strongest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArmoryMatchups {
    pub strong_against: Vec<(String, String)>,
    pub weak_against: Vec<(String, String)>,
}

/// Rank Armory matchups from the curated matrix. Pairs the matrix does not cover, and air
/// targets that an active tech newly lets the inspected unit hit, use the base-stat heuristic.
/// Tech-driven matchups are listed first because they reflect the selected loadout.
pub fn armory_matchups(
    inspected: &ArmoryUnit<'_>,
    roster: &[ArmoryUnit<'_>],
    active_tech_ids: &[String],
) -> ArmoryMatchups {
    let matrix = CounterMatrix::bundled();
    let id = inspected.unit.id.as_str();
    let curated = matrix.covers(id);
    // (tech-driven, score 1..=5, id, name)
    let mut strong = Vec::new();
    let mut weak = Vec::new();
    for other in roster.iter().filter(|other| other.unit.id != id) {
        let other_id = other.unit.id.as_str();
        let tech_reach = other.unit.is_air
            && !inspected.reaches(other)
            && inspected.reaches_with_techs(other, active_tech_ids);
        let (advantage, disadvantage) = if curated && matrix.covers(other_id) && !tech_reach {
            let advantage = matrix.counter(other_id, id).map_or(0, |c| c.score);
            let avoided = matrix.avoid(other_id, id).map_or(0, |_| 3);
            let countered = matrix.counter(id, other_id).map_or(0, |c| c.score);
            (advantage, countered.max(avoided))
        } else {
            // Shift heuristic strengths 1..=3 onto the curated 2..=4 range.
            let heuristic = |s: u8| if s > 0 { s + 1 } else { 0 };
            (
                heuristic(inspected.matchup_strength(other, active_tech_ids, &[])),
                heuristic(other.matchup_strength(inspected, &[], active_tech_ids)),
            )
        };
        let (id, name) = (other.unit.id.clone(), other.unit.name.clone());
        match advantage.cmp(&disadvantage) {
            std::cmp::Ordering::Greater => strong.push((tech_reach, advantage, id, name)),
            std::cmp::Ordering::Less => weak.push((tech_reach, disadvantage, id, name)),
            std::cmp::Ordering::Equal => {}
        }
    }
    let finish = |mut list: Vec<(bool, u8, String, String)>| {
        list.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(b.1.cmp(&a.1))
                .then_with(|| a.3.cmp(&b.3))
        });
        list.into_iter()
            .take(ARMORY_MATCHUPS)
            .map(|(_, _, id, name)| (id, name))
            .collect()
    };
    ArmoryMatchups {
        strong_against: finish(strong),
        weak_against: finish(weak),
    }
}

/// A tech that changes the matchup, when one exists.
pub fn tech_caveat(unit: &ArmoryUnit<'_>, enemy: &ArmoryUnit<'_>) -> Option<String> {
    let tech_with = |owner: &ArmoryUnit<'_>, role: &str| {
        owner
            .unit
            .techs
            .values()
            .find(|t| t.added_roles.iter().any(|r| r == role))
            .map(|t| t.name.clone())
    };
    if !unit.reaches(enemy)
        && enemy.unit.is_air
        && let Some(tech) = tech_with(unit, "anti-air")
    {
        return Some(format!("{}'s {tech} changes air coverage.", unit.unit.name));
    }
    if !enemy.reaches(unit)
        && unit.unit.is_air
        && let Some(tech) = tech_with(enemy, "anti-air")
    {
        return Some(format!("{}'s {tech} can answer air.", enemy.unit.name));
    }
    if unit.unit.id == "12" || enemy.unit.id == "12" {
        let intercept = tech_with(unit, "missile-interception")
            .or_else(|| tech_with(enemy, "missile-interception"));
        if let Some(tech) = intercept {
            return Some(format!("{tech} can reduce incoming missile damage."));
        }
    }
    None
}

#[derive(Debug, Clone)]
pub struct EnemySquads<'a> {
    pub unit: ArmoryUnit<'a>,
    pub quantity: u32,
    pub spend: f64,
}

#[derive(Debug, Clone)]
pub struct Pairing<'a> {
    pub enemy: EnemySquads<'a>,
    pub matchup: Matchup,
}

#[derive(Debug, Clone)]
pub struct Candidate<'a> {
    pub unit: ArmoryUnit<'a>,
    pub answers: Vec<Pairing<'a>>,
    pub concerns: Vec<Pairing<'a>>,
    pub exposed: f64,
    /// Supply-weighted mean fit.
    pub fit: f64,
    /// Percent of enemy supply this unit answers.
    pub share: f64,
    /// Suggested squad range.
    pub low: u32,
    pub high: u32,
    pub warnings: Vec<String>,
    /// A cheap screen that soaks single-target fire.
    pub soak: bool,
    pub value: f64,
}

#[derive(Debug, Clone)]
pub struct CounterReport<'a> {
    pub squads: u32,
    pub supply: f64,
    pub counters: Vec<Candidate<'a>>,
    pub avoid: Vec<Candidate<'a>>,
    pub screens: Vec<ArmoryUnit<'a>>,
}

pub fn counter_report<'a>(roster: &[ArmoryUnit<'a>], army: &Army) -> CounterReport<'a> {
    let enemies: Vec<EnemySquads<'a>> = roster
        .iter()
        .filter_map(|unit| {
            let quantity = *army.get(&unit.unit.id).filter(|n| valid_count(**n))?;
            Some(EnemySquads {
                unit: unit.clone(),
                quantity,
                spend: unit.unit.cost * f64::from(quantity),
            })
        })
        .collect();
    let supply: f64 = enemies.iter().map(|e| e.spend).sum();
    let squads = enemies.iter().map(|e| e.quantity).sum();
    let ranked: Vec<Candidate<'a>> = roster
        .iter()
        .filter(|u| u.unit.cost > 0.0)
        .map(|unit| {
            let pairs: Vec<Pairing<'a>> = enemies
                .iter()
                .map(|e| Pairing {
                    enemy: e.clone(),
                    matchup: matchup(unit, &e.unit),
                })
                .collect();
            let by = |positive: bool| {
                let mut list: Vec<_> = pairs
                    .iter()
                    .filter(|p| {
                        if positive {
                            p.matchup.fit > 0
                        } else {
                            p.matchup.fit < 0
                        }
                    })
                    .cloned()
                    .collect();
                list.sort_by(|a, b| {
                    let order = if positive {
                        b.matchup.fit.cmp(&a.matchup.fit)
                    } else {
                        a.matchup.fit.cmp(&b.matchup.fit)
                    };
                    order.then(b.enemy.spend.total_cmp(&a.enemy.spend))
                });
                list
            };
            let (answers, concerns) = (by(true), by(false));
            let covered: f64 = answers.iter().map(|p| p.enemy.spend).sum();
            let exposed = concerns.iter().map(|p| p.enemy.spend).sum();
            let fit = if supply > 0.0 {
                pairs
                    .iter()
                    .map(|p| f64::from(p.matchup.fit) * p.enemy.spend)
                    .sum::<f64>()
                    / supply
            } else {
                0.0
            };
            let cost = unit.unit.cost;
            let low = ((covered * 0.75 / cost).floor() as u32).max(1);
            let high = ((covered / cost).ceil() as u32).max(low);
            let warnings: BTreeSet<String> = pairs
                .iter()
                .filter_map(|p| tech_caveat(unit, &p.enemy.unit))
                .collect();
            let soak = unit.has_role("chaff")
                && enemies.iter().any(|e| {
                    e.unit.reaches(unit)
                        && e.unit.has_role("single-target")
                        && !e.unit.has_role("chaff-clear")
                });
            Candidate {
                unit: unit.clone(),
                answers,
                concerns,
                exposed,
                fit,
                share: if supply > 0.0 {
                    covered / supply * 100.0
                } else {
                    0.0
                },
                low,
                high,
                warnings: warnings.into_iter().collect(),
                soak,
                value: 100.0 * fit.max(0.0) / cost,
            }
        })
        .collect();

    let mut counters: Vec<_> = ranked
        .iter()
        .filter(|c| c.fit > 0.0 && !c.answers.is_empty())
        .cloned()
        .collect();
    counters.sort_by(|a, b| {
        b.fit
            .total_cmp(&a.fit)
            .then(b.value.total_cmp(&a.value))
            .then(a.unit.unit.name.cmp(&b.unit.unit.name))
    });
    counters.truncate(10);
    let mut avoid: Vec<_> = ranked
        .iter()
        .filter(|c| c.exposed > 0.0 && c.exposed >= supply / 3.0 && c.fit < 0.0)
        .cloned()
        .collect();
    avoid.sort_by(|a, b| {
        a.fit
            .total_cmp(&b.fit)
            .then(b.unit.unit.cost.total_cmp(&a.unit.unit.cost))
    });
    avoid.truncate(3);
    let mut screens: Vec<_> = ranked.iter().filter(|c| c.soak && c.fit >= -1.0).collect();
    screens.sort_by(|a, b| {
        a.unit
            .unit
            .cost
            .total_cmp(&b.unit.unit.cost)
            .then(b.fit.total_cmp(&a.fit))
    });
    let screens = screens
        .into_iter()
        .take(3)
        .map(|c| c.unit.clone())
        .collect();
    CounterReport {
        squads,
        supply,
        counters,
        avoid,
        screens,
    }
}
