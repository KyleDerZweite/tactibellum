//! The analysis report contract.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tb_board::Rect;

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EconomyMetrics {
    pub army_value: f64,
    pub army_value_delta: Option<f64>,
    pub supply_spent: f64,
    pub supply_efficiency: Option<f64>,
    pub carryover_after_round: Option<f64>,
    pub deployments_used: u32,
    pub deployment_capacity: u32,
    /// Replays do not record slot capacity, so it is always the two-slot estimate.
    pub deployment_capacity_estimated: bool,
    pub deployment_utilization: f64,
    pub tech_value: f64,
    pub tech_share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompositionMetrics {
    pub shares: BTreeMap<CompositionRole, f64>,
    pub unknown_units: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TowerDefense {
    pub tower_id: String,
    pub friendly_value: f64,
    pub opposing_flank_value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpatialMetrics {
    pub left_army_value: f64,
    pub right_army_value: f64,
    pub flank_army_value: f64,
    pub chaff_depth: Option<f64>,
    pub tower_defense: Vec<TowerDefense>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerMetrics {
    pub economy: EconomyMetrics,
    pub composition: CompositionMetrics,
    pub spatial: Option<SpatialMetrics>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuleId {
    AntiAirGap,
    ChaffRatio,
    DeploymentWaste,
    TechOvercommit,
    FlankExposure,
    LaneImbalance,
}

impl RuleId {
    pub fn key(self) -> &'static str {
        match self {
            Self::AntiAirGap => "anti-air-gap",
            Self::ChaffRatio => "chaff-ratio",
            Self::DeploymentWaste => "deployment-waste",
            Self::TechOvercommit => "tech-overcommit",
            Self::FlankExposure => "flank-exposure",
            Self::LaneImbalance => "lane-imbalance",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitHighlight {
    pub player_id: String,
    pub instance_id: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Highlight {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<Rect>,
    pub units: Vec<UnitHighlight>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleFinding {
    /// Unique within a report.
    pub id: String,
    pub rule_id: RuleId,
    pub severity: Severity,
    pub round_number: u32,
    pub player_id: String,
    pub title: String,
    pub message: String,
    pub formula: String,
    pub evidence: BTreeMap<String, f64>,
    pub highlight: Highlight,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoundMetrics {
    pub round_number: u32,
    pub players: BTreeMap<String, PlayerMetrics>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisReport {
    pub schema_version: String,
    pub catalog_version: String,
    pub rounds: Vec<RoundMetrics>,
    pub findings: Vec<RuleFinding>,
    pub notes: Vec<String>,
}

/// How each metric is calculated, for display next to the value.
pub mod formulas {
    pub const ARMY_VALUE: &str = "Sum of catalog base purchase cost × (1 + 0.5 × (level − 1)) for units on the board. Unknown unit costs contribute zero.";
    pub const ARMY_VALUE_DELTA: &str =
        "Current estimated army value minus the previous adjacent round's value.";
    pub const SUPPLY_SPENT: &str = "Sum of recorded, priced actions after undo.";
    pub const SUPPLY_EFFICIENCY: &str = "Adjacent army value change divided by positive recorded supply spend, when action costs are available.";
    pub const CARRYOVER_AFTER_ROUND: &str =
        "Supply in the next adjacent ordinary checkpoint, which excludes new income.";
    pub const DEPLOYMENT_UTILIZATION: &str =
        "Deployments used divided by a two-slot capacity estimate.";
    pub const TECH_VALUE: &str = "Sum of known catalog tech costs, once per unit type and tech ID observed through this round.";
    pub const TECH_SHARE: &str =
        "Known tech value divided by estimated army value plus known tech value.";
    pub const COMPOSITION: &str = "Role value divided by known board value. Each unit contributes catalog cost × (1 + 0.5 × (level − 1)) to each effective role, including tech-added roles.";
    pub const SPATIAL: &str = "Known positioned board value by world half (x < 0 is left), with units in open flank zones counted separately.";
    pub const CHAFF_DEPTH: &str = "Largest chaff y minus smallest chaff y in replay metres. A single placed chaff unit has depth zero.";
    pub const TOWER_DEFENSE: &str = "Friendly positioned value within 100 m of each tower, and enemy flank value on that tower's world half.";
}
