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
