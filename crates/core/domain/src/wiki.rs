//! Project-authored unit notes and links to the community wiki.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

static BUNDLED: &str = include_str!("../../../../data/wiki/units.json");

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
}
