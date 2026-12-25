//! Matchups between two units from the curated matrix and base stats.

use tb_domain::{Text, text};

use crate::armory::ArmoryUnit;
use crate::counter_matrix::CounterMatrix;

/// Most squads of one unit type in a composition.
pub const MAX_SQUADS: u32 = 99;

/// How well a candidate answers one enemy unit: −3 (cannot hit it) to 3 (strong answer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matchup {
    pub fit: i8,
    pub reason: Text,
}

fn result(fit: i8, reason: Text) -> Matchup {
    Matchup { fit, reason }
}

/// Beam units whose damage ramps on one target.
const RAMPING_BEAMS: [&str; 2] = ["4", "8"];

pub fn matchup(candidate: &ArmoryUnit<'_>, enemy: &ArmoryUnit<'_>) -> Matchup {
    let (c, e) = (candidate.unit, enemy.unit);
    if !candidate.reaches(enemy) {
        return result(
            -3,
            if e.is_air {
                text!("Base attack cannot target air")
            } else {
                text!("Base attack cannot target ground")
            },
        );
    }
    if c.id == e.id {
        return result(0, text!("Mirror matchup"));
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
        return result(3, text!("Clears groups of small units"));
    }
    if swarm && concentrated {
        let reason = if control {
            text!("Many targets can tie up the control beam")
        } else {
            text!("Many targets can absorb single-target fire")
        };
        return result(if unanswered { 0 } else { -2 }, reason);
    }
    if unanswered {
        return result(3, text!("Enemy base attack cannot return fire"));
    }
    if candidate.has_role("chaff") && enemy.has_role("chaff-clear") {
        return result(-2, text!("Enemy is equipped to clear groups"));
    }
    if heavy && control {
        return if enemy_hp > 20_000 {
            result(
                1,
                text!("Needs protection while the control beam builds on a high-HP target"),
            )
        } else {
            result(
                3,
                text!("Can take control of a valuable target after chaff clears"),
            )
        };
    }
    if heavy && concentrated {
        if enemy_hp > 20_000 {
            if RAMPING_BEAMS.contains(&c.id.as_str()) && range >= -35.0 {
                return result(
                    3,
                    text!("Ramping beam damage rewards staying on one large target"),
                );
            }
            return result(
                if range >= 0.0 { 2 } else { 1 },
                text!("Needs a screen to sustain fire against a high-HP target"),
            );
        }
        if candidate.hp() < 3_000 && range < 25.0 {
            return result(1, text!("Needs a screen to keep firing at a heavy target"));
        }
        return result(3, text!("Concentrates fire on high-HP targets"));
    }
    if heavy && clear && !concentrated {
        return result(-2, text!("Group damage can struggle against high HP"));
    }
    let (c_speed, e_speed) = (c.speed.unwrap_or(0.0), e.speed.unwrap_or(0.0));
    let ranged = c.range.is_some() && e.range.is_some();
    if ranged && range >= 25.0 && e_speed <= c_speed + 3.0 {
        return result(2, text!("Opens fire {} m earlier at base range", range));
    }
    if ranged && range <= -30.0 && c_speed <= e_speed + 3.0 {
        return result(-1, text!("Enemy outranges this unit by {} m", -range));
    }
    result(0, text!("No clear base-stat advantage"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::armory::roster;
    use tb_domain::PatchData;
    use tb_domain::catalog::UnitReferenceData;

    #[test]
    fn a_ground_only_unit_never_answers_air() {
        let roster = roster(PatchData::bundled(), UnitReferenceData::bundled());
        for air in roster.iter().filter(|unit| unit.unit.is_air) {
            for unit in roster.iter().filter(|unit| !unit.unit.can_target_air) {
                assert_eq!(matchup(unit, air).fit, -3, "{}", unit.unit.name);
            }
        }
    }
}
