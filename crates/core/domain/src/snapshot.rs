//! `MatchSnapshot` v2: deployment state and fight outcomes per round.
//!
//! Produced by `tb-grbr`, consumed by analysis, storage, features and UI. Coordinates are replay
//! metres (x east, y north). Unit levels are 1-based. Player order follows the replay's
//! `playerRecords`; in a 1v1 the first player is "Player A" for datasets.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::catalog::CatalogKind;
use crate::unknown::UnknownIdReport;

pub const SCHEMA_VERSION: &str = "2.0.0";

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitStatus {
    Existing,
    New,
    Moved,
    Upgraded,
    Teched,
}

/// One unit group on the board at the start of a round's fight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardUnit {
    /// Replay unit index, unique per player and match.
    pub instance_id: String,
    pub unit_id: String,
    pub level: u8,
    pub x: f64,
    pub y: f64,
    /// Degrees; 90 when the replay marks the unit as rotated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<f64>,
    /// False when the replay gives no placement evidence; x/y are placeholders then.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub position_known: bool,
    pub tech_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// All fitted items. Legacy snapshots only carry the primary item above.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub item_ids: Vec<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sell_supply: Option<i32>,
    pub status: UnitStatus,
}

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

/// A resolved catalog reference attached to an action or player state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionRef {
    /// Remaining ordered control points after the primary target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_positions: Vec<Position>,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_unknown: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Buy,
    Move,
    Sell,
    Upgrade,
    Tech,
    Item,
    Device,
    Spell,
    Unlock,
    Tower,
    Specialist,
    Reinforcement,
    Finish,
    Undo,
    Concede,
    Unknown,
}

/// One deployment action in source order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoundAction {
    pub kind: ActionKind,
    /// Original `xsi:type`, e.g. `PAD_BuyUnit`.
    pub source_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<ActionRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undone: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FightUnit {
    pub instance_id: String,
    pub unit_id: String,
    pub level: u8,
    pub x: f64,
    pub y: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<f64>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub position_known: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exp: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sell_supply: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub item_ids: Vec<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub durability: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_count: Option<i32>,
}

/// Everything one player's `FightReport` records beyond the round result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FightReportDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dead_score: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destroyed_crystal_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destroyed_huge_mech_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bonus: Option<i64>,
    /// Devices standing for the fight: shield generators, sentry missiles, interceptors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contraptions: Vec<Construction>,
    /// Buildings standing for the fight: walls, cannons and barricades.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constructions: Vec<Construction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standing_zones: Vec<StandingZone>,
    /// Surviving formations recorded after the fight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub survivors: Vec<FightUnit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub item_hashes: Vec<String>,
    /// Indices of squads destroyed in this fight (`DeadUnits`, build 2409+).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dead_units: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Construction {
    pub index: i32,
    pub id: i32,
    pub position: Position,
    pub durability: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StandingZone {
    pub skill_id: i32,
    pub positions: Vec<Position>,
    pub active_state: i32,
    pub grid_info: Vec<i32>,
    pub remaining_rounds: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommanderSkillSlot {
    pub index: i32,
    pub id: i32,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub cooling_round: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub get_round: Option<i32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeploymentCheckpoint {
    pub system_seed: Option<i64>,
    pub first_round_supply: Option<i32>,
    pub max_round_supply: Option<i32>,
    pub round_supply_increase: Option<i32>,
    pub last_round_supply: Option<i32>,
    pub loadout: std::collections::BTreeMap<i32, Vec<i32>>,
    pub reinforce_items: Vec<Vec<i32>>,
    pub inventory: Vec<i32>,
    pub constructions: Vec<Construction>,
    pub standing_zones: Vec<StandingZone>,
    /// Construction indices targeted during deployment, in command order.
    pub construction_targets: Vec<i32>,
    /// Research Center blueprints already activated at this checkpoint.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blueprints: Vec<i32>,
    /// Energy Tower skill activations still recorded at this checkpoint.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub energy_tower_skills: Vec<i32>,
    /// Tower strengthening levels by tower index.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tower_strengthen_levels: Vec<i32>,
    /// Commander skill panel slots, including cooldown and active state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commander_skills: Vec<CommanderSkillSlot>,
}

/// One player's state for one round.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerRoundState {
    #[serde(default)]
    pub checkpoint: DeploymentCheckpoint,
    pub player_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specialist_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_officer_ids: Vec<String>,
    pub supply_spent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint_supply: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supply_available: Option<f64>,
    pub estimated_army_value: f64,
    pub deployments_used: u32,
    /// Reactor HP at the start of this round, when the replay records it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reactor_hp: Option<i64>,
    pub unlocked_units: Vec<String>,
    pub active_spells: Vec<ActionRef>,
    pub tower_upgrades: Vec<ActionRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<ActionRef>,
    pub units: Vec<BoardUnit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_units: Vec<BoardUnit>,
    pub actions: Vec<RoundAction>,
}

impl PlayerRoundState {
    /// Map structures present in this round's fight: the checkpoint's list without
    /// the ones Field Recovery sold during deployment.
    pub fn standing_constructions(&self) -> impl Iterator<Item = &Construction> {
        self.checkpoint.constructions.iter().filter(|construction| {
            let sold = format!("construction:{}", construction.index);
            !self.actions.iter().any(|action| {
                !action.undone
                    && action.kind == ActionKind::Sell
                    && action.instance_id.as_deref() == Some(sold.as_str())
            })
        })
    }
}

/// A player's result in one fight, as the replay writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FightResult {
    Win,
    Lose,
    /// The game writes "Deuce".
    Draw,
}

