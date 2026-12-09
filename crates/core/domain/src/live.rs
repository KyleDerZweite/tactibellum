//! Structured live match status and ratings shared across desktop IPC.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::catalog::StarterPack;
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
    /// Local squad snapshots from fight reports, keyed by the completed round.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub own_round_boards: BTreeMap<u32, Vec<LiveSquad>>,
    /// Observed opponent release commands. A later command can cancel a release.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub enemy_round_commander_skills: BTreeMap<u32, Vec<LiveCommanderSkill>>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starting_reactor_hp: Option<u32>,
    /// Reactor HP from a pre-selection stage snapshot minus observed fight damage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unadjusted_reactor_hp: Option<i64>,
    pub specialist_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starter_pack: Option<LiveStarterPack>,
    pub equipped_techs: BTreeMap<u32, Vec<u32>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub round_supply: BTreeMap<u32, LiveRoundSupply>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveStarterPack {
    pub id: u32,
    #[serde(flatten)]
    pub pack: StarterPack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveSquad {
    pub unit_id: u32,
    pub level: u32,
    /// In game board coordinates, when present in the report.
    pub position: Option<LivePosition>,
    pub buy_cost: u32,
    pub xp: u32,
    pub direction: u32,
    pub index: u32,
}

/// Coordinates as reported by the game log.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LivePosition {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveCommanderSkill {
    /// Slot in the player's commander skills.
    pub skill_index: u32,
    pub positions: Vec<LivePosition>,
    pub card_index: i32,
    pub construction_index: i32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveRoundSupply {
    pub opening: Option<i32>,
    pub remaining: Option<i32>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_sessions_deserialize_without_enrichment_fields() {
        let session: LiveSession = serde_json::from_str(
            r#"{"phase":"deploying","round":1,"players":[{"id":"local","is_local":true}]}"#,
        )
        .unwrap();
        assert!(session.own_round_boards.is_empty());
        assert!(session.enemy_round_commander_skills.is_empty());
        assert!(session.players[0].starter_pack.is_none());
        assert!(session.players[0].starting_reactor_hp.is_none());
        assert!(session.players[0].round_supply.is_empty());
    }
}
