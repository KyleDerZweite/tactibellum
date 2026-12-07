//! Structured live match status and ratings shared across desktop IPC.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{MatchMode, MatchSnapshot};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LivePhase {
    #[default]
    Idle,
    Starting,
    Deploying,
    Fighting,
    Finished,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveSession {
    pub phase: LivePhase,
    pub round: Option<u32>,
    pub opponent: Option<String>,
    pub mode: Option<MatchMode>,
    #[serde(default)]
    pub players: Vec<LivePlayerInfo>,
    #[serde(default)]
    pub last_round_own_units: Vec<LiveUnitSummary>,
    #[serde(default)]
    pub last_round_enemy_units: Vec<LiveUnitSummary>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LivePlayerInfo {
    pub id: String,
    pub name: String,
    /// Rating for this player's queue and match size.
    pub mmr: Option<i32>,
    pub fun_mmr: Option<i32>,
    pub is_local: bool,
    pub reactor_hp: Option<u32>,
    pub equipped_techs: BTreeMap<u32, Vec<u32>>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveUnitSummary {
    pub unit_id: u32,
    pub level: u32,
    pub count: u32,
}

pub type MatchRatings = BTreeMap<String, BTreeMap<String, i32>>;

/// Fill ratings only for the same battle and player in a 1v1 replay.
pub fn apply_match_ratings(snapshot: &mut MatchSnapshot, ratings: &MatchRatings) {
    if snapshot.meta.mode != MatchMode::OneVsOne || snapshot.meta.players.len() != 2 {
        return;
    }
    let Some(players) = snapshot
        .meta
        .battle_id
        .as_ref()
        .and_then(|id| ratings.get(id))
    else {
        return;
    };
    for player in &mut snapshot.meta.players {
        if player.mmr.is_none() {
            player.mmr = players.get(&player.id).copied();
        }
    }
}
