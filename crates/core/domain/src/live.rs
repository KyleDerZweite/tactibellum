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
    #[serde(default)]
    pub battle_id: Option<String>,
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
    #[serde(default)]
    pub enemy_round_buys: BTreeMap<u32, Vec<LiveUnitSummary>>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LivePlayerInfo {
    pub id: String,
    pub name: String,
    /// Rating for this player's queue and match size.
    pub mmr: Option<i32>,
    pub fun_mmr: Option<i32>,
    pub is_ranked: bool,
    pub is_local: bool,
    pub reactor_hp: Option<u32>,
    pub specialist_id: Option<String>,
    pub equipped_techs: BTreeMap<u32, Vec<u32>>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveUnitSummary {
    pub unit_id: u32,
    pub level: u32,
    pub count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerRating {
    pub mmr: i32,
    #[serde(default)]
    pub is_ranked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmr_delta: Option<i32>,
}

pub type MatchRatings = BTreeMap<String, BTreeMap<String, PlayerRating>>;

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
        if let Some(rating) = players.get(&player.id) {
            player.mmr = Some(rating.mmr);
            if rating.mmr_delta.is_some() {
                player.mmr_delta = rating.mmr_delta;
            }
            if player.is_ranked.is_none() {
                player.is_ranked = Some(rating.is_ranked);
            }
        }
    }
}
