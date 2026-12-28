//! Detailed native combat. Each deployment starts from its recorded checkpoint.

use mechcore_document::r#match::{Action, Turn};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};
mod adapter;
mod board_replay;
mod catalog;
mod engine;
mod pack;
pub mod planning;
pub mod shop;
mod standing;
pub use board_replay::{BoardReplayError, board_replay, read_board_replay};

/// Provenance of offline reference fights.
pub const REVISION: &str = "30eaeb0b3092767bd58626e00ab7d4fa079ef0de";

/// Full version string of the game build whose rules the simulator applies.
pub fn game_build() -> &'static str {
    catalog::game_build()
}

/// Runs `f` with the rule catalog active on the current thread.
///
/// Functions of this crate and [`Deployment`]'s serialization do this themselves. Callers need
/// it to serialize, parse or query the engine types that [`planning`] re-exports. Without it
/// their serialization fails and lookups such as `StateUnit::movable` panic. A new thread
/// starts without a scope.
pub fn scope<R>(f: impl FnOnce() -> R) -> R {
    catalog::scope(f)
}

/// Lossless deployment for recorded fights. Preserve archive v1 on the wire.
#[derive(Debug, Clone)]
pub struct Deployment(mechcore_document::Layout);

impl serde::Serialize for Deployment {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        scope(|| self.0.serialize(serializer))
    }
}

impl<'de> serde::Deserialize<'de> for Deployment {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        scope(|| mechcore_document::Layout::deserialize(deserializer)).map(Self)
    }
}

impl Deployment {
    /// Tick-zero observation after the engine initializes modifiers and formations.
    pub fn preview(&self) -> Result<serde_json::Value, String> {
        engine::preview_layout(self.0.clone())
    }

    pub fn round(&self) -> i32 {
        self.0.round
    }
    pub fn build(&self) -> &str {
        &self.0.game_build
    }
    pub fn apply_recorded_seed(&mut self, seed: Option<i32>) {
        self.0.seed = seed.or(self.0.seed);
    }
    pub fn snapshot(&self) -> Result<RoundSnapshot, String> {
        adapter::to_snapshot(&self.0)
    }
}

/// Native placement ID and optional occupied width and depth in metres.
pub fn placement_geometry(name: &str, construction: bool) -> Option<(i32, Option<(i64, i64)>)> {
    let catalog = catalog::current_catalog();
    if construction {
        catalog.constructions.get(name).map(|d| (d.id, d.footprint))
    } else {
        catalog.contraptions.get(name).map(|d| (d.id, d.footprint))
    }
}

/// Resolves a document unit type name (for example `"fang"`) to its catalog ID.
pub fn unit_type_id(type_name: &str) -> Option<String> {
    catalog::current_catalog()
        .unit_id_from_type(type_name)
        .map(|id| id.to_string())
}

pub fn from_snapshot(
    round: &RoundSnapshot,
    blue: &str,
    red: &str,
    map_id: Option<i32>,
) -> Result<Deployment, String> {
    adapter::from_snapshot(round, blue, red, map_id).map(Deployment)
}

/// Projects a recorded round of any build under the simulator's rules. The error names why the
/// round has no fight to simulate.
pub fn recorded_round(
    round: &RoundSnapshot,
    blue: &str,
    red: &str,
    map_id: Option<i32>,
    seed: Option<i32>,
) -> Result<Deployment, &'static str> {
    let players = [blue, red].map(|id| round.players.get(id));
    if players
        .iter()
        .flatten()
        .flat_map(|player| &player.actions)
        .any(|action| action.kind == tb_domain::ActionKind::Concede)
    {
        return Err("concession");
    }
    if players
        .iter()
        .any(|player| player.is_none_or(|player| player.units.is_empty()))
    {
        return Err("missing_army");
    }
    let mut layout = from_snapshot(round, blue, red, map_id).map_err(|_| "unavailable")?;
    layout.apply_recorded_seed(seed);
    Ok(layout)
}

/// A missing deployment is a concession or a projection failure, never a draw.
pub type Deployments = BTreeMap<u32, Result<Deployment, String>>;

fn project(turns: &[Turn], map: i32, seed: i32) -> Result<Deployments, String> {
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
            engine::project_match(turn, map, seed).map(Deployment)
        };
        layouts.insert(n, layout);
    }
    Ok(layouts)
}

