//! Tech guide: one report per unit that joins catalog facts, pick notes, counter rules and the
//! curated counter matrix.
//!
//! The report adds no advice of its own. A tech without a note or rule carries only its catalog
//! facts.

use std::collections::BTreeMap;

use tb_domain::catalog::{UnitReference, UnitReferenceData};
use tb_domain::wiki::WikiData;
use tb_domain::{PatchData, PatchTech, PatchUnit, TechNote, TechNotesData};

use crate::armory::{ArmoryUnit, id_order, roster};
use crate::counter_matrix::{AvoidEntry, CounterEntry, CounterMatrix};
use crate::tech_counters::{ModAnswerNote, mod_answer_notes};

/// The data sets a guide is joined from.
#[derive(Debug, Clone, Copy)]
pub struct GuideSources<'a> {
    pub patch: &'a PatchData,
    pub reference: &'a UnitReferenceData,
    pub wiki: &'a WikiData,
    pub notes: &'a TechNotesData,
    pub matrix: &'a CounterMatrix,
}

impl GuideSources<'static> {
    pub fn bundled() -> Self {
        Self {
            patch: PatchData::bundled(),
            reference: UnitReferenceData::bundled(),
            wiki: WikiData::bundled(),
            notes: TechNotesData::bundled(),
            matrix: CounterMatrix::bundled(),
        }
    }
}

/// Every unit of one catalog, sorted by name.
#[derive(Debug, Clone)]
pub struct GuideReport<'a> {
    pub catalog_build: &'a str,
    /// Build the counter matrix was curated against.
    pub matrix_build: &'a str,
    pub units: Vec<UnitGuideReport<'a>>,
}

/// A catalog unit and the slug that identifies it in links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideUnitRef<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub slug: String,
}

/// One curated matchup, seen from the unit that owns the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideMatchup<'a, T> {
    /// The other unit.
    pub unit: GuideUnitRef<'a>,
    pub entry: &'a T,
}

/// A tech with its catalog facts and the guidance that exists for it.
#[derive(Debug, Clone)]
pub struct TechGuide<'a> {
    pub id: &'a str,
    pub tech: &'a PatchTech,
    pub note: Option<&'a TechNote>,
    /// Counter rules that name this tech.
    pub rules: Vec<ModAnswerNote>,
    /// Air units the owner can only target with this tech.
    pub opens_targets: Vec<GuideUnitRef<'a>>,
}

impl TechGuide<'_> {
    /// Whether the project has a pick note or a counter rule for this tech.
    pub fn has_guidance(&self) -> bool {
        self.note.is_some() || !self.rules.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct UnitGuideReport<'a> {
    pub slug: String,
    pub unit: &'a PatchUnit,
    pub reference: Option<&'a UnitReference>,
    /// Project-authored placement advice.
    pub placement: Option<&'a str>,
    /// Community wiki article.
    pub article: Option<&'a str>,
    /// Techs with guidance first, then by name.
    pub techs: Vec<TechGuide<'a>>,
    /// Counter rules that apply to the unit without a specific tech.
    pub unit_rules: Vec<ModAnswerNote>,
    /// Units that answer this one, strongest first.
    pub countered_by: Vec<GuideMatchup<'a, CounterEntry>>,
    /// Units this one answers, strongest first.
    pub counters: Vec<GuideMatchup<'a, CounterEntry>>,
    /// Units that are a poor answer to this one.
    pub poor_answers: Vec<GuideMatchup<'a, AvoidEntry>>,
    /// Units this one is a poor answer to.
    pub poor_into: Vec<GuideMatchup<'a, AvoidEntry>>,
}

impl<'a> GuideReport<'a> {
    pub fn new(sources: GuideSources<'a>) -> Self {
        let roster = roster(sources.patch, sources.reference);
        let mut units: Vec<_> = roster
            .iter()
            .map(|unit| unit_report(unit, &roster, sources))
            .collect();
        units.sort_by(|a, b| a.unit.name.cmp(&b.unit.name));
        Self {
            catalog_build: &sources.patch.version,
            matrix_build: &sources.matrix.game_build,
            units,
        }
    }

    pub fn techs(&self) -> impl Iterator<Item = (&UnitGuideReport<'a>, &TechGuide<'a>)> + Clone {
        self.units
            .iter()
            .flat_map(|unit| unit.techs.iter().map(move |tech| (unit, tech)))
    }

    /// Techs that answer each threat according to the counter rules, keyed by threat label.
    pub fn techs_by_threat(
        &self,
    ) -> BTreeMap<&'static str, Vec<(&UnitGuideReport<'a>, &TechGuide<'a>, &'static str)>> {
        let mut threats = BTreeMap::<_, Vec<_>>::new();
        for (unit, tech) in self.techs() {
            for rule in &tech.rules {
                threats
                    .entry(rule.threat_label)
                    .or_default()
                    .push((unit, tech, rule.reason));
            }
        }
        threats
    }
}

