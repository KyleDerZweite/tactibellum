//! Stat changes of a tech in plain text.

use tb_domain::catalog::UnitReference;
use tb_domain::{PatchTech, Text, msg, text};

/// Stats of [`UnitReference::tech_effects`] in display order. Rates add to a base of 1 and are
/// shown in percent.
const EFFECT_STATS: [(&str, f64, &str); 9] = [
    ("hpRate", 100.0, msg!("{}% HP")),
    ("damageRate", 100.0, msg!("{}% damage")),
    ("intervalRate", 100.0, msg!("{}% attack interval")),
    ("intervalSeconds", 1.0, msg!("{} s attack interval")),
    ("projectiles", 1.0, msg!("{} projectiles")),
    ("range", 1.0, msg!("{} m range")),
    ("splashRadius", 1.0, msg!("{} m splash radius")),
    ("speed", 1.0, msg!("{} m/s speed")),
    ("armor", 1.0, msg!("{} armor")),
];

/// The stat changes of one tech in plain text, e.g. `+40 m range`. Empty when the game data
/// holds no number for it.
pub fn tech_effects(
    reference: Option<&UnitReference>,
    tech_id: &str,
    tech: &PatchTech,
) -> Vec<Text> {
    let stats = reference.and_then(|reference| reference.tech_effects.get(tech_id));
    let change = |value: f64| (value * 100.0).round() / 100.0;
    EFFECT_STATS
        .iter()
        .filter_map(|&(stat, scale, template)| {
            let ranks = stats?.get(stat)?;
            let first = change(ranks.first()? * scale);
            let effect = Text::new(template, vec![format!("{first:+}").into()]);
            Some(match ranks.len() {
                1 => effect,
                _ => text!("{} per rank", effect),
            })
        })
        .chain(tech.added_roles.iter().map(|role| match role.as_str() {
            "anti-air" => text!("adds anti-air role"),
            "missile-interception" => text!("adds missile-interception role"),
            "siege" => text!("adds siege role"),
            _ => text!("adds {} role", role),
        }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use tb_domain::catalog::UnitReferenceData;

    #[test]
    fn effects_cover_every_recorded_stat() {
        let labels = EFFECT_STATS.map(|(stat, ..)| stat);
        for unit in UnitReferenceData::bundled().units.values() {
            for (tech_id, stats) in &unit.tech_effects {
                for (stat, ranks) in stats {
                    assert!(labels.contains(&stat.as_str()), "{tech_id} {stat}");
                    // The text shows only the first rank, so later ranks must be multiples.
                    for (rank, value) in ranks.iter().enumerate() {
                        let linear = ranks[0] * (rank + 1) as f64;
                        assert!((value - linear).abs() < 1e-6, "{tech_id} {stat}");
                    }
                }
            }
        }
    }

    #[test]
    fn effects_describe_rates_ranks_and_flat_changes() {
        let mut reference = UnitReferenceData::bundled().units["1"].clone();
        let stat = |name: &str, ranks: &[f64]| (name.to_owned(), ranks.to_vec());
        reference.tech_effects = [(
            "7".to_owned(),
            [
                stat("hpRate", &[0.35]),
                stat("damageRate", &[3.0]),
                stat("intervalSeconds", &[-0.3]),
                stat("armor", &[60.0, 120.0]),
                stat("range", &[-20.0]),
            ]
            .into(),
        )]
        .into();
        let tech = PatchTech {
            name: "Test".to_owned(),
            cost: None,
            combat_modifier: None,
            stat_modifiers: BTreeMap::new(),
            added_roles: vec!["anti-air".to_owned()],
        };
        let effects = |tech_id: &str| -> Vec<String> {
            tech_effects(Some(&reference), tech_id, &tech)
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(
            effects("7"),
            [
                "+35% HP",
                "+300% damage",
                "-0.3 s attack interval",
                "-20 m range",
                "+60 armor per rank",
                "adds anti-air role",
            ]
        );
        assert_eq!(effects("8"), ["adds anti-air role"]);
    }
}
