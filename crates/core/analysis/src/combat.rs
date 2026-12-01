//! Stationary damage breakpoints: hits and time for one attacker to defeat one target.

use serde::Serialize;
use tb_domain::PatchData;
use tb_domain::catalog::{MAX_UNIT_LEVEL, PatchUnit};

/// A unit with its level and selected loadout.
#[derive(Debug, Clone, Default)]
pub struct CombatSelection {
    pub unit_id: String,
    pub level: u8,
    pub tech_ids: Vec<String>,
    pub item_ids: Vec<String>,
}

pub const ASSUMPTIONS: [&str; 3] = [
    "One stationary member attacks one full-health member already in range. Every main-weapon hit lands.",
    "The first impact occurs at zero seconds. Later hits use nominal cycle and burst intervals. Beam damage ramps while the target stays locked.",
    "Only selected unit techs and items are considered. Squad fire, secondary weapons, allies, officers and battlefield effects are excluded.",
];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Breakpoint {
    Available {
        hits: u64,
        one_hit: bool,
        ttk_seconds: f64,
        hp: u64,
        damage: u64,
        interval_seconds: f64,
    },
    Unavailable {
        reasons: Vec<String>,
    },
}

struct Resolved<'a> {
    unit: Option<&'a PatchUnit>,
    hp_rate: f64,
    damage_rate: f64,
    armor_per_level: u64,
}

fn resolve<'a>(
    patch: &'a PatchData,
    input: &CombatSelection,
    role: &str,
    reasons: &mut Vec<String>,
) -> Resolved<'a> {
    let unit = patch.unit(&input.unit_id);
    if unit.and_then(|u| u.combat.as_ref()).is_none() {
        reasons.push(format!(
            "{role}: no verified combat stats for unit {}.",
            input.unit_id
        ));
    }
    if !(1..=MAX_UNIT_LEVEL).contains(&input.level) {
        reasons.push(format!(
            "{role}: level must be an integer between 1 and {MAX_UNIT_LEVEL}."
        ));
    }
    let mut resolved = Resolved {
        unit,
        hp_rate: 0.0,
        damage_rate: 0.0,
        armor_per_level: 0,
    };
    let techs = unit.map(|u| &u.techs);
    for (kind, ids) in [("tech", &input.tech_ids), ("item", &input.item_ids)] {
        let mut seen = std::collections::BTreeSet::new();
        if !ids.iter().all(|id| seen.insert(id)) {
            reasons.push(format!("{role}: duplicate {kind} selection."));
        }
        for id in seen {
            let (name, modifier) = if kind == "tech" {
                let tech = techs.and_then(|t| t.get(id));
                (
                    tech.map(|t| t.name.as_str()),
                    tech.and_then(|t| t.combat_modifier.as_ref()),
                )
            } else {
                let item = patch.items.get(id);
                (
                    item.map(|i| i.name.as_str()),
                    item.and_then(|i| i.combat_modifier.as_ref()),
                )
            };
            let Some(modifier) = modifier else {
                reasons.push(format!(
                    "{role}: unmodeled {kind} {} ({id}).",
                    name.unwrap_or(id)
                ));
                continue;
            };
            resolved.hp_rate += modifier.hp_rate.unwrap_or(0.0);
            resolved.damage_rate += modifier.damage_rate.unwrap_or(0.0);
            resolved.armor_per_level += u64::from(modifier.armor_per_level.unwrap_or(0));
        }
    }
    resolved
}

pub fn breakpoint(
    patch: &PatchData,
    attacker: &CombatSelection,
    target: &CombatSelection,
) -> Breakpoint {
    let mut reasons = Vec::new();
    let offense = resolve(patch, attacker, "Attacker", &mut reasons);
    let defense = resolve(patch, target, "Target", &mut reasons);
    let combat = offense.unit.and_then(|u| u.combat.as_ref());
    let attack = combat.and_then(|c| c.attack.as_ref());
    let body = defense.unit.and_then(|u| u.combat.as_ref());
    let malformed = attack.is_some_and(|a| {
        a.ramp_multipliers.as_ref().is_some_and(Vec::is_empty)
            || a.burst.as_ref().is_some_and(|b| b.hits == 0)
    });
    if combat.is_some() && (attack.is_none() || malformed) {
        reasons.push("The main attack has no supported stationary model.".into());
    }
    if let (Some(a), Some(t)) = (offense.unit, defense.unit)
        && !(if t.is_air {
            a.can_target_air
        } else {
            a.can_target_ground
        })
    {
        reasons.push("The main attack cannot target this unit's domain.".into());
    }
    let (Some(attack), Some(body), true) = (attack, body, reasons.is_empty()) else {
        return Breakpoint::Unavailable { reasons };
    };
    let hp =
        (f64::from(body.hp) * f64::from(target.level) * (1.0 + defense.hp_rate)).floor() as u64;
    let reduction = defense.armor_per_level * u64::from(target.level);
    let base_damage = f64::from(attack.damage) * f64::from(attacker.level);
    let damage_at = |multiplier: f64| {
        let amount =
            ((base_damage * multiplier).floor() * (1.0 + offense.damage_rate)).floor() as u64;
        if amount > 0 {
            amount.saturating_sub(reduction).max(1)
        } else {
            0
        }
    };
    let ramp = attack.ramp_multipliers.clone().unwrap_or_else(|| vec![1.0]);
    let damage = damage_at(ramp[0]);
    let (mut remaining, mut hits) = (hp as i128, 0u64);
    for multiplier in &ramp[..ramp.len() - 1] {
        if remaining <= 0 {
            break;
        }
        remaining -= damage_at(*multiplier) as i128;
        hits += 1;
    }
    if remaining > 0 {
        let steady = damage_at(*ramp.last().unwrap_or(&1.0));
        if steady == 0 {
            return Breakpoint::Unavailable {
                reasons: vec!["The main attack deals no damage.".into()],
            };
        }
        hits += (remaining as u64).div_ceil(steady);
    }
    let burst_hits = attack.burst.as_ref().map_or(1, |b| u64::from(b.hits));
    let spacing = attack.burst.as_ref().map_or(0.0, |b| b.spacing_seconds);
    let ttk_seconds = ((hits - 1) / burst_hits) as f64 * attack.interval_seconds
        + ((hits - 1) % burst_hits) as f64 * spacing;
    Breakpoint::Available {
        hits,
        one_hit: hits == 1,
        ttk_seconds,
        hp,
        damage,
        interval_seconds: attack.interval_seconds,
    }
}
