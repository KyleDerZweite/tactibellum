//! Match markers observed in build 2386's Unity Player.log.

use std::collections::BTreeMap;

use serde::Deserialize;
use tb_domain::live::{
    LiveBoard, LivePhase, LivePlayerInfo, LivePosition, LiveSession, LiveSquad, LiveUnitSummary,
    MatchRatings, PlayerRating,
};
use tb_domain::{MatchMode, PatchData};

mod board;
mod hangar;
mod specialist_draft;

use board::{BoardOps, BoardTracker};
use hangar::HangarMessage;
use specialist_draft::SpecialistDraft;

#[derive(Debug, Default)]
pub struct LiveLogParser {
    account: Option<String>,
    battle: Option<String>,
    session: LiveSession,
    player_indices: Vec<u32>,
    completed_round: Option<u32>,
    awaiting_operation: bool,
    awaiting_player_status: bool,
    awaiting_fight_supply: bool,
    awaiting_settlement: bool,
    awaiting_hangar: Option<HangarMessage>,
    verified_draft_build: bool,
    specialist_draft: Option<SpecialistDraft>,
    boards: BTreeMap<u32, BoardTracker>,
    center_board: BoardTracker,
}

#[derive(Deserialize)]
struct MatchStart {
    info: BattleInfo,
    playeres: Vec<Participant>,
}

#[derive(Deserialize)]
struct BattleInfo {
    #[serde(rename = "BattleID")]
    battle_id: String,
    #[serde(rename = "Type", default)]
    battle_type: Option<u32>,
    #[serde(rename = "SubType", default)]
    sub_type: Option<u32>,
    #[serde(rename = "EnableAdvanceTeam", default)]
    enable_advance_team: bool,
}

#[derive(Deserialize)]
struct Participant {
    #[serde(rename = "baseInfo")]
    base_info: PlayerInfo,
    #[serde(rename = "unitsTechnology", default)]
    units_technology: BTreeMap<u32, UnitTechnology>,
}

#[derive(Deserialize)]
struct UnitTechnology {
    #[serde(rename = "passiveSkills", default)]
    passive_skills: Vec<TechId>,
}

fn equipped_techs(techs: BTreeMap<u32, UnitTechnology>) -> BTreeMap<u32, Vec<u32>> {
    techs
        .into_iter()
        .map(|(unit, tech)| {
            (
                unit,
                tech.passive_skills
                    .into_iter()
                    .map(|skill| skill.id)
                    .collect(),
            )
        })
        .collect()
}

#[derive(Deserialize)]
struct TechId {
    id: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlayerInfo {
    userid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    team: u32,
    #[serde(default)]
    index: Option<u32>,
    #[serde(default)]
    is_fun: bool,
    #[serde(default)]
    elo_score: serde_json::Value,
    #[serde(default)]
    fun_score: serde_json::Value,
    #[serde(rename = "eloScore2v2", default)]
    elo_score_2v2: serde_json::Value,
    #[serde(rename = "funScore2v2", default)]
    fun_score_2v2: serde_json::Value,
}

impl PlayerInfo {
    fn fun_mmr(&self, mode: Option<MatchMode>) -> Option<i32> {
        positive_score(if mode == Some(MatchMode::TwoVsTwo) {
            &self.fun_score_2v2
        } else {
            &self.fun_score
        })
    }