impl GuideReport<'static> {
    pub fn bundled() -> Self {
        Self::new(GuideSources::bundled())
    }
}

fn unit_report<'a>(
    armory: &ArmoryUnit<'a>,
    roster: &[ArmoryUnit<'a>],
    sources: GuideSources<'a>,
) -> UnitGuideReport<'a> {
    let unit = armory.unit;
    let id = unit.id.as_str();
    let wiki = sources.wiki.unit(id);
    let (unit_rules, tech_rules): (Vec<_>, Vec<_>) = mod_answer_notes(id)
        .into_iter()
        .partition(|rule| rule.tech_id.is_none());

    let mut techs: Vec<_> = unit
        .techs
        .iter()
        .map(|(tech_id, tech)| {
            let active = [tech_id.clone()];
            TechGuide {
                id: tech_id,
                tech,
                note: sources.notes.note(id, tech_id),
                rules: tech_rules
                    .iter()
                    .filter(|rule| rule.tech_id.as_ref() == Some(tech_id))
                    .cloned()
                    .collect(),
                opens_targets: roster
                    .iter()
                    .filter(|other| {
                        !armory.reaches(other) && armory.reaches_with_techs(other, &active)
                    })
                    .map(|other| unit_ref(other.unit))
                    .collect(),
            }
        })
        .collect();
    techs.sort_by(|a, b| {
        b.has_guidance()
            .cmp(&a.has_guidance())
            .then_with(|| a.tech.name.cmp(&b.tech.name))
            .then_with(|| id_order(a.id).cmp(&id_order(b.id)))
    });

    let known = |unit_id: &str| sources.patch.unit(unit_id).map(unit_ref);
    let own_matrix = sources.matrix.units.get(id);
    let mut countered_by: Vec<_> = own_matrix
        .into_iter()
        .flat_map(|entry| &entry.countered_by)
        .filter_map(|entry| {
            Some(GuideMatchup {
                unit: known(&entry.unit)?,
                entry,
            })
        })
        .collect();
    let mut counters: Vec<_> = roster
        .iter()
        .filter_map(|enemy| {
            Some(GuideMatchup {
                unit: unit_ref(enemy.unit),
                entry: sources.matrix.counter(&enemy.unit.id, id)?,
            })
        })
        .collect();
    for matchups in [&mut countered_by, &mut counters] {
        matchups.sort_by(|a, b| {
            b.entry
                .score
                .cmp(&a.entry.score)
                .then_with(|| a.unit.name.cmp(b.unit.name))
        });
    }

    UnitGuideReport {
        slug: slug(&unit.name),
        unit,
        reference: armory.reference,
        placement: wiki.and_then(|wiki| wiki.placement.as_deref()),
        article: wiki.and_then(|wiki| wiki.article.as_deref()),
        techs,
        unit_rules,
        countered_by,
        counters,
        poor_answers: own_matrix
            .into_iter()
            .flat_map(|entry| &entry.avoid)
            .filter_map(|entry| {
                Some(GuideMatchup {
                    unit: known(&entry.unit)?,
                    entry,
                })
            })
            .collect(),
        poor_into: roster
            .iter()
            .filter_map(|enemy| {
                Some(GuideMatchup {
                    unit: unit_ref(enemy.unit),
                    entry: sources.matrix.avoid(&enemy.unit.id, id)?,
                })
            })
            .collect(),
    }
}

fn unit_ref(unit: &PatchUnit) -> GuideUnitRef<'_> {
    GuideUnitRef {
        id: &unit.id,
        name: &unit.name,
        slug: slug(&unit.name),
    }
}

/// Lowercase ASCII words joined by hyphens, e.g. `melting-point`.
fn slug(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}

