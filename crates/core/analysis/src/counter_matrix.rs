//! Curated counter matrix: project-authored matchups for the current game build.
//!
//! The data lives in `data/counters/matrix.json` and is embedded at compile time, so it
//! works offline and on `wasm32-unknown-unknown`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

static BUNDLED: &str = include_str!("../../../../data/counters/matrix.json");

/// Strongest curated counter score.
pub const MAX_SCORE: u8 = 5;

/// Where a counter belongs in the formation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Placement {
    Frontline,
    Midline,
    Backline,
    Flank,
}

impl Placement {
    pub fn label(self) -> &'static str {
        match self {
            Self::Frontline => "Frontline",
            Self::Midline => "Midline",
            Self::Backline => "Backline",
            Self::Flank => "Flank",
        }
    }
}

/// When a counter pays off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Timing {
    EarlySnowball,
    Mid,
    Late,
}

impl Timing {
    pub fn label(self) -> &'static str {
        match self {
            Self::EarlySnowball => "Early snowball",
            Self::Mid => "Mid game",
            Self::Late => "Late game",
        }
    }
}

/// A unit that answers the keyed enemy unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CounterEntry {
    /// Catalog unit ID of the counter.
    pub unit: String,
    /// 1 (situational) to 5 (hard counter).
    pub score: u8,
    pub reason: String,
    pub placement: Placement,
    pub timing: Timing,
}

/// A unit that should not be built into the keyed enemy unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AvoidEntry {
    pub unit: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatrixUnit {
    /// Catalog name, for readers of the JSON file.
    pub name: String,
    pub countered_by: Vec<CounterEntry>,
    pub avoid: Vec<AvoidEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CounterMatrix {
    /// Data format version.
    pub version: u32,
    pub game_build: String,
    /// Bundled patch catalog the matrix was curated against (builds that share the
    /// catalog format are read with it; see the architecture doc).
    #[serde(default)]
    pub catalog_version: String,
    /// Keyed by the enemy's catalog unit ID.
    pub units: BTreeMap<String, MatrixUnit>,
}

impl CounterMatrix {
    pub fn bundled() -> &'static CounterMatrix {
        static CELL: OnceLock<CounterMatrix> = OnceLock::new();
        CELL.get_or_init(|| serde_json::from_str(BUNDLED).expect("bundled counter matrix is valid"))
    }

    pub fn covers(&self, enemy_id: &str) -> bool {
        self.units.contains_key(enemy_id)
    }

    /// How `candidate_id` answers `enemy_id`, when the matrix lists it.
    pub fn counter(&self, enemy_id: &str, candidate_id: &str) -> Option<&CounterEntry> {
        self.units
            .get(enemy_id)?
            .countered_by
            .iter()
            .find(|entry| entry.unit == candidate_id)
    }

    /// Why `candidate_id` should not be built into `enemy_id`, when the matrix says so.
    pub fn avoid(&self, enemy_id: &str, candidate_id: &str) -> Option<&AvoidEntry> {
        self.units
            .get(enemy_id)?
            .avoid
            .iter()
            .find(|entry| entry.unit == candidate_id)
    }
}