impl FightResult {
    /// Map a recorded value. Anything other than `Win`, `Lose` or `Deuce` is unknown.
    pub fn from_replay(value: &str) -> Option<Self> {
        match value.trim() {
            "Win" => Some(Self::Win),
            "Lose" => Some(Self::Lose),
            "Deuce" => Some(Self::Draw),
            _ => None,
        }
    }
}

/// Where a round's fight results came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeSource {
    /// The `roundFightResult` list every round record carries.
    FightResultList,
    /// No fight result is recorded. Reactor HP or damage may still be known.
    None,
}

/// One player's side of a round's fight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerRoundOutcome {
    pub player_id: String,
    /// A fight where every unit dies reads `Win` for both players.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<FightResult>,
    /// Reactor HP at the start of the round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reactor_hp_before: Option<i64>,
    /// Reactor HP at the start of the next round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reactor_hp_after: Option<i64>,
    /// Reactor damage this player dealt in the fight (the fight report's `Score`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_dealt: Option<i64>,
    /// The fight report's `AliveMechCount` for this player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alive_mech_count: Option<u32>,
    /// Remaining fields of this player's `FightReport`, when the report exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fight: Option<FightReportDetails>,
}

/// What the replay records about one round's fight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoundOutcome {
    pub source: OutcomeSource,
    /// In replay player order.
    pub players: Vec<PlayerRoundOutcome>,
}

impl RoundOutcome {
    pub fn player(&self, player_id: &str) -> Option<&PlayerRoundOutcome> {
        self.players.iter().find(|p| p.player_id == player_id)
    }
}

/// How the match ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchResult {
    /// Players the replay names as winners. Empty when it does not say.
    pub winner_player_ids: Vec<String>,
    /// The player who conceded during the last round's deployment. That round was not fought.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conceded_by: Option<String>,
    /// True when the number of winners fits the mode: one in 1v1 and brawls, two in 2v2.
    pub settled: bool,
}

/// A consistency finding. Real replays have none; an edited replay usually has at least one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ReplayProblem {
    /// Stable identifier, e.g. `results-hp`.
    pub code: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoundSnapshot {
    pub round_number: u32,
    /// Keyed by player ID.
    pub players: BTreeMap<String, PlayerRoundState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<RoundOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerMeta {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmr: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mmr_delta: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_ranked: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchMode {
    #[serde(rename = "1v1")]
    OneVsOne,
    #[serde(rename = "2v2")]
    TwoVsTwo,
    /// 4-player brawl / free-for-all.
    Ffa,
    Unknown,
}

impl MatchMode {
    /// Map the replay's `MatchMode` value.
    pub fn from_replay(value: &str) -> Self {
        match value.trim() {
            "VS_1_1" => Self::OneVsOne,
            "VS_2_2" => Self::TwoVsTwo,
            "FFA" | "VS_4_Scuffle" => Self::Ffa,
            _ => Self::Unknown,
        }
    }
}

/// A non-fatal parser finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayWarning {
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_number: Option<u32>,
}

/// One occurrence of an ID the catalog does not know.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UnknownIdOccurrence {
    pub kind: CatalogKind,
    pub id: String,
    pub player_id: String,
    pub round_number: u32,
}

/// Raw `BattleInfo` header fields, kept alongside the normalized match metadata.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BattleInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_time: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_seed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prepare_time: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deploy_time: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fight_time: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_round: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blueprint_increase_supply: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_advance_team: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_reinforcement: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_unit_reinforcement: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_construction: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_blueprint_level: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_unit_reinforce: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survive_mode_difficulty: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_type: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_rules: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchMeta {
    pub file_name: String,
    /// Replay `Version`, e.g. `2379`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_version: Option<String>,
    /// Catalog build used to resolve IDs, e.g. `2.1.0.2.2379`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_version: Option<String>,
    /// The game's match ID. Exports replace it with a salted pseudonym.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_id: Option<String>,
    /// Full raw `BattleInfo` fields when parsed from a replay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battle_info: Option<BattleInfo>,
    pub mode: MatchMode,
    pub players: Vec<PlayerMeta>,
    pub result: MatchResult,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<ReplayProblem>,
    pub unknown_ids: Vec<UnknownIdOccurrence>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<ReplayWarning>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchSnapshot {
    pub schema_version: String,
    pub meta: MatchMeta,
    pub rounds: Vec<RoundSnapshot>,
}

impl MatchSnapshot {
    /// Historical tournament replays use different balance data from the bundled catalog.
    pub fn is_historical_2340(&self) -> bool {
        self.meta
            .game_version
            .as_deref()
            .and_then(|v| v.rsplit('.').next())
            == Some("2340")
    }

    pub fn round(&self, round_number: u32) -> Option<&RoundSnapshot> {
        self.rounds.iter().find(|r| r.round_number == round_number)
    }

    /// Aggregated unknown IDs for catalog maintenance.
    pub fn unknown_id_report(&self) -> UnknownIdReport {
        let mut report = UnknownIdReport::default();
        report.add_match(self);
        report
    }

    pub fn is_one_vs_one(&self) -> bool {
        self.meta.mode == MatchMode::OneVsOne && self.meta.players.len() == 2
    }
}
