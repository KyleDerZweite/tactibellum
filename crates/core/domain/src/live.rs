//! Structured live match status and ratings shared across desktop IPC.

use std::collections::{BTreeMap, BTreeSet};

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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_spectating: bool,
    #[serde(default)]
    pub players: Vec<LivePlayerInfo>,
    #[serde(default)]
    pub last_round_own_units: Vec<LiveUnitSummary>,
    /// Local squad snapshots from fight reports, keyed by the completed round.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub own_round_boards: BTreeMap<u32, Vec<LiveSquad>>,
    /// Opponent board rebuilt from their deployment operations.
    #[serde(default, skip_serializing_if = "LiveBoard::is_empty")]
    pub enemy_board: LiveBoard,
    /// Local board rebuilt from sent deployment operations. Fight reports stay authoritative
    /// for squads; this adds purchased techs and other match purchases.
    #[serde(default, skip_serializing_if = "LiveBoard::is_empty")]
    pub own_board: LiveBoard,
    /// Center AI board in 4-player FFA when evidenced by non-player operations.
    #[serde(default, skip_serializing_if = "LiveBoard::is_empty")]
    pub center_board: LiveBoard,
    /// The player's own hangar. Survives the end of a match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hangar: Option<LiveHangar>,
}

/// Tech selection of the logged-in player, as the game reports it at login and as they change it.
/// Only the first tech page is covered.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveHangar {
    /// Equipped tech IDs by unit ID. Includes units the catalog does not know.
    pub equipped: BTreeMap<u32, Vec<u32>>,
    pub unlocked: BTreeSet<u32>,
}

/// Squads every starter pack places before round 1.
pub const STARTER_SQUADS: u32 = 5;

/// One player's board, rebuilt from `playerOps`. RollBack undoes the latest change.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveBoard {
    /// Squads in card index order. Starter squads take the first [`STARTER_SQUADS`] indices.
    pub squads: Vec<LiveBoardSquad>,
    /// Unit techs bought this match, by unit ID, in purchase order.
    pub bought_techs: BTreeMap<u32, Vec<u32>>,
    /// Units unlocked this match, in order.
    pub unlocked_units: Vec<u32>,
    /// Picked reinforcement cards. Unit drops also appear as squads.
    pub reinforcements: Vec<LiveRoundPick>,
    pub equipment: Vec<LiveEquipment>,
    /// Released devices such as shields, sentry missiles and interceptors.
    pub contraptions: Vec<LiveContraption>,
    /// Commander skill releases by round.
    pub commander_skills: BTreeMap<u32, Vec<LiveCommanderSkill>>,
    /// Activated build (tower) skills.
    pub build_skills: Vec<LiveRoundPick>,
    pub research: Vec<LiveRoundPick>,
    /// Enhanced towers by tower index.
    pub tower_upgrades: Vec<LiveRoundPick>,
}

impl LiveBoard {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Squads on the board whose unit is known, with the card index as their stable identity.
    /// Sold squads are left out.
    pub fn known_squads(&self) -> impl Iterator<Item = (&LiveBoardSquad, u32)> {
        self.squads
            .iter()
            .filter(|squad| !squad.sold)
            .filter_map(|squad| Some((squad, squad.unit_id?)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveSquadSource {
    Starter,
    Bought,
    Reinforcement,
    /// Joined without a logged operation, for example an officer's extra unit.
    Extra,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveBoardSquad {
    pub card_index: u32,
    /// Unknown for starter squads until the starter pack is confirmed.
    pub unit_id: Option<u32>,
    pub level: u32,
    /// Last logged position. Starter squads have none until moved.
    pub position: Option<LivePosition>,
    pub direction: u32,
    pub source: LiveSquadSource,
    /// Round the squad joined the board. Starter squads use round 1.
    pub round: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub equipment: Vec<u32>,
    /// Sold with Field Recovery. The squad keeps its card index so later indices stay aligned.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sold: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveRoundPick {
    pub round: u32,
    pub id: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveEquipment {
    pub round: u32,
    pub equipment_id: u32,
    pub card_index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveContraption {
    pub round: u32,
    pub id: u32,
    pub positions: Vec<LivePosition>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LivePlayerInfo {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<u32>,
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
    #[serde(default, skip_serializing_if = "LiveBoard::is_empty")]
    pub board: LiveBoard,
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

/// A model win-probability snapshot recorded during a live or spectated match,
/// later matched against the saved `.grbr` replay's actual outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LivePredictionRecord {
    pub battle_id: String,
    pub round: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_spectating: bool,
    pub player0_id: String,
    pub player0_name: String,
    pub player1_id: String,
    pub player1_name: String,
    pub player0_win_prob: f64,
    pub predicted_winner_id: String,
    #[serde(default)]
    pub actual_winner_id: Option<String>,
    #[serde(default)]
    pub matched_replay_path: Option<String>,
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
        assert!(session.enemy_board.is_empty());
        assert!(session.center_board.is_empty());
        assert!(session.players[0].team.is_none());
        assert!(session.players[0].seat.is_none());
        assert!(session.players[0].board.is_empty());
        assert!(session.players[0].starter_pack.is_none());
        assert!(session.players[0].starting_reactor_hp.is_none());
        assert!(session.players[0].round_supply.is_empty());
    }
}
