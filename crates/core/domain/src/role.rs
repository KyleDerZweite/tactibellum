use serde::{Deserialize, Serialize};

/// Roles a board's value is split into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CompositionRole {
    Chaff,
    ChaffClear,
    SingleTarget,
    AntiAir,
    Air,
    Giant,
}

impl CompositionRole {
    pub const ALL: [Self; 6] = [
        Self::Chaff,
        Self::ChaffClear,
        Self::SingleTarget,
        Self::AntiAir,
        Self::Air,
        Self::Giant,
    ];

    /// The role name the catalog uses.
    pub fn key(self) -> &'static str {
        match self {
            Self::Chaff => "chaff",
            Self::ChaffClear => "chaff-clear",
            Self::SingleTarget => "single-target",
            Self::AntiAir => "anti-air",
            Self::Air => "air",
            Self::Giant => "giant",
        }
    }
}
