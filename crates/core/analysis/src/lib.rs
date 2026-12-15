//! Analysis of reconstructed matches and analysis boards.
//!
//! - [`analyze_match`]: per-round economy, composition and spatial metrics plus rule findings.
//! - [`counter_matrix`]: curated, build-versioned counters, placements and units to avoid.
//! - [`counters`]: rank responses to an enemy army from the curated matrix and base stats.
//! - [`tech_counters`]: tag an opponent's tech threats and rank tech-aware answers.
//! - [`combat`]: stationary damage breakpoints.
//! - [`scenario`]: analysis boards, arrival estimates and share links.
//! - [`sim`]: deterministic 2D fight simulation.

pub mod armory;
pub mod coach;
pub mod combat;
pub mod counter_matrix;
pub mod counters;
pub mod decision;
pub mod live_calc;
pub mod metrics;
pub mod report;
pub mod rounds;
pub mod rules;
pub mod scenario;
pub mod sim;
pub mod surrogate;
pub mod tech_counters;
pub mod testing_grounds;

use std::collections::BTreeMap;

use tb_board::{board_side, has_standard_board};
use tb_domain::{MatchSnapshot, PatchData};

pub use report::*;
pub use sim::{
    Battle, SimConfig, SimOutcome, SimSquad, simulate_experimental_round, simulate_round,
};
pub use surrogate::{
    BenchmarkRow, Gbdt, Mlp, RoundFeatures, RoundPrediction, SurrogateCheckpoint, SurrogateEval,
    SurrogateModel, benchmark_models,
};
pub use tech_counters::{
    CounterAction, CounterRecommendation, ModAnswerNote, TechCounterReport, TechThreatTag,
    analyze_matchup_tech, analyze_opponent_tech, analyze_round_tech_counters, mod_answer_notes,
};
pub use testing_grounds::{
    PlacementKind, Scenario, ScenarioEdit, ScenarioEvaluation, ScenarioResult, apply_edits,
    counter_scenarios, evaluate_scenarios, placement_slot, placement_sweep,
};

pub const REPORT_SCHEMA_VERSION: &str = "1.0.0";

const NOTES: [&str; 5] = [
    "Deployment capacity is a two-slot estimate. Replays do not record officer, card or temporary slot effects.",
    "Tech value counts observed research with known prices. Missing prices understate tech investment.",
    "Composition uses known unit value. A unit can count toward several roles, and unknown tech can leave roles incomplete. An empty known board has zero shares.",
    "Spatial values exclude unknown costs and unavailable or out-of-bounds coordinates. Spatial metrics require a standard 1v1 map and, for a nonempty board, at least one positioned friendly unit.",
    "Tower defense is unavailable if the opposing state is missing or all its units lack usable positions. Chaff depth is unavailable without positioned chaff. Partial positions can understate spatial values.",
];

/// Metrics for every deployment round and every rule finding, sorted by round and ID.
pub fn analyze_match(snapshot: &MatchSnapshot, patch: &PatchData) -> AnalysisReport {
    let standard = has_standard_board(snapshot);
    let rounds = rounds::player_rounds(snapshot, patch);
    let mut metrics: BTreeMap<u32, BTreeMap<String, PlayerMetrics>> =
        rounds::analysis_rounds(snapshot)
            .iter()
            .map(|r| (r.round_number, BTreeMap::new()))
            .collect();
    for round in &rounds {
        let side = snapshot
            .meta
            .players
            .iter()
            .any(|p| p.id == round.player_id)
            .then(|| board_side(snapshot, round.player_id));
        let spatial = side.filter(|_| standard).and_then(|side| {
            metrics::spatial(round.state, round.opponent, side, round.round_number, patch)
        });
        metrics.entry(round.round_number).or_default().insert(
            round.player_id.to_owned(),
            PlayerMetrics {
                economy: round.economy.clone(),
                composition: round.composition.metrics.clone(),
                spatial,
            },
        );
    }

    let mut notes: Vec<String> = NOTES.iter().map(|n| (*n).to_owned()).collect();
    if !rounds::supports_rules(snapshot) {
        notes.push(rounds::RULE_SUPPORT_NOTE.to_owned());
    } else if !standard {
        notes.push("Spatial metrics and findings are unavailable for this map.".to_owned());
    }
    let mut findings: Vec<RuleFinding> = rules::RULES
        .iter()
        .flat_map(|rule| rule(snapshot, patch, &rounds))
        .collect();
    findings.sort_by(|a, b| {
        a.round_number
            .cmp(&b.round_number)
            .then_with(|| a.id.cmp(&b.id))
    });

    AnalysisReport {
        schema_version: REPORT_SCHEMA_VERSION.to_owned(),
        catalog_version: patch.version.clone(),
        rounds: metrics
            .into_iter()
            .map(|(round_number, players)| RoundMetrics {
                round_number,
                players,
            })
            .collect(),
        findings,
        notes,
    }
}