/// The catalog's stat changes for one tech in plain text, e.g. `+40 m range`. Empty when the
/// catalog records none.
pub fn tech_effects(tech: &PatchTech) -> Vec<String> {
    let mut effects = Vec::new();
    if let Some(modifier) = &tech.combat_modifier {
        // Rates add to a base of 1, as in `combat::breakpoint`.
        for (rate, label) in [(modifier.hp_rate, "HP"), (modifier.damage_rate, "damage")] {
            if let Some(rate) = rate {
                effects.push(format!("{:+.0}% {label}", rate * 100.0));
            }
        }
        if let Some(armor) = modifier.armor_per_level {
            effects.push(format!("+{armor} armor per level"));
        }
    }
    for (stat, value) in &tech.stat_modifiers {
        effects.push(match stat.as_str() {
            "range" => format!("{value:+} m range"),
            "speed" => format!("{value:+} m/s speed"),
            _ => format!("{value:+} {stat}"),
        });
    }
    for role in &tech.added_roles {
        effects.push(format!("adds {role} role"));
    }
    effects
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use tb_domain::catalog::CombatModifier;

    fn unit<'r>(report: &'r GuideReport<'static>, slug: &str) -> &'r UnitGuideReport<'static> {
        report
            .units
            .iter()
            .find(|unit| unit.slug == slug)
            .unwrap_or_else(|| panic!("no unit {slug}"))
    }

    #[test]
    fn joins_every_catalog_unit_and_tech_with_unique_slugs() {
        let report = GuideReport::bundled();
        let patch = PatchData::bundled();
        assert_eq!(report.units.len(), patch.units.len());
        let slugs: BTreeSet<_> = report.units.iter().map(|unit| &unit.slug).collect();
        assert_eq!(slugs.len(), report.units.len());
        assert!(slugs.iter().all(|slug| !slug.is_empty()));

        let techs: usize = patch.units.values().map(|unit| unit.techs.len()).sum();
        assert_eq!(report.techs().count(), techs);
        // Nothing is dropped from the note, matrix and rule sources.
        let notes: usize = TechNotesData::bundled()
            .units
            .values()
            .map(BTreeMap::len)
            .sum();
        assert_eq!(
            report
                .techs()
                .filter(|(_, tech)| tech.note.is_some())
                .count(),
            notes
        );
        let matrix = CounterMatrix::bundled();
        let entries: usize = matrix.units.values().map(|u| u.countered_by.len()).sum();
        let avoids: usize = matrix.units.values().map(|u| u.avoid.len()).sum();
        let sum = |count: fn(&UnitGuideReport<'_>) -> usize| -> usize {
            report.units.iter().map(count).sum()
        };
        assert_eq!(sum(|unit| unit.countered_by.len()), entries);
        assert_eq!(sum(|unit| unit.counters.len()), entries);
        assert_eq!(sum(|unit| unit.poor_answers.len()), avoids);
        assert_eq!(sum(|unit| unit.poor_into.len()), avoids);
        let rules: usize = patch
            .units
            .keys()
            .map(|id| mod_answer_notes(id).len())
            .sum();
        let tech_rules: usize = report.techs().map(|(_, tech)| tech.rules.len()).sum();
        assert_eq!(sum(|unit| unit.unit_rules.len()) + tech_rules, rules);
    }

    #[test]
    fn arclight_joins_note_rule_and_matchups() {
        let report = GuideReport::bundled();
        let arclight = unit(&report, "arclight");
        let tech = |id: &str| arclight.techs.iter().find(|tech| tech.id == id).unwrap();
        let charged = tech("10915");
        assert!(charged.note.is_some());
        assert_eq!(charged.rules[0].threat_label, "Armor or regen");
        assert!(charged.opens_targets.is_empty());
        let opened: Vec<_> = tech("3115").opens_targets.iter().map(|u| u.name).collect();
        assert!(opened.contains(&"Wasp") && !opened.contains(&"Crawler"));

        let crawler = arclight.counters.iter().find(|m| m.unit.slug == "crawler");
        assert_eq!(
            crawler.map(|m| m.entry),
            CounterMatrix::bundled().counter("10", "15")
        );
        assert!(
            arclight
                .countered_by
                .is_sorted_by(|a, b| a.entry.score >= b.entry.score)
        );
    }

    #[test]
    fn techs_with_guidance_come_first() {
        let report = GuideReport::bundled();
        for unit in &report.units {
            assert!(
                unit.techs
                    .is_sorted_by(|a, b| a.has_guidance() >= b.has_guidance()),
                "{}",
                unit.slug
            );
        }
        assert!(report.techs().any(|(_, tech)| !tech.has_guidance()));
    }

    #[test]
    fn effects_describe_additive_rates_and_flat_changes() {
        let mut tech = PatchTech {
            name: "Test".to_owned(),
            cost: None,
            combat_modifier: None,
            stat_modifiers: BTreeMap::new(),
            added_roles: vec![],
        };
        assert!(tech_effects(&tech).is_empty());
        tech.combat_modifier = Some(CombatModifier {
            hp_rate: Some(0.349_999_999_86),
            armor_per_level: Some(60),
            damage_rate: Some(3.0),
        });
        tech.stat_modifiers = [("range".to_owned(), -20.0), ("speed".to_owned(), 5.0)].into();
        tech.added_roles = vec!["anti-air".to_owned()];
        assert_eq!(
            tech_effects(&tech),
            [
                "+35% HP",
                "+300% damage",
                "+60 armor per level",
                "-20 m range",
                "+5 m/s speed",
                "adds anti-air role",
            ]
        );
    }
}