/// Upgrading a historical deployment can adjust costs and supply. Preserve the
/// original observation separately and report cross-build results separately.
pub fn tournament(bytes: &[u8]) -> Result<Deployments, String> {
    let game = scope(|| mechcore_document::migrate::adapt_match_all_rounds(bytes))?;
    project(&game.turns, game.map_id, game.seed)
}

/// Some nonstandard games expose a seed even when projection rejects the rules.
pub fn recorded_seed(bytes: &[u8]) -> Option<i32> {
    mechcore_document::record::read(bytes)
        .ok()
        .map(|record| record.info.system_seed)
        .filter(|seed| *seed > 0)
}

/// Numeric game build whose rules the simulator applies. [`replay`] reads only recordings
/// of this build, because the engine derives walls and card offers from the match seed and
/// those pools change between builds. Older recordings go through [`from_snapshot`].
pub fn simulator_build() -> u64 {
    game_build()
        .rsplit('.')
        .next()
        .and_then(|build| build.parse().ok())
        .expect("engine states a numeric game build")
}

pub const INCOMPLETE: &str = "incomplete deployment";

pub fn replay(bytes: &[u8]) -> Result<Deployments, String> {
    let convert = |bytes: &[u8]| scope(|| mechcore_document::convert::match_from_grbr(bytes));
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
pub fn fight(layout: Deployment, cancel: &AtomicBool) -> Result<[i32; 2], String> {
    let fight = engine::fight_outcome(layout.0, cancel)?;
    Ok([
        fight.outcome.blue.core_damage,
        fight.outcome.red.core_damage,
    ])
}

use tb_combat_api::Evaluator;
use tb_domain::RoundSnapshot;
/// Default native evaluator backed by [`crate::from_snapshot`] and [`crate::fight`].
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeEvaluator;

impl tb_actions::Shop for NativeEvaluator {
    fn price(
        &self,
        d: &mut tb_actions::Decision,
        patch: &tb_domain::PatchData,
    ) -> Result<(), String> {
        shop::resolve(d, patch)
    }
}

impl Evaluator for NativeEvaluator {
    fn evaluate(
        &self,
        round: &RoundSnapshot,
        blue: &str,
        red: &str,
        map_id: Option<i32>,
        cancel: &AtomicBool,
    ) -> Result<[i32; 2], String> {
        let layout = crate::from_snapshot(round, blue, red, map_id)?;
        crate::fight(layout, cancel)
    }
}

/// Replay one archived deployment with the more expensive expanded recording.
pub fn research_labels(layout: &Deployment) -> Result<serde_json::Value, String> {
    let (result, fight) = engine::recorded_fight(&layout.0)?;
    let outcome = scope(|| serde_json::to_value(&fight.outcome)).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "duration_ms":result.simulated_duration_milliseconds,
        "survivors":result.teams.iter().filter(|team|team.alive).collect::<Vec<_>>(),
        "outcome":outcome,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_revision_matches_both_pins() {
        let manifest = include_str!("../Cargo.toml");
        assert_eq!(manifest.matches(REVISION).count(), 2);
    }

    #[test]
    fn deployments_serialize_on_a_thread_without_a_scope() {
        let text = include_str!("../../../../fixtures/fight-2409.json");
        std::thread::spawn(move || {
            let layout: Deployment = serde_json::from_str(text).unwrap();
            let written = serde_json::to_string(&layout).unwrap();
            let read: Deployment = serde_json::from_str(&written).unwrap();
            assert_eq!(read.0, layout.0);
            assert!(read.preview().is_ok());
        })
        .join()
        .unwrap();
    }

    #[test]
    fn replayed_current_build_opening_matches_recorded_reactor_damage() {
        let layout: Deployment =
            serde_json::from_str(include_str!("../../../../fixtures/fight-2409.json")).unwrap();
        assert_eq!(layout.build(), game_build());
        let cancel = AtomicBool::new(false);
        // Round 1 of match-clean-2409. Red won and blue lost 338 HP in the original game.
        assert_eq!(fight(layout.clone(), &cancel).unwrap(), [338, 0]);
        assert_eq!(fight(layout, &cancel).unwrap(), [338, 0]);
    }
}
