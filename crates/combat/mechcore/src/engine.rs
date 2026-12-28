//! The only calls into `mechcore-engine`. Errors leave as the engine's own reason.

use std::sync::atomic::AtomicBool;

use mechcore_document::r#match::Turn;
use mechcore_document::{Fight, Layout};
use mechcore_engine::{Error, SimulationResult};

use crate::pack;

fn reason(error: Error) -> String {
    error.reason().to_string()
}

/// Tick-zero observation of a layout.
pub(crate) fn preview_layout(layout: Layout) -> Result<serde_json::Value, String> {
    pack::engine()
        .preview_layout(layout, &AtomicBool::new(false))
        .map_err(reason)
}

/// The board a turn's actions lead to.
pub(crate) fn project_match(turn: &Turn, map: i32, seed: i32) -> Result<Layout, String> {
    pack::engine()
        .project_match(&turn.state, &turn.actions, turn.round, map, seed)
        .map(|deployment| deployment.layout)
        .map_err(reason)
}

/// Simulates a layout until its fight is settled.
pub(crate) fn fight_outcome(layout: Layout, cancel: &AtomicBool) -> Result<Fight, String> {
    pack::engine().fight_outcome(layout, cancel).map_err(reason)
}

/// Simulates a layout with a recording and reads the expanded fight from it.
pub(crate) fn recorded_fight(layout: &Layout) -> Result<(SimulationResult, Fight), String> {
    let engine = pack::engine();
    let (result, recording) = engine
        .simulate_recording(layout, None, Default::default(), &AtomicBool::new(false))
        .map_err(reason)?;
    let fight = engine
        .read_outcome_expanded(&recording)
        .and_then(|reading| engine.scope(|| reading.fight_expanded()))
        .map_err(reason)?;
    Ok((result, fight))
}