    fn mmr(&self, mode: Option<MatchMode>) -> Option<i32> {
        match (mode, self.is_fun) {
            (_, true) => self.fun_mmr(mode),
            (Some(MatchMode::TwoVsTwo), false) => positive_score(&self.elo_score_2v2),
            (_, false) => None,
        }
        .or_else(|| positive_score(&self.elo_score))
    }
}

fn positive_score(value: &serde_json::Value) -> Option<i32> {
    i32::try_from(value.as_i64()?)
        .ok()
        .filter(|&score| score > 0)
}

fn match_mode(info: &BattleInfo, players: &[Participant]) -> Option<MatchMode> {
    match players {
        [_, _] if info.battle_type == Some(3) => Some(MatchMode::OneVsOne),
        [a, b, c, d] => {
            let mut teams = [a, b, c, d].map(|player| player.base_info.team);
            teams.sort_unstable();
            let [first, second, third, fourth] = teams;
            if first != 0 && first == second && second != third && third == fourth {
                Some(MatchMode::TwoVsTwo)
            } else if (first != second && second != third && third != fourth)
                || (teams == [0, 0, 0, 0] && info.sub_type != Some(1))
            {
                Some(MatchMode::Ffa)
            } else if info.sub_type == Some(1) {
                Some(MatchMode::TwoVsTwo)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[derive(Deserialize)]
struct StageInfo {
    snap: StageSnapshot,
    state: Option<u32>,
}

#[derive(Deserialize)]
struct StageSnapshot {
    info: BattleInfo,
    players: Vec<StagePlayer>,
    #[serde(rename = "curRound", default)]
    cur_round: Option<u32>,
}

#[derive(Deserialize)]
struct StagePlayer {
    #[serde(rename = "baseInfo")]
    base_info: PlayerInfo,
    detail: StagePlayerDetail,
    #[serde(default)]
    operations: Vec<OperationData>,
}

#[derive(Deserialize)]
struct StagePlayerDetail {
    #[serde(rename = "reactorCore")]
    reactor_core: Option<u32>,
    #[serde(rename = "roundSupply", default)]
    round_supply: Option<i32>,
    #[serde(rename = "unitIndex", default)]
    unit_index: Option<u32>,
    #[serde(rename = "unitsTechnology")]
    units_technology: Option<BTreeMap<u32, UnitTechnology>>,
    #[serde(default)]
    units: BTreeMap<u32, FightUnit>,
}

#[derive(Deserialize)]
struct FightSupply {
    #[serde(rename = "playerSupply")]
    player_supply: Vec<i32>,
}

#[derive(Deserialize)]
struct FightResult {
    reports: BTreeMap<u32, FightReport>,
}

#[derive(Deserialize)]
struct FightReport {
    base: FightScore,
    control: Option<UnitControl>,
}

#[derive(Deserialize)]
struct FightScore {
    #[serde(default)]
    score: u32,
}

#[derive(Deserialize)]
struct UnitControl {
    #[serde(default)]
    units: Vec<FightUnit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FightUnit {
    id: u32,
    level: u32,
    position: Option<LivePosition>,
    #[serde(default)]
    buy_cost: u32,
    #[serde(default)]
    exp: u32,
    #[serde(default)]
    direction: u32,
    #[serde(default)]
    index: u32,
}

impl From<FightUnit> for LiveSquad {
    fn from(unit: FightUnit) -> Self {
        Self {
            unit_id: unit.id,
            level: unit.level,
            position: unit.position,
            buy_cost: unit.buy_cost,
            xp: unit.exp,
            direction: unit.direction,
            index: unit.index,
        }
    }
}

#[derive(Deserialize)]
struct Operation {
    #[serde(rename = "playerIndex", default)]
    player_index: u32,
    data: OperationData,
}

#[derive(Deserialize)]
struct OperationData {
    #[serde(rename = "SelectAdvanceteam")]
    select_advance_team: Option<AdvanceSelection>,
    #[serde(flatten)]
    board: BoardOps,
}

#[derive(Deserialize)]
struct AdvanceSelection {
    #[serde(default)]
    index: usize,
}

#[derive(Deserialize)]
struct PlayerStatusMessage {
    #[serde(rename = "playerOps", default)]
    player_ops: Vec<PlayerOpsBatch>,
}

#[derive(Deserialize)]
struct PlayerOpsBatch {
    #[serde(rename = "playerIndex", default)]
    player_index: u32,
    #[serde(default)]
    data: Vec<OperationData>,
}

#[derive(Deserialize)]
struct SceneSettlementMessage {
    data: Option<SceneSettlementData>,
}

#[derive(Deserialize)]
struct SceneSettlementData {
    #[serde(rename = "addElo")]
    add_elo: Option<i32>,
}

fn summarize_units(units: impl IntoIterator<Item = (u32, u32)>) -> Vec<LiveUnitSummary> {
    let mut counts = BTreeMap::new();
    for (unit_id, level) in units {
        *counts.entry((unit_id, level)).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|((unit_id, level), count)| LiveUnitSummary {
            unit_id,
            level,
            count,
        })
        .collect()
}

/// An operation the client sent. Long headers wrap, leaving `for player : …` on its own line.
fn sent_operation(line: &str) -> Option<(u32, Operation)> {
    let (header, payload) = line.split_once("for player : ")?;
    if !header.is_empty() && !(header.starts_with("[C] ") && header.contains(" send message : ")) {
        return None;
    }
    let (sender, json) = payload.split_once(" - ")?;
    Some((sender.parse().ok()?, decode(json)?))
}

fn decode<T: serde::de::DeserializeOwned>(json: &str) -> Option<T> {
    serde_json::Deserializer::from_str(json)
        .into_iter()
        .next()?
        .ok()
}

impl LiveLogParser {
    pub fn session(&self) -> &LiveSession {
        &self.session
    }

    /// Consume one complete log line. Collect ratings independently of the current UI phase.
    pub fn push_line(&mut self, line: &str, ratings: &mut MatchRatings) {
        let line = line.trim();
        if let Some(version) = line.strip_prefix("[C] game version : ") {
            self.verified_draft_build = matches!(version, "2.1.0.3.2386" | "2.2.0.0.2409");
            self.specialist_draft = None;
        }
        if let Some(draft) = &mut self.specialist_draft
            && self.session.phase == LivePhase::Starting
        {
            draft.observe_line(line);
            if let Some((header, payload)) =
                line.split_once(" - player message : GameRiver.PAD_ChooseAdvanceTeam for player : ")
                && header.starts_with("[C] ")
                && header.contains(" send message : ")
                && let Some((sender, json)) = payload.split_once(" - ")
                && let (Ok(sender), Some(operation)) =
                    (sender.parse::<u32>(), decode::<Operation>(json))
                && sender == operation.player_index
                && self
                    .session
                    .players
                    .iter()
                    .zip(&self.player_indices)
                    .any(|(player, &index)| player.is_local && index == sender)
                && let Some(selection) = operation.data.select_advance_team
            {
                draft.select(sender, selection.index);
            }
        }
        if let Some(message) = self.awaiting_hangar.take()
            && line.starts_with('[')
            && message.apply(line, &mut self.session.hangar)
        {
            return;
        }
        self.awaiting_hangar = HangarMessage::from_header(line);
        let awaiting_operation = std::mem::take(&mut self.awaiting_operation);
        let awaiting_player_status = std::mem::take(&mut self.awaiting_player_status);
        let awaiting_fight_supply = std::mem::take(&mut self.awaiting_fight_supply);
        let awaiting_settlement = std::mem::take(&mut self.awaiting_settlement);
        if line.ends_with(" - [PushOperate]") && line.contains(" recv message ") {
            self.awaiting_operation = true;
        } else if line.ends_with(" - [PushPlayerStatus]") && line.contains(" recv message ") {
            self.awaiting_player_status = true;
        } else if line.ends_with(" - [PushEnterFightInfo]") && line.contains(" recv message ") {
            self.awaiting_fight_supply = true;
        } else if line.ends_with(" - [PushSceneSettlement]") && line.contains(" recv message ") {
            self.awaiting_settlement = true;
        } else if awaiting_operation
            && line.starts_with('[')
            && let Some(operations) = decode::<Vec<Operation>>(line)
        {
            for operation in operations {
                self.record_operation(operation);
            }
        } else if awaiting_player_status
            && line.starts_with('[')
            && let Some(statuses) = decode::<Vec<PlayerStatusMessage>>(line)
        {
            for status in statuses {
                for batch in status.player_ops {
                    self.record_player_status_batch(batch);
                }
            }
        } else if awaiting_settlement
            && line.starts_with('[')
            && let Some(settlements) = decode::<Vec<SceneSettlementMessage>>(line)
        {
            for settlement in settlements {
                if let Some(add_elo) = settlement.data.and_then(|d| d.add_elo) {
                    self.record_settlement_elo(add_elo, ratings);
                }
            }
        } else if awaiting_fight_supply
            && line.starts_with('[')
            && let Some(messages) = decode::<Vec<FightSupply>>(line)
        {
            for message in messages {
                self.record_remaining_supply(message);
            }
        } else if line.contains("Protos.Fight.RequestFightResult / GameRiver.FightResultInfo - ")
            && let Some((_, json)) = line.split_once("GameRiver.FightResultInfo - ")
            && let Some(result) = decode(json)
        {
            self.record_fight(result);
        } else if line.starts_with('[')
            && line.contains("\"snap\"")
            && line.contains("\"BattleID\"")
            && let Some(stages) = decode::<Vec<StageInfo>>(line)
        {
            for stage in stages {
                self.update_stage(stage, ratings);
            }
        } else if let Some((sender, operation)) = sent_operation(line) {
            self.record_sent_operation(sender, operation);
        } else if let Some(id) = line.strip_prefix("[C] receive server id :") {
            let id = id.trim();
            if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()) {
                self.account = Some(id.to_owned());
            }
        } else if line.contains("\"BattleID\"") && line.contains("\"playeres\"") {
            if let Some((start, _)) = line
                .match_indices('[')
                .find(|(index, _)| line[index + 1..].trim_start().starts_with('{'))
                && let Some(messages) = decode::<Vec<MatchStart>>(&line[start..])
            {
                for message in messages {
                    self.start(message, ratings);
                }
            }
        } else if line == "[C] match enter entry state" {
            if matches!(self.session.phase, LivePhase::Idle | LivePhase::Finished) {
                self.reset_match();
                self.session.phase = LivePhase::Starting;
            }
        } else if let Some(round) = line
            .strip_prefix("[C] match enter deploy state . round : [")
            .and_then(|tail| tail.strip_suffix(']'))
            .and_then(|round| round.parse::<u32>().ok())
            .filter(|&round| round > 0)
        {
            if self.session.phase != LivePhase::Finished {
                if let Some(draft) = self.specialist_draft.take()
                    && self.session.phase == LivePhase::Starting
                    && round == 1
                {
                    self.confirm_draft(&draft);
                    self.sync_boards();
                }
                if self.session.round != Some(round) {
                    for tracker in self.boards.values_mut() {
                        tracker.start_round();
                    }
                    self.center_board.start_round();
                }
                self.session.phase = LivePhase::Deploying;
                self.session.round = Some(round);
            }
        } else if line == "[C] match enter fight state" {
            if self.session.phase != LivePhase::Finished {
                self.session.phase = LivePhase::Fighting;
            }
        } else if line.starts_with("[C] [")
            && let Some((player, supply)) = line.rsplit_once(" round supply : ")
        {
            self.record_opening_supply(player, supply);
        } else if line == "[C] match enter match over state"
            || line.starts_with("[C] process message immediate : GameRiver.GameOverInfo ,")
        {
            if self.session.phase != LivePhase::Idle {
                self.session.phase = LivePhase::Finished;
            }
        } else if line == "[C] player quit match"
            || (line == "[C] clear match data" && self.session.is_spectating)
        {
            self.reset_match();
        } else if line.starts_with("[Discord] UpdateRichPresence: MultiBattleWatch")
            && self.session.phase != LivePhase::Idle
        {
            self.session.is_spectating = true;
        } else if line.starts_with("[Discord] UpdateRichPresence: Battle1V1 ")
            && self.session.phase != LivePhase::Idle
        {
            self.session.mode = Some(MatchMode::OneVsOne);
        } else if line.starts_with("[Discord] UpdateRichPresence: Battle2V2 ")
            && self.session.phase != LivePhase::Idle
        {
            self.session.mode = Some(MatchMode::TwoVsTwo);
        } else if (line.starts_with("[Discord] UpdateRichPresence: Battle4")
            || line.starts_with("[Discord] UpdateRichPresence: BattleFFA")
            || line.starts_with("[Discord] UpdateRichPresence: BattleScuffle"))
            && self.session.phase != LivePhase::Idle
        {
            self.session.mode = Some(MatchMode::Ffa);
        }
    }

    fn reset_match(&mut self) {
        *self = Self {
            account: self.account.take(),
            verified_draft_build: self.verified_draft_build,
            session: LiveSession {
                hangar: self.session.hangar.take(),
                ..LiveSession::default()
            },
            ..Self::default()
        };
    }

    fn start(&mut self, message: MatchStart, ratings: &mut MatchRatings) {
        let mode = match_mode(&message.info, &message.playeres);
        let battle = message.info.battle_id;
        if battle.is_empty() || message.playeres.is_empty() {
            return;
        }
        let has_explicit_index = message
            .playeres
            .iter()
            .any(|player| player.base_info.index.is_some());
        let player_indices: Vec<u32> = message
            .playeres
            .iter()
            .enumerate()
            .map(|(position, player)| {
                if has_explicit_index {
                    player.base_info.index.unwrap_or(0)
                } else {
                    position as u32
                }
            })
            .collect();
        let players: Vec<_> = message
            .playeres
            .into_iter()
            .zip(&player_indices)
            .map(|(participant, &seat)| {
                let player = participant.base_info;
                LivePlayerInfo {
                    team: (player.team != 0).then_some(player.team),
                    seat: Some(seat),
                    mmr: player.mmr(mode),
                    fun_mmr: player.fun_mmr(mode),
                    is_ranked: !player.is_fun,
                    is_local: self.account.as_ref() == Some(&player.userid),
                    id: player.userid,
                    name: player.name,
                    equipped_techs: equipped_techs(participant.units_technology),
                    ..LivePlayerInfo::default()
                }
            })
            .collect();
        for player in &players {
            // Recorded opponents use userid 1. Ratings belong to real accounts.
            if player.id.len() == 18
                && player.id.bytes().all(|byte| byte.is_ascii_digit())
                && let Some(mmr) = player.mmr
            {
                ratings.entry(battle.clone()).or_default().insert(
                    player.id.clone(),
                    PlayerRating {
                        mmr,
                        is_ranked: player.is_ranked,
                        mmr_delta: None,
                    },
                );
            }
        }
        if self.battle.as_ref() == Some(&battle) {
            return;
        }
        self.reset_match();
        self.battle = Some(battle.clone());
        self.player_indices = player_indices;
        let opponent = match players.as_slice() {
            [first, second] if first.is_local => Some(second),
            [first, second] if second.is_local => Some(first),
            _ => None,
        };
        self.session = LiveSession {
            hangar: self.session.hangar.take(),
            battle_id: Some(battle),
            phase: LivePhase::Starting,
            opponent: opponent
                .map(|player| player.name.clone())
                .filter(|name| !name.is_empty()),
            mode,
            players,
            ..LiveSession::default()
        };
    }

    fn record_settlement_elo(&mut self, add_elo: i32, ratings: &mut MatchRatings) {
        let Some(battle) = self.battle.as_ref() else {
            return;
        };
        let Some(local) = self
            .session
            .players
            .iter_mut()
            .find(|player| player.is_local && player.is_ranked)
        else {
            return;
        };
        let Some(pre_mmr) = local.mmr else {
            return;
        };
        let post_mmr = pre_mmr.saturating_add(add_elo);
        local.mmr = Some(post_mmr);
        ratings.entry(battle.clone()).or_default().insert(
            local.id.clone(),
            PlayerRating {
                mmr: post_mmr,
                is_ranked: true,
                mmr_delta: Some(add_elo),
            },
        );
    }

    fn update_stage(&mut self, stage: StageInfo, ratings: &mut MatchRatings) {
        let snapshot = stage.snap;
        let mut initialized_from_stage = false;
        if self.battle.as_ref() != Some(&snapshot.info.battle_id) {
            if snapshot.info.battle_id.is_empty() || snapshot.players.is_empty() {
                return;
            }
            let teams: Vec<u32> = snapshot
                .players
                .iter()
                .map(|player| player.base_info.team)
                .collect();
            let mode = match teams.as_slice() {
                [_, _] if snapshot.info.battle_type == Some(3) => Some(MatchMode::OneVsOne),
                [a, b, c, d] => {
                    let mut sorted = [*a, *b, *c, *d];
                    sorted.sort_unstable();
                    let [first, second, third, fourth] = sorted;
                    if first != 0 && first == second && second != third && third == fourth {
                        Some(MatchMode::TwoVsTwo)
                    } else if (first != second && second != third && third != fourth)
                        || (sorted == [0, 0, 0, 0] && snapshot.info.sub_type != Some(1))
                    {
                        Some(MatchMode::Ffa)
                    } else if snapshot.info.sub_type == Some(1) {
                        Some(MatchMode::TwoVsTwo)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            let has_explicit_index = snapshot
                .players
                .iter()
                .any(|player| player.base_info.index.is_some());
            let player_indices: Vec<u32> = snapshot
                .players
                .iter()
                .enumerate()
                .map(|(position, player)| {
                    if has_explicit_index {
                        player.base_info.index.unwrap_or(0)
                    } else {
                        position as u32
                    }
                })
                .collect();
            let players: Vec<_> = snapshot
                .players
                .iter()
                .zip(&player_indices)
                .map(|(stage_player, &seat)| {
                    let player = &stage_player.base_info;
                    LivePlayerInfo {
                        team: (player.team != 0).then_some(player.team),
                        seat: Some(seat),
                        mmr: player.mmr(mode),
                        fun_mmr: player.fun_mmr(mode),
                        is_ranked: !player.is_fun,
                        is_local: self.account.as_ref() == Some(&player.userid),
                        id: player.userid.clone(),
                        name: player.name.clone(),
                        ..LivePlayerInfo::default()
                    }
                })
                .collect();
            let battle = snapshot.info.battle_id.clone();
            for player in &players {
                if player.id.len() == 18
                    && player.id.bytes().all(|byte| byte.is_ascii_digit())
                    && let Some(mmr) = player.mmr
                {
                    ratings.entry(battle.clone()).or_default().insert(
                        player.id.clone(),
                        PlayerRating {
                            mmr,
                            is_ranked: player.is_ranked,
                            mmr_delta: None,
                        },
                    );
                }
            }
            self.reset_match();
            self.battle = Some(battle.clone());
            self.player_indices = player_indices;
            let is_spectating = !players.iter().any(|player| player.is_local);
            let opponent = match players.as_slice() {
                [first, second] if first.is_local => Some(second),
                [first, second] if second.is_local => Some(first),
                [_, second] if is_spectating => Some(second),
                _ => None,
            };
            let cur_round = snapshot.cur_round.filter(|&r| r > 0);
            let phase = if cur_round.is_some() {
                LivePhase::Deploying
            } else {
                LivePhase::Starting
            };
            self.session = LiveSession {
                hangar: self.session.hangar.take(),
                battle_id: Some(battle),
                phase,
                round: cur_round,
                opponent: opponent
                    .map(|player| player.name.clone())
                    .filter(|name| !name.is_empty()),
                mode,
                is_spectating,
                players,
                ..LiveSession::default()
            };
            initialized_from_stage = true;
        }
        let is_two_vs_two = self.session.mode == Some(MatchMode::TwoVsTwo);
        let before_selection = stage.state == Some(1)
            && matches!(
                self.session.mode,
                Some(MatchMode::OneVsOne | MatchMode::TwoVsTwo)
            );
        if self.verified_draft_build
            && before_selection
            && self.session.mode == Some(MatchMode::OneVsOne)
            && self.session.phase == LivePhase::Starting
        {
            let valid_draft = snapshot.info.enable_advance_team
                && snapshot.info.battle_type == Some(3)
                && matches!(snapshot.players.as_slice(), [first, second]
                if matches!(
                    (first.base_info.index.unwrap_or(0), second.base_info.index.unwrap_or(0)),
                    (0, 1) | (1, 0)
                )
                    && first.base_info.userid != second.base_info.userid
                    && self.session.players.iter().all(|player| {
                        player.id == first.base_info.userid || player.id == second.base_info.userid
                    }));
            if valid_draft {
                self.specialist_draft
                    .get_or_insert_with(SpecialistDraft::default);
            } else {
                self.specialist_draft = None;
            }
        }
        let mut two_vs_two_team_cores: BTreeMap<u32, i64> = BTreeMap::new();
        let mut boards_updated = false;
        let stage_round = snapshot.cur_round.filter(|&r| r > 0).or(self.session.round);
        let has_explicit_index = snapshot
            .players
            .iter()
            .any(|player| player.base_info.index.is_some());
        for (position, stage_player) in snapshot.players.into_iter().enumerate() {
            let seat = if initialized_from_stage && !has_explicit_index {
                position as u32
            } else {
                stage_player.base_info.index.unwrap_or(0)
            };
            if let Some((player, index)) = self
                .session
                .players
                .iter_mut()
                .zip(&mut self.player_indices)
                .find(|(player, _)| player.id == stage_player.base_info.userid)
            {
                if let Some(techs) = stage_player.detail.units_technology {
                    player.equipped_techs = equipped_techs(techs);
                }
                *index = seat;
                player.seat = Some(seat);
                if stage_player.base_info.team != 0 {
                    player.team = Some(stage_player.base_info.team);
                }
                if let Some(supply) = stage_player.detail.round_supply
                    && let Some(round) = stage_round
                {
                    player.round_supply.entry(round).or_default().opening = Some(supply);
                }
                if let Some(hp) = stage_player.detail.reactor_core
                    && (!before_selection || self.session.phase == LivePhase::Starting)
                {
                    if is_two_vs_two {
                        if let Some(team) = player.team {
                            *two_vs_two_team_cores.entry(team).or_insert(0) += i64::from(hp);
                        }
                    } else {
                        player.reactor_hp = (!before_selection).then_some(hp);
                        player.unadjusted_reactor_hp = before_selection.then_some(i64::from(hp));
                    }
                }
                if !stage_player.detail.units.is_empty() {
                    let squads: Vec<LiveSquad> = stage_player
                        .detail
                        .units
                        .into_values()
                        .map(LiveSquad::from)
                        .collect();
                    self.boards
                        .entry(seat)
                        .or_default()
                        .sync_from_stage_units(&squads, stage_player.detail.unit_index);
                    boards_updated = true;
                }
                if initialized_from_stage
                    && !stage_player.operations.is_empty()
                    && let Some(round) = stage_round
                {
                    let tracker = self.boards.entry(seat).or_default();
                    for op in &stage_player.operations {
                        tracker.apply(&op.board, round);
                    }
                    boards_updated = true;
                }
            }
        }
        if boards_updated {
            self.sync_boards();
        }
        if is_two_vs_two && !two_vs_two_team_cores.is_empty() {
            for player in &mut self.session.players {
                if let Some(team) = player.team
                    && let Some(&team_hp) = two_vs_two_team_cores.get(&team)
                {
                    if before_selection {
                        player.reactor_hp = None;
                        player.unadjusted_reactor_hp = Some(team_hp);
                    } else if let Ok(hp) = u32::try_from(team_hp) {
                        player.reactor_hp = Some(hp);
                        player.unadjusted_reactor_hp = None;
                    }
                }
            }
        }
    }

    fn confirm_draft(&mut self, draft: &SpecialistDraft) {
        let Some(specialists) = draft.confirmed() else {
            return;
        };
        let packs = draft.confirmed_starter_packs();
        for (player, &index) in self.session.players.iter_mut().zip(&self.player_indices) {
            let index = index as usize;
            player.specialist_id = specialists.get(index).cloned().flatten();
            player.starter_pack = packs.get(index).cloned().flatten();
            if player.specialist_id.as_deref() == Some("20032") {
                self.boards
                    .entry(index as u32)
                    .or_default()
                    .enable_elite_specialist();
            }
        }
        self.apply_specialist_hp_modifiers();
    }

    fn apply_specialist_hp_modifiers(&mut self) {
        let patch = PatchData::bundled();
        if self.session.mode == Some(MatchMode::TwoVsTwo) {
            let mut team_members: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
            for (idx, player) in self.session.players.iter().enumerate() {
                if let Some(team) = player.team {
                    team_members.entry(team).or_default().push(idx);
                }
            }
            for indices in team_members.values() {
                if indices.len() != 2 {
                    continue;
                }
                let Some(base_hp) = self.session.players[indices[0]].unadjusted_reactor_hp else {
                    continue;
                };
                let mut total_modifier = 0i64;
                let mut all_observed = true;
                for &idx in indices {
                    let player = &self.session.players[idx];
                    let specialist = player
                        .specialist_id
                        .as_ref()
                        .and_then(|id| patch.specialists.get(id))
                        .and_then(|entry| entry.reactor_hp_modifier);
                    let pack = player
                        .starter_pack
                        .as_ref()
                        .map(|pack| pack.pack.reactor_hp_modifier);
                    if let (Some(specialist), Some(pack)) = (specialist, pack) {
                        total_modifier += i64::from(specialist) + i64::from(pack);
                    } else {
                        all_observed = false;
                        break;
                    }
                }
                if all_observed && let Ok(starting_hp) = u32::try_from(base_hp + total_modifier) {
                    for &idx in indices {
                        let player = &mut self.session.players[idx];
                        player.starting_reactor_hp = Some(starting_hp);
                        player.reactor_hp = Some(starting_hp);
                        player.unadjusted_reactor_hp = None;
                    }
                }
            }
            return;
        }
        for player in &mut self.session.players {
            if let Some(hp) = player.unadjusted_reactor_hp
                && let Some(specialist) = player
                    .specialist_id
                    .as_ref()
                    .and_then(|id| patch.specialists.get(id))
                    .and_then(|entry| entry.reactor_hp_modifier)
                && let Some(starter_pack) = &player.starter_pack
                && let Ok(starting_hp) = u32::try_from(
                    hp + i64::from(specialist) + i64::from(starter_pack.pack.reactor_hp_modifier),
                )
            {
                player.starting_reactor_hp = Some(starting_hp);
                player.reactor_hp = Some(starting_hp);
                player.unadjusted_reactor_hp = None;
            }
        }
    }

    fn record_opening_supply(&mut self, player: &str, supply: &str) {
        if self.session.phase == LivePhase::Deploying
            && let Some(round) = self.session.round
            && let Some((_, player)) = player.rsplit_once("] id : [")
            && let Some((id, index)) = player.split_once("] _ ")
            && let (Ok(index), Ok(supply)) = (index.parse::<u32>(), supply.parse())
            && let Some((player, _)) = self
                .session
                .players
                .iter_mut()
                .zip(&self.player_indices)
                .find(|(player, player_index)| player.id == id && **player_index == index)
        {
            player.round_supply.entry(round).or_default().opening = Some(supply);
        }
    }

    fn record_remaining_supply(&mut self, message: FightSupply) {
        if matches!(
            self.session.phase,
            LivePhase::Deploying | LivePhase::Fighting
        ) && let Some(round) = self.session.round
            && message.player_supply.len() == self.session.players.len()
        {
            for (player, &index) in self.session.players.iter_mut().zip(&self.player_indices) {
                if let Some(&remaining) = message.player_supply.get(index as usize) {
                    player.round_supply.entry(round).or_default().remaining = Some(remaining);
                }
            }
        }
    }

    /// In-match index of the local player or the opponent in a 1v1.
    fn player_index(&self, local: bool) -> Option<u32> {
        let [first, second] = self.session.players.as_slice() else {
            return None;
        };
        let [first_index, second_index] = self.player_indices.as_slice() else {
            return None;
        };
        match (first.is_local, second.is_local) {
            (true, false) => Some(if local { *first_index } else { *second_index }),
            (false, true) => Some(if local { *second_index } else { *first_index }),
            (false, false) if self.session.is_spectating => {
                Some(if local { *first_index } else { *second_index })
            }
            _ => None,
        }
    }

    fn local_player_index(&self) -> Option<u32> {
        self.session
            .players
            .iter()
            .zip(&self.player_indices)
            .find(|(player, _)| player.is_local)
            .map(|(_, &index)| index)
    }

    fn is_other_player_index(&self, target: u32) -> bool {
        self.session
            .players
            .iter()
            .zip(&self.player_indices)
            .any(|(player, &index)| !player.is_local && index == target)
    }

    fn is_center_ai_index(&self, target: u32) -> bool {
        self.session.mode == Some(MatchMode::Ffa) && !self.player_indices.contains(&target)
    }

    fn deploy_round(&self) -> Option<u32> {
        (self.session.phase == LivePhase::Deploying).then(|| self.session.round.unwrap_or(1))
    }

    /// A live non-local operation from PushOperate.
    fn record_operation(&mut self, operation: Operation) {
        let Some(round) = self.deploy_round() else {
            return;
        };
        if self.is_other_player_index(operation.player_index) {
            self.boards
                .entry(operation.player_index)
                .or_default()
                .apply(&operation.data.board, round);
            self.sync_boards();
        } else if self.is_center_ai_index(operation.player_index) {
            self.center_board.apply(&operation.data.board, round);
            self.sync_boards();
        }
    }

    /// An operation the local client sent for its own player.
    fn record_sent_operation(&mut self, sender: u32, operation: Operation) {
        if let Some(round) = self.deploy_round()
            && sender == operation.player_index
            && self.local_player_index() == Some(sender)
        {
            self.boards
                .entry(sender)
                .or_default()
                .apply(&operation.data.board, round);
            self.sync_boards();
        }
    }

    fn record_player_status_batch(&mut self, batch: PlayerOpsBatch) {
        if let Some(draft) = &mut self.specialist_draft
            && self.session.phase == LivePhase::Starting
        {
            for selection in batch
                .data
                .iter()
                .filter_map(|data| data.select_advance_team.as_ref())
            {
                draft.select(batch.player_index, selection.index);
            }
        }
        if !matches!(
            self.session.phase,
            LivePhase::Deploying | LivePhase::Fighting
        ) {
            return;
        }
        let Some(round) = self.session.round else {
            return;
        };
        if self.is_other_player_index(batch.player_index) {
            // The batch is that player's authoritative operation list for this round.
            self.boards
                .entry(batch.player_index)
                .or_default()
                .replace_round(batch.data.iter().map(|data| &data.board), round);
            self.sync_boards();
        } else if self.is_center_ai_index(batch.player_index) {
            self.center_board
                .replace_round(batch.data.iter().map(|data| &data.board), round);
            self.sync_boards();
        }
    }

    fn sync_boards(&mut self) {
        for (player, &index) in self.session.players.iter_mut().zip(&self.player_indices) {
            if let Some(tracker) = self.boards.get_mut(&index) {
                if let Some(pack) = player.starter_pack.as_ref()
                    && tracker
                        .board()
                        .squads
                        .iter()
                        .any(|squad| squad.unit_id.is_none())
                {
                    tracker.set_starter_units(&pack.pack.units);
                }
                player.board = tracker.board().clone();
            } else {
                player.board = LiveBoard::default();
            }
        }
        self.session.center_board = self.center_board.board().clone();
        self.session.own_board = self
            .local_player_index()
            .or_else(|| self.player_index(true))
            .and_then(|index| self.boards.get(&index))
            .map(|tracker| tracker.board().clone())
            .unwrap_or_default();
        self.session.enemy_board = self
            .player_index(false)
            .and_then(|index| self.boards.get(&index))
            .map(|tracker| tracker.board().clone())
            .unwrap_or_default();
    }

    fn record_fight(&mut self, mut result: FightResult) {
        let Some(round) = self.session.round else {
            return;
        };
        if self.completed_round == Some(round)
            || result.reports.is_empty()
            || self.session.phase != LivePhase::Fighting
        {
            return;
        }
        self.completed_round = Some(round);
        if let [first, second] = self.session.players.as_mut_slice()
            && let [first_index, second_index] = self.player_indices.as_slice()
            && first_index != second_index
            && let (Some(first_report), Some(second_report)) = (
                result.reports.get(first_index),
                result.reports.get(second_index),
            )
        {
            for (player, damage) in [
                (first, second_report.base.score),
                (second, first_report.base.score),
            ] {
                player.reactor_hp = player.reactor_hp.map(|hp| hp.saturating_sub(damage));
                player.unadjusted_reactor_hp = player
                    .unadjusted_reactor_hp
                    .map(|hp| hp.saturating_sub(i64::from(damage)));
            }
        } else if self.session.mode == Some(MatchMode::TwoVsTwo)
            && self.session.players.len() == 4
            && self.player_indices.len() == 4
        {
            let mut team_scores: BTreeMap<u32, u32> = BTreeMap::new();
            for (player, &index) in self.session.players.iter().zip(&self.player_indices) {
                if let Some(team) = player.team {
                    let score = result
                        .reports
                        .get(&index)
                        .map_or(0, |report| report.base.score);
                    *team_scores.entry(team).or_insert(0) += score;
                }
            }
            if team_scores.len() == 2 {
                let mut teams = team_scores.into_iter();
                if let (Some((team_a, score_a)), Some((team_b, score_b))) =
                    (teams.next(), teams.next())
                {
                    for (target_team, total_damage) in [(team_a, score_b), (team_b, score_a)] {
                        for player in &mut self.session.players {
                            if player.team == Some(target_team) {
                                player.reactor_hp =
                                    player.reactor_hp.map(|hp| hp.saturating_sub(total_damage));
                                player.unadjusted_reactor_hp = player
                                    .unadjusted_reactor_hp
                                    .map(|hp| hp.saturating_sub(i64::from(total_damage)));
                            }
                        }
                    }
                }
            }
        }
        if let Some(local_index) = self.local_player_index()
            && let Some(control) = result
                .reports
                .remove(&local_index)
                .and_then(|report| report.control)
        {
            self.session.last_round_own_units =
                summarize_units(control.units.iter().map(|unit| (unit.id, unit.level)));
            let squads: Vec<LiveSquad> = control.units.into_iter().map(Into::into).collect();
            self.boards
                .entry(local_index)
                .or_default()
                .sync_from_report(&squads);
            self.session.own_round_boards.insert(round, squads);
            self.sync_boards();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tb_domain::live::LiveSquadSource;

    const MATCH_START: &str = r#"[{"info":{"BattleID":"match","Type":3},"playeres":[
        {"baseInfo":{"userid":"281474976700000001","name":"Player A","funScore":935},
         "unitsTechnology":{"2":{"passiveSkills":[{"id":702},{"id":3202}]}}},
        {"baseInfo":{"userid":"281474976700000002","name":"Player B"},
         "unitsTechnology":{"2":{"passiveSkills":[{"id":10802}],"equipSkin":{"2":{"id":105124}}}}}
    ]}]"#;

    const OPENING_STAGE: &str = r#"[{"state":1,"snap":{"info":{"BattleID":"match","Type":3,"EnableAdvanceTeam":true},"players":[
        {"baseInfo":{"userid":"281474976700000001"},"detail":{"reactorCore":4500}},
        {"baseInfo":{"userid":"281474976700000002","index":1},"detail":{"reactorCore":4500}}
    ]}}]"#;
    const ADVANCE_OVER: &str = "[C] recv message [-8] - [PushSelectAdvanceOver]";
    const ADVANCE_PREPARED: &str = "[C] match prepare over , start advance team process";
    const ROUND_ONE: &str = "[C] match enter deploy state . round : [1]";

    fn push_draft_draw(
        parser: &mut LiveLogParser,
        ratings: &mut MatchRatings,
        draw: &str,
        frame: &str,
    ) {
        for line in [
            draw,
            "UnityEngine.Logger:Log(LogType, Object)",
            "UnityEngine.Debug:Log(Object)",
            "GameRiver.GRRandom:ServerRand(Int32, Int32)",
            frame,
        ] {
            parser.push_line(line, ratings);
        }
    }

    /// Non-starter enemy squads as (unit, level, round).
    fn bought(parser: &LiveLogParser) -> Vec<(u32, u32, u32)> {
        parser
            .session()
            .enemy_board
            .squads
            .iter()
            .filter(|squad| squad.source != LiveSquadSource::Starter)
            .map(|squad| (squad.unit_id.unwrap_or_default(), squad.level, squad.round))
            .collect()
    }

    const DRAFT_FRAME: &str = "GameRiver.ReinforcementSystem:RandAdvance(List, List, Int32, Int32)";

    #[test]
    fn confirms_starter_packs_and_exact_hp_from_the_draft() {
        for (local_slot, first_pack) in [(2, Some(9891)), (3, None)] {
            let mut parser = LiveLogParser::default();
            let mut ratings = MatchRatings::new();
            for line in [
                "[C] game version : 2.1.0.3.2386",
                "[C] receive server id : 281474976700000001",
                MATCH_START,
                OPENING_STAGE,
            ] {
                parser.push_line(line, &mut ratings);
            }
            for (start, end, result) in [
                (1, 29, 23),
                (1, 16, 1),
                (2, 29, 24),
                (2, 16, 11),
                (3, 29, 11),
                (3, 16, 5),
                (4, 29, 25),
                (4, 28, 9),
                (4, 27, 19),
                (4, 16, 12),
                (1, 25, 19),
                (1, 12, 2),
                (2, 25, 17),
                (2, 12, 11),
                (3, 25, 24),
                (3, 12, 3),
                (4, 25, 19),
                (4, 12, 4),
            ] {
                push_draft_draw(
                    &mut parser,
                    &mut ratings,
                    &format!("range from {start} to {end} rst {result}"),
                    DRAFT_FRAME,
                );
            }
            parser.push_line(
                &format!(r#"[C] send message : [39] - player message : GameRiver.PAD_ChooseAdvanceTeam for player : 0 - {{"data":{{"SelectAdvanceteam":{{"index":{local_slot}}}}}}}"#),
                &mut ratings,
            );
            for line in [
                "[C] recv message [-7] - [PushPlayerStatus]",
                r#"[{"playerOps":[{"playerIndex":1,"data":[{"SelectAdvanceteam":{"index":2}}]}]}]"#,
                ADVANCE_OVER,
                ADVANCE_PREPARED,
                ROUND_ONE,
            ] {
                parser.push_line(line, &mut ratings);
            }
            let players = &parser.session().players;
            assert_eq!(
                players[0].starter_pack.as_ref().map(|pack| pack.id),
                first_pack
            );
            let enemy_pack = players[1].starter_pack.as_ref().unwrap();
            assert_eq!(enemy_pack.id, 9909);
            assert_eq!(enemy_pack.pack.units, [31, 31, 31, 24, 24]);
            assert_eq!(enemy_pack.pack.reactor_hp_modifier, 500);
            assert_eq!(players[1].starting_reactor_hp, Some(5300));
            let first_hp = first_pack.map(|_| 4200);
            assert_eq!(players[0].starting_reactor_hp, first_hp);
            assert_eq!(
                players[0].unadjusted_reactor_hp,
                first_pack.is_none().then_some(4500)
            );
            parser.push_line("[C] match enter fight state", &mut ratings);
            parser.push_line(
                r#"[C] send message : [514] - Protos.Fight.RequestFightResult / GameRiver.FightResultInfo - {"reports":{"0":{"base":{}},"1":{"base":{"score":100}}}}"#,
                &mut ratings,
            );
            assert_eq!(parser.session().players[0].starting_reactor_hp, first_hp);
            assert_eq!(
                parser.session().players[0].reactor_hp,
                first_hp.map(|hp| hp - 100)
            );
        }
    }

    #[test]
    fn records_local_board_and_opponent_context_by_round() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        for line in [
            "[C] receive server id : 281474976700000002",
            MATCH_START,
            r#"[{"state":1,"snap":{"info":{"BattleID":"match"},"players":[{"baseInfo":{"userid":"281474976700000001"},"detail":{"unitsTechnology":{"2":{"passiveSkills":[{"id":321}]}}}}]}}]"#,
            ROUND_ONE,
            "[C] [Player A] id : [281474976700000001] _ 0 round supply : 250",
            "[C] recv message [-5] - [PushOperate]",
            r#"[{"data":{"ReleaseCommanderSkill":{"skillIndex":1,"positions":[{"x":185,"y":-277}],"cardIndex":-1,"constructionIndex":-1}}}]"#,
            "[C] recv message [-7] - [PushPlayerStatus]",
            r#"[{"playerOps":[{"data":[{"ReleaseCommanderSkill":{"skillIndex":1,"positions":[{"x":185,"y":-277}],"cardIndex":-1,"constructionIndex":-1}}]}]}]"#,
            "[C] recv message [-8] - [PushEnterFightInfo]",
            r#"[{"playerSupply":[50,0]}]"#,
            "[C] match enter fight state",
            r#"[C] send message : [514] - Protos.Fight.RequestFightResult / GameRiver.FightResultInfo - {"reports":{"0":{"base":{}},"1":{"base":{},"control":{"units":[{"id":2,"level":3,"exp":281,"position":{"y":170},"buyCost":100,"direction":1}]}}}}"#,
            "[C] match enter deploy state . round : [2]",
        ] {
            parser.push_line(line, &mut ratings);
        }
        let session = parser.session();
        assert_eq!(session.players[0].equipped_techs[&2], [321]);
        assert_eq!(session.players[1].equipped_techs[&2], [10802]);
        assert_eq!(session.players[0].round_supply[&1].opening, Some(250));
        assert_eq!(session.players[0].round_supply[&1].remaining, Some(50));
        assert_eq!(session.players[1].round_supply[&1].remaining, Some(0));
        assert_eq!(
            session.enemy_board.commander_skills[&1],
            [tb_domain::live::LiveCommanderSkill {
                skill_index: 1,
                positions: vec![LivePosition { x: 185, y: -277 }],
                card_index: -1,
                construction_index: -1,
            }]
        );
        assert_eq!(
            session.own_round_boards[&1],
            [LiveSquad {
                unit_id: 2,
                level: 3,
                position: Some(LivePosition { x: 0, y: 170 }),
                buy_cost: 100,
                xp: 281,
                direction: 1,
                index: 0,
            }]
        );
        assert!(!session.own_round_boards.contains_key(&2));
    }

    fn push_specialist_draft(parser: &mut LiveLogParser, ratings: &mut MatchRatings) {
        push_draft_draw(
            parser,
            ratings,
            "range from 1 to 16 rst 7",
            "Other:Method()",
        );
        for (start, end, result) in [
            (1, 16, 16),
            (2, 16, 4),
            (3, 16, 7),
            (4, 28, 8),
            (4, 27, 24),
            (4, 16, 14),
            (1, 12, 1),
            (2, 12, 5),
            (3, 12, 3),
            (4, 12, 10),
        ] {
            push_draft_draw(
                parser,
                ratings,
                &format!("range from {start} to {end} rst {result}"),
                DRAFT_FRAME,
            );
        }
        parser.push_line(
            r#"[C] send message : [39] - player message : GameRiver.PAD_ChooseAdvanceTeam for player : 1 - {"playerIndex":1,"data":{"SelectAdvanceteam":{"index":2}}}"#,
            ratings,
        );
        parser.push_line("[C] recv message [-7] - [PushPlayerStatus]", ratings);
        parser.push_line(
            r#"[{"playerOps":[{"data":[{"SelectAdvanceteam":{}}]}]}]"#,
            ratings,
        );
    }

    #[test]
    fn reveals_both_selected_specialists_in_round_one_and_resets_the_draft() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        parser.push_line("[C] game version : 2.1.0.3.2386", &mut ratings);
        parser.push_line("[C] receive server id : 281474976700000002", &mut ratings);
        for _ in 0..2 {
            parser.push_line(MATCH_START, &mut ratings);
            parser.push_line(OPENING_STAGE, &mut ratings);
            push_specialist_draft(&mut parser, &mut ratings);
            for line in [ADVANCE_OVER, ADVANCE_PREPARED, ROUND_ONE] {
                assert!(
                    parser
                        .session()
                        .players
                        .iter()
                        .all(|p| p.specialist_id.is_none())
                );
                parser.push_line(line, &mut ratings);
            }
            let players = &parser.session().players;
            assert_eq!(players[0].specialist_id.as_deref(), Some("20039"));
            assert_eq!(players[1].specialist_id.as_deref(), Some("10011"));
            parser.push_line("[C] player quit match", &mut ratings);
            assert!(parser.session().players.is_empty());
        }
        parser.push_line(MATCH_START, &mut ratings);
        parser.push_line(ROUND_ONE, &mut ratings);
        assert!(
            parser
                .session()
                .players
                .iter()
                .all(|p| p.specialist_id.is_none())
        );
    }

    #[test]
    fn leaves_uncertain_specialists_unselected() {
        for case in [
            "older build",
            "disabled",
            "extra draw",
            "conflict",
            "still open",
        ] {
            let mut parser = LiveLogParser::default();
            let mut ratings = MatchRatings::new();
            let version = if case == "older build" {
                "2.1.0.2.2379"
            } else {
                "2.1.0.3.2386"
            };
            parser.push_line(&format!("[C] game version : {version}"), &mut ratings);
            parser.push_line("[C] receive server id : 281474976700000002", &mut ratings);
            parser.push_line(MATCH_START, &mut ratings);
            let stage = if case == "disabled" {
                OPENING_STAGE.replace("true", "false")
            } else {
                OPENING_STAGE.to_owned()
            };
            parser.push_line(&stage, &mut ratings);
            push_specialist_draft(&mut parser, &mut ratings);
            if case == "extra draw" {
                push_draft_draw(
                    &mut parser,
                    &mut ratings,
                    "range from 4 to 12 rst 4",
                    DRAFT_FRAME,
                );
            }
            if case == "conflict" {
                parser.push_line("[C] recv message [-7] - [PushPlayerStatus]", &mut ratings);
                parser.push_line(
                    r#"[{"playerOps":[{"data":[{"SelectAdvanceteam":{"index":1}}]}]}]"#,
                    &mut ratings,
                );
            }
            if case != "still open" {
                parser.push_line(ADVANCE_OVER, &mut ratings);
            }
            parser.push_line(ADVANCE_PREPARED, &mut ratings);
            parser.push_line(ROUND_ONE, &mut ratings);
            assert!(
                parser
                    .session()
                    .players
                    .iter()
                    .all(|p| p.specialist_id.is_none()),
                "{case}"
            );
        }
    }

    #[test]
    fn exposes_both_players_tech_loadouts() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        parser.push_line("[C] receive server id : 281474976700000002", &mut ratings);
        parser.push_line(MATCH_START, &mut ratings);
        let players = &parser.session().players;
        assert_eq!(
            players[0].equipped_techs,
            BTreeMap::from([(2, vec![702, 3202])])
        );
        assert_eq!(players[0].fun_mmr, Some(935));
        assert!(!players[0].is_local);
        assert_eq!(
            players[1].equipped_techs,
            BTreeMap::from([(2, vec![10802])])
        );
        assert!(players[1].is_local);
    }

    #[test]
    fn elite_specialist_in_2409_changes_purchases_but_not_starters() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        for line in [
            "[C] game version : 2.2.0.0.2409",
            "[C] receive server id : 281474976700000002",
            MATCH_START,
            OPENING_STAGE,
        ] {
            parser.push_line(line, &mut ratings);
        }
        for (i, result) in [11, 16, 4, 15, 9, 11, 10, 9].into_iter().enumerate() {
            let start = i % 4 + 1;
            let end = if i < 4 { 16 } else { 12 };
            push_draft_draw(
                &mut parser,
                &mut ratings,
                &format!("range from {start} to {end} rst {result}"),
                DRAFT_FRAME,
            );
        }
        for line in [
            r#"[C] send message : [39] - player message : GameRiver.PAD_ChooseAdvanceTeam for player : 1 - {"playerIndex":1,"data":{"SelectAdvanceteam":{}}}"#,
            "[C] recv message [-7] - [PushPlayerStatus]",
            r#"[{"playerOps":[{"data":[{"SelectAdvanceteam":{"index":2}}]}]}]"#,
            ADVANCE_OVER,
            ADVANCE_PREPARED,
            ROUND_ONE,
            r#"[C] send message : [47] - player message : GameRiver.PAD_BuyUnit for player : 1 - {"playerIndex":1,"data":{"BuyCard":{"cardId":2,"position":{"x":-30,"y":180}}}}"#,
        ] {
            parser.push_line(line, &mut ratings);
        }
        let session = parser.session();
        assert_eq!(session.players[0].specialist_id.as_deref(), Some("10014"));
        assert_eq!(session.players[1].specialist_id.as_deref(), Some("20032"));
        assert_eq!(session.own_board.squads[0].level, 1);
        assert_eq!(session.own_board.squads[5].level, 2);
    }

