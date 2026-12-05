//! Project-authored unit notes and links to the community wiki.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

static BUNDLED: &str = include_str!("../../../../data/wiki/units.json");
static BUNDLED_TECH_NOTES: &str = include_str!("../../../../data/wiki/tech-notes.json");

/// Wiki data for one unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiUnit {
    /// Two-letter mark shown on the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Absolute URL of the unit's wiki article.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub article: Option<String>,
    /// Placement advice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiData {
    /// Keyed by replay unit ID.
    pub units: BTreeMap<String, WikiUnit>,
}

impl WikiData {
    pub fn bundled() -> &'static WikiData {
        static CELL: OnceLock<WikiData> = OnceLock::new();
        CELL.get_or_init(|| serde_json::from_str(BUNDLED).expect("bundled wiki data is valid"))
    }

    pub fn unit(&self, unit_id: &str) -> Option<&WikiUnit> {
        self.units.get(unit_id)
    }
}

/// Project-authored guidance for one unit tech.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TechNote {
    /// Situation where the tech pays off.
    pub best_when: String,
    /// Main downside or risk of taking it.
    pub tradeoff: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TechNotesData {
    /// Keyed by replay unit ID, then tech ID.
    pub units: BTreeMap<String, BTreeMap<String, TechNote>>,
}

impl TechNotesData {
    pub fn bundled() -> &'static TechNotesData {
        static CELL: OnceLock<TechNotesData> = OnceLock::new();
        CELL.get_or_init(|| {
            serde_json::from_str(BUNDLED_TECH_NOTES).expect("bundled tech notes are valid")
        })
    }

    pub fn note(&self, unit_id: &str, tech_id: &str) -> Option<&TechNote> {
        self.units.get(unit_id)?.get(tech_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::PatchData;

    #[test]
    fn every_catalog_unit_has_a_mark_article_and_note() {
        let wiki = WikiData::bundled();
        for id in PatchData::bundled().units.keys() {
            let unit = wiki
                .unit(id)
                .unwrap_or_else(|| panic!("unit {id} has no wiki entry"));
            assert!(
                unit.code.as_deref().is_some_and(|c| c.len() == 2),
                "unit {id}"
            );
            assert!(
                unit.article
                    .as_deref()
                    .is_some_and(|a| a.starts_with("https://")),
                "unit {id}"
            );
            assert!(unit.placement.is_some(), "unit {id}");
        }
    }

    #[test]
    fn every_tech_note_targets_a_catalog_tech() {
        let notes = TechNotesData::bundled();
        let patch = PatchData::bundled();
        let mut count = 0;
        for (unit_id, techs) in &notes.units {
            for (tech_id, note) in techs {
                assert!(
                    patch.tech(unit_id, tech_id).is_some(),
                    "tech note {unit_id}/{tech_id} is not in the catalog"
                );
                assert!(!note.best_when.is_empty() && !note.tradeoff.is_empty());
                count += 1;
            }
        }
        assert!(count >= 25, "only {count} tech notes");
    }
}
