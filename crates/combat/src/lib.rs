//! Detailed native combat. Each deployment starts from its recorded checkpoint.

use mechcore_document::{
    CompiledCatalog,
    r#match::{Action, Turn},
};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};
pub mod adapter;
pub mod search;
pub mod shop;
pub use mechcore_document::{Layout, game_build};

/// A missing deployment is a concession or a projection failure, never a draw.
pub type Deployments = BTreeMap<u32, Result<Layout, String>>;

fn project(turns: &[Turn], map: i32, seed: i32) -> Result<Deployments, String> {
    let rules = &CompiledCatalog::embedded()?.economy;
    let mut layouts = BTreeMap::new();
    for turn in turns {
        let n = u32::try_from(turn.round).map_err(|_| "negative round")?;
        let conceded = turn
            .actions
            .blue
            .iter()
            .chain(&turn.actions.red)
            .any(|a| matches!(a, Action::Concede));
        let layout = if conceded {
            Err("concession".into())
        } else {
            mechcore_engine::project_match(rules, &turn.state, &turn.actions, turn.round, map, seed)
                .map(|deployment| deployment.layout)
                .map_err(|e| e.reason().to_string())
        };
        layouts.insert(n, layout);
    }
    Ok(layouts)
}

/// Upgrading a historical deployment can adjust costs and supply. Preserve the
/// original observation separately and report cross-build results separately.
pub fn tournament(bytes: &[u8]) -> Result<Deployments, String> {
    let game = mechcore_document::upgrade::upgrade_match_stated_all_rounds(bytes)?;
    project(&game.turns, game.map_id, game.seed)
}

/// Some nonstandard games expose a seed even when projection rejects the rules.
pub fn recorded_seed(bytes: &[u8]) -> Option<i32> {
    mechcore_document::record::read(bytes)
        .ok()
        .map(|record| record.info.system_seed)
        .filter(|seed| *seed > 0)
}

pub const INCOMPLETE: &str = "incomplete deployment";

pub fn replay(bytes: &[u8]) -> Result<Deployments, String> {
    let convert = mechcore_document::convert::match_from_grbr;
    match convert(bytes) {
        Ok(game) => project(&game.turns, game.map_id, game.seed),
        Err(error) => {
            let Some((prefix, round)) = tb_grbr::envelope::before_incomplete_turn(bytes) else {
                return Err(error);
            };
            let game = convert(prefix.as_bytes()).map_err(|_| error)?;
            let mut turns = project(&game.turns, game.map_id, game.seed)?;
            turns.insert(round, Err(INCOMPLETE.into()));
            Ok(turns)
        }
    }
}

/// Reactor damage taken in blue, red order. Only settled fights produce scores.
pub fn fight(layout: Layout, cancel: &AtomicBool) -> Result<[i32; 2], String> {
    let fight =
        mechcore_engine::fight_outcome(layout, cancel).map_err(|e| e.reason().to_string())?;
    Ok([
        fight.outcome.blue.core_damage,
        fight.outcome.red.core_damage,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replayed_current_build_opening_matches_recorded_reactor_damage() {
        let layout: Layout =
            serde_json::from_str(include_str!("../../../fixtures/fight-2386.json")).unwrap();
        assert_eq!(layout.game_build, game_build());
        let cancel = AtomicBool::new(false);
        // Observed in the original game. Red won and blue lost 300 HP.
        assert_eq!(fight(layout.clone(), &cancel).unwrap(), [300, 0]);
        assert_eq!(fight(layout, &cancel).unwrap(), [300, 0]);
    }
}