    #[test]
    fn rebuilds_the_local_board_from_sent_operations() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        for line in [
            "[C] receive server id : 281474976700000002",
            MATCH_START,
            ROUND_ONE,
            r#"[C] [22:01:41 2026/12/08 +01:00] send message : [47] - player message : GameRiver.PAD_BuyUnit for player : 1 - { "playerIndex": 1, "data": { "BuyCard": { "cardId": 10, "position": { "x": 35, "y": 160 } }, "time": 9 } }"#,
            "[C] [22:01:44 2026/12/08 +01:00] send message : [50] - player message : PAD_MoveUnit : ",
            "UID : 10 IDX:5 POS:(140, 205) R:True;",
            r#" for player : 1 - { "playerIndex": 1, "data": { "MoveMech": { "mechList": [ { "cardIndex": 5, "position": { "x": 140, "y": 205 }, "direction": 1 } ] }, "time": 13 } }"#,
            r#"[C] send message : [51] - player message : GameRiver.PAD_UpgradeTechnology for player : 1 - { "playerIndex": 1, "data": { "UpgradePassiveSkill": { "cardID": 10, "skillID": 10210 } } }"#,
            // Another player's index is ignored.
            r#"[C] send message : [52] - player message : GameRiver.PAD_BuyUnit for player : 0 - { "data": { "BuyCard": { "cardId": 9 } } }"#,
        ] {
            parser.push_line(line, &mut ratings);
        }
        let own = &parser.session().own_board;
        assert_eq!(own.squads.len(), 6);
        assert_eq!(own.squads[5].unit_id, Some(10));
        assert_eq!(
            own.squads[5].position,
            Some(LivePosition { x: 140, y: 205 })
        );
        assert_eq!(own.bought_techs[&10], [10210]);
        assert!(parser.session().enemy_board.is_empty());
    }

    #[test]
    fn tracks_signed_damage_from_the_pre_selection_reactor_snapshot() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        let opening_stage = r#"[{"state":1,"snap":{"info":{"BattleID":"match"},"players":[
            {"baseInfo":{"userid":"281474976700000001","index":0},"detail":{"reactorCore":4500}},
            {"baseInfo":{"userid":"281474976700000002","index":1},"detail":{"reactorCore":4500}}
        ]}}]"#;
        let fight = r#"[C] send message : [514] - Protos.Fight.RequestFightResult / GameRiver.FightResultInfo - {"reports":{"0":{"base":{"score":4600}},"1":{"base":{}}}}"#;
        let later_stage = r#"[{"state":2,"snap":{"info":{"BattleID":"match"},"players":[
            {"baseInfo":{"userid":"281474976700000001","index":0},"detail":{"reactorCore":3900}},
            {"baseInfo":{"userid":"281474976700000002","index":1},"detail":{"reactorCore":300}}
        ]}}]"#;

        parser.push_line(MATCH_START, &mut ratings);
        parser.push_line(opening_stage, &mut ratings);
        let players = &parser.session().players;
        assert_eq!(players[0].reactor_hp, None);
        assert_eq!(players[0].unadjusted_reactor_hp, Some(4500));
        assert_eq!(players[1].unadjusted_reactor_hp, Some(4500));

        parser.push_line("[C] match enter deploy state . round : [1]", &mut ratings);
        parser.push_line("[C] match enter fight state", &mut ratings);
        parser.push_line(fight, &mut ratings);
        parser.push_line(fight, &mut ratings);
        let players = &parser.session().players;
        assert_eq!(players[0].unadjusted_reactor_hp, Some(4500));
        assert_eq!(players[1].unadjusted_reactor_hp, Some(-100));

        parser.push_line(later_stage, &mut ratings);
        let players = &parser.session().players;
        assert_eq!(players[0].unadjusted_reactor_hp, None);
        assert_eq!(players[1].unadjusted_reactor_hp, None);
        assert_eq!(players[0].reactor_hp, Some(3900));
        assert_eq!(players[1].reactor_hp, Some(300));
    }

    #[test]
    fn updates_reactors_and_rosters_once_per_completed_round() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        let stage = r#"[{"snap":{"info":{"BattleID":"match"},"players":[
            {"baseInfo":{"userid":"281474976700000002","index":1},"detail":{"reactorCore":4400}},
            {"baseInfo":{"userid":"281474976700000001"},"detail":{"reactorCore":4500}}
        ]}}]"#;
        let buy = r#"[{"data":{"BuyCard":{"cardId":9},"time":1796679283}}]"#;
        let fight = r#"[C] send message : [514] - Protos.Fight.RequestFightResult / GameRiver.FightResultInfo - {"reports":{"0":{"base":{"score":100}},"1":{"base":{},"control":{"units":[{"id":2,"level":1},{"id":2,"level":1},{"id":24,"level":2}]}}}}"#;

        parser.push_line("[C] receive server id : 281474976700000002", &mut ratings);
        parser.push_line(MATCH_START, &mut ratings);
        assert_eq!(parser.session().players[0].reactor_hp, None);
        parser.push_line(stage, &mut ratings);
        assert_eq!(parser.session().players[0].reactor_hp, Some(4500));
        assert_eq!(parser.session().players[1].reactor_hp, Some(4400));
        parser.push_line("[C] match enter deploy state . round : [1]", &mut ratings);
        parser.push_line("[C] recv message [-1] - [PushOperate]", &mut ratings);
        parser.push_line(buy, &mut ratings);
        // Live monitoring updates enemy purchases immediately during deployment.
        assert_eq!(bought(&parser), [(9, 1, 1)]);
        parser.push_line("[C] match enter fight state", &mut ratings);
        parser.push_line(fight, &mut ratings);
        parser.push_line(fight, &mut ratings);
        assert_eq!(parser.session().players[0].reactor_hp, Some(4500));
        assert_eq!(parser.session().players[1].reactor_hp, Some(4300));
        assert_eq!(
            parser.session().last_round_own_units,
            [
                LiveUnitSummary {
                    unit_id: 2,
                    level: 1,
                    count: 2
                },
                LiveUnitSummary {
                    unit_id: 24,
                    level: 2,
                    count: 1
                },
            ]
        );
        assert_eq!(bought(&parser), [(9, 1, 1)]);
        // Round 2: Round 1 buys persist, new buys accumulate, and RollBack undoes only the current round.
        let buy_r2 = r#"[{"data":{"BuyCard":{"cardId":7},"time":1796679300}}]"#;
        let rollback = r#"[{"data":{"RollBack":{},"time":1796679305}}]"#;
        parser.push_line("[C] match enter deploy state . round : [2]", &mut ratings);
        parser.push_line("[C] recv message [-2] - [PushOperate]", &mut ratings);
        parser.push_line(buy_r2, &mut ratings);
        assert_eq!(bought(&parser).len(), 2);
        parser.push_line("[C] recv message [-3] - [PushOperate]", &mut ratings);
        parser.push_line(rollback, &mut ratings);
        assert_eq!(bought(&parser).len(), 1);
        // Rolling back an untracked operation keeps the earlier purchase.
        let mv = r#"[{"data":{"MoveCard":{"cardIndex":1},"time":1796679306}}]"#;
        parser.push_line("[C] recv message [-4] - [PushOperate]", &mut ratings);
        parser.push_line(buy_r2, &mut ratings);
        parser.push_line("[C] recv message [-5] - [PushOperate]", &mut ratings);
        parser.push_line(mv, &mut ratings);
        parser.push_line("[C] recv message [-6] - [PushOperate]", &mut ratings);
        parser.push_line(rollback, &mut ratings);
        assert_eq!(bought(&parser).len(), 2);
        parser.push_line("[C] recv message [-7] - [PushOperate]", &mut ratings);
        parser.push_line(rollback, &mut ratings);
        assert_eq!(bought(&parser).len(), 1);
        parser.push_line("[C] match enter fight state", &mut ratings);
        parser.push_line(fight, &mut ratings);
        assert_eq!(parser.session().players[1].reactor_hp, Some(4200));
        assert_eq!(bought(&parser), [(9, 1, 1)]);
        let last_roster = parser.session().last_round_own_units.clone();

        // Missing control data preserves the last roster. An empty roster clears it.
        parser.push_line("[C] match enter deploy state . round : [3]", &mut ratings);
        parser.push_line("[C] match enter fight state", &mut ratings);
        parser.push_line(
            r#"[C] send message : [514] - Protos.Fight.RequestFightResult / GameRiver.FightResultInfo - {"reports":{"0":{"base":{}},"1":{"base":{}}}}"#,
            &mut ratings,
        );
        assert_eq!(parser.session().last_round_own_units, last_roster);
        parser.push_line("[C] match enter deploy state . round : [4]", &mut ratings);
        parser.push_line("[C] match enter fight state", &mut ratings);
        parser.push_line(
            r#"[C] send message : [514] - Protos.Fight.RequestFightResult / GameRiver.FightResultInfo - {"reports":{"0":{"base":{}},"1":{"base":{},"control":{"units":[]}}}}"#,
            &mut ratings,
        );
        assert!(parser.session().last_round_own_units.is_empty());
    }

    #[test]
    fn records_ranked_and_fun_ratings_per_player() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        parser.push_line(r#"[{"info":{"BattleID":"mixed","Type":3},"playeres":[{"baseInfo":{"userid":"281474976700000001","eloScore":1050,"funScore":935}},{"baseInfo":{"userid":"281474976700000002","eloScore":770,"funScore":1041,"isFun":true}}]}]"#, &mut ratings);
        assert_eq!(
            ratings["mixed"]["281474976700000001"],
            PlayerRating {
                mmr: 1050,
                is_ranked: true,
                mmr_delta: None,
            }
        );
        assert_eq!(
            ratings["mixed"]["281474976700000002"],
            PlayerRating {
                mmr: 1041,
                is_ranked: false,
                mmr_delta: None,
            }
        );
        parser.push_line(r#"[{"info":{"BattleID":"teams"},"playeres":[{"baseInfo":{"userid":"281474976700000001","team":1,"eloScore":800,"eloScore2v2":1200}},{"baseInfo":{"userid":"281474976700000002","team":1,"eloScore":770,"funScore":950,"funScore2v2":1041,"isFun":true}},{"baseInfo":{"userid":"281474976700000003","team":2,"eloScore":810,"eloScore2v2":0}},{"baseInfo":{"userid":"281474976700000004","team":2,"eloScore":820}}]}]"#, &mut ratings);
        assert_eq!(
            ratings["teams"]["281474976700000001"],
            PlayerRating {
                mmr: 1200,
                is_ranked: true,
                mmr_delta: None,
            }
        );
        assert_eq!(
            ratings["teams"]["281474976700000002"],
            PlayerRating {
                mmr: 1041,
                is_ranked: false,
                mmr_delta: None,
            }
        );
        assert_eq!(
            ratings["teams"]["281474976700000003"],
            PlayerRating {
                mmr: 810,
                is_ranked: true,
                mmr_delta: None,
            }
        );
        assert_eq!(
            ratings["teams"]["281474976700000004"],
            PlayerRating {
                mmr: 820,
                is_ranked: true,
                mmr_delta: None,
            }
        );
    }

    #[test]
    fn follows_build_2379_match_markers() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        let start = r#"[{"info":{"BattleID":"20260101--00000001","Type":3},"playeres":[{"baseInfo":{"userid":"281474976700000001","name":"Player A","eloScore":1420}},{"baseInfo":{"userid":"281474976700000002","name":"Player B [x]","eloScore":1530}}],"state":1}] trailing text"#;
        parser.push_line("[C] receive server id : 281474976700000001", &mut ratings);
        parser.push_line(start, &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Starting);
        assert_eq!(parser.session().opponent.as_deref(), Some("Player B [x]"));
        assert_eq!(
            ratings["20260101--00000001"]["281474976700000002"],
            PlayerRating {
                mmr: 1530,
                is_ranked: true,
                mmr_delta: None,
            }
        );
        parser.push_line("[Discord] UpdateRichPresence: Battle1V1 0/0", &mut ratings);
        assert_eq!(parser.session().mode, Some(MatchMode::OneVsOne));
        parser.push_line("[C] match enter deploy state . round : [2]", &mut ratings);
        parser.push_line(start, &mut ratings);
        parser.push_line(
            "[C] match enter deploy state . round : [invalid]",
            &mut ratings,
        );
        assert_eq!(parser.session().round, Some(2));
        assert_eq!(parser.session().phase, LivePhase::Deploying);
        parser.push_line("[C] match enter fight state", &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Fighting);
        parser.push_line("[C] match enter match over state", &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Finished);
        parser.push_line("[C] player quit match", &mut ratings);
        assert_eq!(parser.session(), &LiveSession::default());
    }

    #[test]
    fn ignores_malformed_payloads_and_invalid_or_bot_ratings() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        parser.push_line(r#"[{"info":{"BattleID":"a"},"playeres":"#, &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Idle);
        parser.push_line(r#"[{"info":{"BattleID":"b"},"playeres":[{"baseInfo":{"userid":"1","eloScore":800}},{"baseInfo":{"userid":"281474976700000001","eloScore":2147483648}}]}]"#, &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Starting);
        assert_eq!(parser.session().opponent, None);
        assert!(ratings.is_empty());
    }

    #[test]
    fn tracks_two_vs_two_boards_teams_hp_and_supply_by_player_index() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        let start = r#"[{"info":{"BattleID":"2v2-match","Type":3,"SubType":1},"playeres":[
            {"baseInfo":{"userid":"281474976700000004","name":"Player D","team":2,"index":3,"eloScore2v2":1300}},
            {"baseInfo":{"userid":"281474976700000001","name":"Player A","team":1,"eloScore2v2":1200}},
            {"baseInfo":{"userid":"281474976700000003","name":"Player C","team":2,"index":2,"eloScore2v2":1250}},
            {"baseInfo":{"userid":"281474976700000002","name":"Player B","team":1,"index":1,"eloScore2v2":1180}}
        ]}]"#;
        let stage = r#"[{"state":1,"snap":{"info":{"BattleID":"2v2-match","Type":3,"SubType":1},"players":[
            {"baseInfo":{"userid":"281474976700000004","team":2,"index":3},"detail":{"reactorCore":3000}},
            {"baseInfo":{"userid":"281474976700000001","team":1},"detail":{"reactorCore":3000}},
            {"baseInfo":{"userid":"281474976700000003","team":2,"index":2},"detail":{"reactorCore":3000}},
            {"baseInfo":{"userid":"281474976700000002","team":1,"index":1},"detail":{"reactorCore":3000}}
        ]}}]"#;

        for line in [
            "[C] receive server id : 281474976700000003",
            start,
            stage,
            ROUND_ONE,
            "[C] [Player A] id : [281474976700000001] _ 0 round supply : 400",
            "[C] [Player B] id : [281474976700000002] _ 1 round supply : 250",
            "[C] [Player C] id : [281474976700000003] _ 2 round supply : 200",
            "[C] [Player D] id : [281474976700000004] _ 3 round supply : 200",
            // Local player (seat 2) buys unit 10.
            r#"[C] send message : [47] - player message : GameRiver.PAD_BuyUnit for player : 2 - {"playerIndex":2,"data":{"BuyCard":{"cardId":10,"position":{"x":30,"y":120}}}}"#,
            // Teammate (seat 3) buys unit 9, rolls back, then buys unit 11.
            "[C] recv message [-1] - [PushOperate]",
            r#"[{"playerIndex":3,"data":{"BuyCard":{"cardId":9}}}]"#,
            "[C] recv message [-2] - [PushOperate]",
            r#"[{"playerIndex":3,"data":{"RollBack":{}}}]"#,
            "[C] recv message [-3] - [PushOperate]",
            r#"[{"playerIndex":3,"data":{"BuyCard":{"cardId":11}}}]"#,
            // Enemy 0 (omitted playerIndex -> 0) buys unit 7; Enemy 1 (seat 1) buys unit 8 via PushPlayerStatus.
            "[C] recv message [-4] - [PushOperate]",
            r#"[{"data":{"BuyCard":{"cardId":7}}}]"#,
            "[C] recv message [-5] - [PushPlayerStatus]",
            r#"[{"playerOps":[{"playerIndex":1,"data":[{"BuyCard":{"cardId":8}}]}]}]"#,
            "[C] recv message [-8] - [PushEnterFightInfo]",
            r#"[{"playerSupply":[50,100,0,50]}]"#,
            "[C] match enter fight state",
            r#"[C] send message : [514] - Protos.Fight.RequestFightResult / GameRiver.FightResultInfo - {"reports":{"0":{"base":{"score":560}},"1":{"base":{"score":200}},"2":{"base":{},"control":{"units":[{"id":10,"level":1,"position":{"x":30,"y":120},"index":5}]}},"3":{"base":{}}}}"#,
        ] {
            parser.push_line(line, &mut ratings);
        }

        let session = parser.session();
        assert_eq!(session.mode, Some(MatchMode::TwoVsTwo));
        assert!(session.enemy_board.is_empty());
        assert!(session.center_board.is_empty());
        let by_seat = |seat: u32| {
            session
                .players
                .iter()
                .find(|player| player.seat == Some(seat))
                .expect("player by seat")
        };
        assert_eq!(by_seat(0).team, Some(1));
        assert_eq!(by_seat(1).team, Some(1));
        assert_eq!(by_seat(2).team, Some(2));
        assert_eq!(by_seat(3).team, Some(2));
        assert!(by_seat(2).is_local);

        // Four independent boards without mixing.
        assert_eq!(by_seat(0).board.squads[5].unit_id, Some(7));
        assert_eq!(by_seat(1).board.squads[5].unit_id, Some(8));
        assert_eq!(by_seat(2).board.squads[5].unit_id, Some(10));
        assert_eq!(by_seat(3).board.squads.len(), 6);
        assert_eq!(by_seat(3).board.squads[5].unit_id, Some(11));
        assert_eq!(session.own_board, by_seat(2).board);

        // Per-player supply indexed by real seat.
        assert_eq!(by_seat(0).round_supply[&1].opening, Some(400));
        assert_eq!(by_seat(0).round_supply[&1].remaining, Some(50));
        assert_eq!(by_seat(1).round_supply[&1].remaining, Some(100));
        assert_eq!(by_seat(2).round_supply[&1].remaining, Some(0));
        assert_eq!(by_seat(3).round_supply[&1].remaining, Some(50));

        // Team 1 dealt 560 + 200 = 760 total damage to Team 2's shared 6000 HP pool.
        // Without observed specialist modifiers, both teammates share unadjusted estimated HP.
        assert_eq!(by_seat(0).reactor_hp, None);
        assert_eq!(by_seat(1).reactor_hp, None);
        assert_eq!(by_seat(0).unadjusted_reactor_hp, Some(6000));
        assert_eq!(by_seat(1).unadjusted_reactor_hp, Some(6000));
        assert_eq!(by_seat(2).reactor_hp, None);
        assert_eq!(by_seat(3).reactor_hp, None);
        assert_eq!(by_seat(2).unadjusted_reactor_hp, Some(5240));
        assert_eq!(by_seat(3).unadjusted_reactor_hp, Some(5240));
    }

    #[test]
    fn aggregates_two_vs_two_starting_cores_once_and_subtracts_full_damage_from_shared_pool() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        let start = r#"[{"info":{"BattleID":"2v2-hp","Type":3,"SubType":1},"playeres":[
            {"baseInfo":{"userid":"281474976700000001","name":"A","team":1,"index":0}},
            {"baseInfo":{"userid":"281474976700000002","name":"B","team":1,"index":1}},
            {"baseInfo":{"userid":"281474976700000003","name":"C","team":2,"index":2}},
            {"baseInfo":{"userid":"281474976700000004","name":"D","team":2,"index":3}}
        ]}]"#;
        let opening_stage = r#"[{"state":1,"snap":{"info":{"BattleID":"2v2-hp","Type":3,"SubType":1},"players":[
            {"baseInfo":{"userid":"281474976700000001","team":1,"index":0},"detail":{"reactorCore":3000}},
            {"baseInfo":{"userid":"281474976700000002","team":1,"index":1},"detail":{"reactorCore":3000}},
            {"baseInfo":{"userid":"281474976700000003","team":2,"index":2},"detail":{"reactorCore":3000}},
            {"baseInfo":{"userid":"281474976700000004","team":2,"index":3},"detail":{"reactorCore":3000}}
        ]}}]"#;

        for line in [
            "[C] receive server id : 281474976700000001",
            start,
            opening_stage,
            // Repeated opening stage snapshot must not double-aggregate.
            opening_stage,
        ] {
            parser.push_line(line, &mut ratings);
        }
        for player in &parser.session().players {
            assert_eq!(player.reactor_hp, None);
            assert_eq!(player.unadjusted_reactor_hp, Some(6000));
        }

        // Simulate confirmed post-specialist shared HP (e.g. 6000 + 700 = 6700) on Team 2.
        for player in &mut parser.session.players {
            if player.team == Some(2) {
                player.starting_reactor_hp = Some(6700);
                player.reactor_hp = Some(6700);
                player.unadjusted_reactor_hp = None;
            }
        }

        for line in [
            ROUND_ONE,
            "[C] match enter fight state",
            r#"[C] send message : [514] - Protos.Fight.RequestFightResult / GameRiver.FightResultInfo - {"reports":{"0":{"base":{"score":560}},"1":{"base":{}},"2":{"base":{}},"3":{"base":{}}}}"#,
        ] {
            parser.push_line(line, &mut ratings);
        }

        let players = &parser.session().players;
        assert_eq!(players[0].unadjusted_reactor_hp, Some(6000));
        assert_eq!(players[1].unadjusted_reactor_hp, Some(6000));
        assert_eq!(players[2].reactor_hp, Some(6140));
        assert_eq!(players[3].reactor_hp, Some(6140));
    }

    #[test]
    fn detects_ffa_and_tracks_four_boards_plus_center_ai() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        let start = r#"[{"info":{"BattleID":"ffa-match","Type":3},"playeres":[
            {"baseInfo":{"userid":"281474976700000001","name":"Player A","team":1}},
            {"baseInfo":{"userid":"281474976700000002","name":"Player B","team":2,"index":1}},
            {"baseInfo":{"userid":"281474976700000003","name":"Player C","team":3,"index":2}},
            {"baseInfo":{"userid":"281474976700000004","name":"Player D","team":4,"index":3}}
        ]}]"#;

        for line in [
            "[C] receive server id : 281474976700000001",
            start,
            ROUND_ONE,
            r#"[C] send message : [47] - player message : GameRiver.PAD_BuyUnit for player : 0 - {"data":{"BuyCard":{"cardId":10}}}"#,
            "[C] recv message [-1] - [PushOperate]",
            r#"[{"playerIndex":1,"data":{"BuyCard":{"cardId":11}}},{"playerIndex":2,"data":{"BuyCard":{"cardId":12}}},{"playerIndex":3,"data":{"BuyCard":{"cardId":13}}},{"playerIndex":4,"data":{"BuyCard":{"cardId":24}}}]"#,
        ] {
            parser.push_line(line, &mut ratings);
        }

        let session = parser.session();
        assert_eq!(session.mode, Some(MatchMode::Ffa));
        assert!(session.enemy_board.is_empty());
        assert_eq!(session.players[0].board.squads[5].unit_id, Some(10));
        assert_eq!(session.players[1].board.squads[5].unit_id, Some(11));
        assert_eq!(session.players[2].board.squads[5].unit_id, Some(12));
        assert_eq!(session.players[3].board.squads[5].unit_id, Some(13));
        assert_eq!(session.center_board.squads[5].unit_id, Some(24));
    }

    #[test]
    fn parses_spectated_mid_match_stage_and_operations() {
        let mut parser = LiveLogParser::default();
        let mut ratings = MatchRatings::default();
        let lines = [
            "[C] receive server id : 281474976700000099",
            "[C] [13:31:33 2026/12/16 +01:00] recv message [604] - [ResponseStageInfo]",
            r#"[{"snap":{"info":{"BattleID":"20261216--spectate1","Type":3,"EnableAdvanceTeam":true},"curRound":7,"players":[{"baseInfo":{"userid":"281474976700000001","name":"Alpha","team":1,"eloScore":2200},"detail":{"reactorCore":3700,"roundSupply":1100,"units":{"0":{"id":2,"level":2,"position":{"x":-160,"y":-170},"index":0,"buyCost":100}}}},{"baseInfo":{"userid":"281474976700000002","name":"Beta","team":2,"index":1,"eloScore":2150},"detail":{"reactorCore":3100,"roundSupply":1100,"units":{"0":{"id":7,"level":1,"position":{"x":160,"y":170},"index":0,"buyCost":200}}}}]},"state":3}]"#,
            "[Discord] UpdateRichPresence: MultiBattleWatch 0/0",
            "[C] match enter deploy state . round : [8]",
            "[C] [13:32:35 2026/12/16 +01:00] recv message [-245] - [PushOperate]",
            r#"[{"playerIndex":0,"data":{"BuyCard":{"cardId":10,"position":{"x":5,"y":-150}}}}]"#,
            "[C] [13:32:36 2026/12/16 +01:00] recv message [-246] - [PushOperate]",
            r#"[{"playerIndex":1,"data":{"BuyCard":{"cardId":20,"position":{"x":-25,"y":160}}}}]"#,
        ];
        for line in lines {
            parser.push_line(line, &mut ratings);
        }

        let session = parser.session();
        assert!(session.is_spectating);
        assert_eq!(session.battle_id.as_deref(), Some("20261216--spectate1"));
        assert_eq!(session.mode, Some(MatchMode::OneVsOne));
        assert_eq!(session.phase, LivePhase::Deploying);
        assert_eq!(session.round, Some(8));
        assert_eq!(session.players.len(), 2);
        assert!(!session.players[0].is_local);
        assert!(!session.players[1].is_local);
        assert_eq!(session.players[0].reactor_hp, Some(3700));
        assert_eq!(session.players[1].reactor_hp, Some(3100));
        assert_eq!(session.own_board.squads[0].unit_id, Some(2));
        assert_eq!(session.own_board.squads[5].unit_id, Some(10));
        assert_eq!(session.enemy_board.squads[0].unit_id, Some(7));
        assert_eq!(session.enemy_board.squads[5].unit_id, Some(20));

        parser.push_line("[C] match enter match over state", &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Finished);

        parser.push_line("[C] clear match data", &mut ratings);
        assert_eq!(parser.session().phase, LivePhase::Idle);
    }
}

