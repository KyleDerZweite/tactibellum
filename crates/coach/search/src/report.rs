//! Trial counts describe scenarios, not calibrated odds.
use serde::{Deserialize, Serialize};
use tb_domain::{RoundSnapshot, Text};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub rows: Vec<Recommendation>,
    pub elapsed_ms: u64,
    pub evaluated: u32,
    pub refused: u32,
    pub refusal: Option<String>,
    pub cache_hits: u32,
    pub timed_out: bool,
    pub inferred: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recommendation {
    pub label: Text,
    /// The play that keeps all supply.
    pub is_save: bool,
    pub cost: u32,
    /// Enemy reactor damage minus own reactor damage.
    pub mean_margin: f64,
    /// Paired against saving on exactly the same completed scenarios.
    pub gain_vs_save: f64,
    pub worst_gain_vs_save: i64,
    pub matchup: Option<Text>,
    pub worst_margin: i32,
    pub wins: u32,
    pub trials: u32,
    pub downside: Text,
    /// The board after this play, against the opponent as it stands.
    pub board: RoundSnapshot,
}
