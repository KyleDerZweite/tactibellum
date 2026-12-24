//! Detailed native combat. Each deployment starts from its recorded checkpoint.

use mechcore_document::{
    BattleSkillEntry, CompiledCatalog,
    r#match::{Action, Turn},
};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};
mod adapter;
pub mod planning;
pub mod shop;
mod standing;
pub use mechcore_document::game_build;

/// Provenance of offline reference fights.
pub const REVISION: &str = "6856f6bd98e4649cb3f8210d33de6f3c5a46e129";

/// Lossless deployment for recorded fights. Preserve archive v1 on the wire.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Deployment(mechcore_document::Layout);

impl Deployment {
    /// Tick-zero observation after the engine initializes modifiers and formations.
    pub fn preview(&self) -> Result<serde_json::Value, String> {
        mechcore_engine::preview_layout(self.0.clone(), &AtomicBool::new(false))
            .map_err(|e| e.reason().to_string())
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
    /// Restores retained standing battle-skill terrain from `source`.
    ///
    /// [`Self::snapshot`] returns only released spells, so a layout converted to
    /// a snapshot and back loses standing oil areas and shield airdrops. Keep
    /// releases from this deployment and replace its standing entries with
    /// those of `source`.
    pub fn inherit_standing_skills(&mut self, source: &Deployment) {
        for (target, source_side) in [
            (&mut self.0.blue, &source.0.blue),
            (&mut self.0.red, &source.0.red),
        ] {
            let mut merged: Vec<BattleSkillEntry> = source_side
                .battle_skills
                .iter()
                .filter(|entry| matches!(entry, BattleSkillEntry::Standing(_)))
                .cloned()
                .collect();
            merged.extend(
                target
                    .battle_skills
                    .iter()
                    .filter(|entry| matches!(entry, BattleSkillEntry::Release(_)))
                    .cloned(),
            );
            target.battle_skills = merged;
        }
    }
}

/// Native placement ID and optional occupied width and depth in metres.
pub fn placement_geometry(name: &str, construction: bool) -> Option<(i32, Option<(i64, i64)>)> {
    CompiledCatalog::with_current(|c| {
        if construction {
            c.constructions.get(name).map(|d| (d.id, d.footprint))
        } else {
            c.contraptions.get(name).map(|d| (d.id, d.footprint))
        }
    })
}

/// Resolves a document unit type name (for example `"fang"`) to its catalog ID.
pub fn unit_type_id(type_name: &str) -> Option<String> {
    mechcore_document::CompiledCatalog::with_current(|catalog| catalog.unit_id_from_type(type_name))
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

/// A missing deployment is a concession or a projection failure, never a draw.
pub type Deployments = BTreeMap<u32, Result<Deployment, String>>;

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
                .map(|deployment| Deployment(deployment.layout))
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
pub fn fight(layout: Deployment, cancel: &AtomicBool) -> Result<[i32; 2], String> {
    let fight =
        mechcore_engine::fight_outcome(layout.0, cancel).map_err(|e| e.reason().to_string())?;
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
    let (result, recording) = mechcore_engine::simulate_recording(
        &layout.0,
        None,
        Default::default(),
        &AtomicBool::new(false),
    )
    .map_err(|e| e.reason().to_string())?;
    let fight = mechcore_engine::outcome::read_expanded(&recording)
        .and_then(|reading| reading.fight_expanded())
        .map_err(|e| e.reason().to_string())?;
    Ok(serde_json::json!({
        "duration_ms":result.simulated_duration_milliseconds,
        "survivors":result.teams.iter().filter(|team|team.alive).collect::<Vec<_>>(),
        "outcome":fight.outcome,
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