/// Checks the rebuilt boards against real logs and, when present, the replays of the same
/// battles. Run with `TB_PLAYER_LOGS=/path/Player-prev.log:/path/Player.log
/// TB_REPLAY_DIR=/path/Replay cargo test -p tb-ingest real_logs -- --ignored --nocapture`.
#[cfg(test)]
mod real_logs {
    use super::*;
    use tb_domain::MatchSnapshot;

    fn replay(dir: &std::path::Path, battle: &str) -> Option<MatchSnapshot> {
        let entry = std::fs::read_dir(dir).ok()?.flatten().find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains(&format!("_{battle}_"))
        })?;
        let bytes = std::fs::read(entry.path()).ok()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        tb_grbr::parse_replay(&bytes, &name, Some(PatchData::bundled())).ok()
    }

    /// Count equal items in two multisets.
    fn overlap<T: Ord + Clone>(mut a: Vec<T>, mut b: Vec<T>) -> usize {
        a.sort();
        b.sort();
        let (mut i, mut j, mut same) = (0, 0, 0);
        while i < a.len() && j < b.len() {
            match a[i].cmp(&b[j]) {
                std::cmp::Ordering::Less => i += 1,
                std::cmp::Ordering::Greater => j += 1,
                std::cmp::Ordering::Equal => (same, i, j) = (same + 1, i + 1, j + 1),
            }
        }
        same
    }

    #[test]
    #[ignore = "needs local Player.log files"]
    fn rebuilt_boards_match_fight_reports_and_replays() {
        let Ok(paths) = std::env::var("TB_PLAYER_LOGS") else {
            return;
        };
        let replay_dir = std::env::var_os("TB_REPLAY_DIR").map(std::path::PathBuf::from);
        let (mut rounds, mut exact, mut squads, mut matched) = (0, 0, 0, 0);
        let (mut enemy_squads, mut enemy_units, mut enemy_positions) = (0, 0, 0);
        for path in std::env::split_paths(&paths) {
            let text = std::fs::read(&path).expect("readable log");
            let text = String::from_utf8_lossy(&text);
            let mut parser = LiveLogParser::default();
            let mut ratings = MatchRatings::new();
            let mut snapshot: Option<MatchSnapshot> = None;
            for line in text.lines() {
                let before = (
                    parser.session().battle_id.clone(),
                    parser.session().own_round_boards.len(),
                );
                let own_before = parser.session().own_board.clone();
                parser.push_line(line, &mut ratings);
                let session = parser.session();
                if session.battle_id != before.0 {
                    snapshot = replay_dir
                        .as_deref()
                        .zip(session.battle_id.as_deref())
                        .and_then(|(dir, battle)| replay(dir, battle));
                }
                if session.own_round_boards.len() == before.1 || before.0 != session.battle_id {
                    continue;
                }
                let Some((&round, report)) = session.own_round_boards.last_key_value() else {
                    continue;
                };
                if let Some(snapshot) = &snapshot
                    && let Some(enemy) = session.players.iter().find(|player| !player.is_local)
                    && let Some(state) = snapshot
                        .rounds
                        .iter()
                        .find(|r| r.round_number == round)
                        .and_then(|r| r.players.get(&enemy.id))
                {
                    let rebuilt: Vec<_> = session.enemy_board.known_squads().collect();
                    enemy_squads += state.units.len();
                    enemy_units += overlap(
                        rebuilt
                            .iter()
                            .map(|(squad, unit)| (*unit, squad.level))
                            .collect(),
                        state
                            .units
                            .iter()
                            .filter_map(|u| Some((u.unit_id.parse().ok()?, u32::from(u.level))))
                            .collect(),
                    );
                    enemy_positions += overlap(
                        rebuilt
                            .iter()
                            .filter_map(|(squad, unit)| {
                                let at = squad.position?;
                                Some((*unit, at.x, at.y))
                            })
                            .collect(),
                        state
                            .units
                            .iter()
                            .filter_map(|u| {
                                Some((
                                    u.unit_id.parse().ok()?,
                                    u.x.round() as i32,
                                    u.y.round() as i32,
                                ))
                            })
                            .collect(),
                    );
                }
                if own_before.squads.is_empty() {
                    continue;
                }
                rounds += 1;
                let mut all = true;
                for unit in report {
                    squads += 1;
                    let rebuilt = own_before.squads.get(unit.index as usize);
                    let same = rebuilt.is_some_and(|squad| {
                        squad.unit_id == Some(unit.unit_id) && squad.level == unit.level
                    });
                    matched += usize::from(same);
                    all &= same;
                }
                exact += usize::from(all);
            }
        }
        eprintln!(
            "own rounds exact {exact}/{rounds}, squads {matched}/{squads}; enemy replay squads: \
             unit and level {enemy_units}/{enemy_squads}, position {enemy_positions}/{enemy_squads}"
        );
        assert!(rounds > 0 && matched * 10 >= squads * 9);
    }
}
