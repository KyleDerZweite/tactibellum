//! Match markers observed in build 2386's Unity Player.log.

use std::collections::BTreeMap;

use serde::Deserialize;
use tb_domain::live::{
    LiveCommanderSkill, LivePhase, LivePlayerInfo, LivePosition, LiveSession, LiveSquad,
    LiveUnitSummary, MatchRatings, PlayerRating,
};
use tb_domain::{MatchMode, PatchData};

mod specialist_draft;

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
    verified_draft_build: bool,
    specialist_draft: Option<SpecialistDraft>,
    enemy_purchases: Vec<CardPurchase>,
    enemy_round_ops: Vec<EnemyRoundOp>,
}

#[derive(Debug)]
enum EnemyRoundOp {
    Buy,
    Upgrade(usize),
    CommanderSkill(u32),
    /// An operation such as a move that this parser does not track but RollBack can undo.
    Other,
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
            (first != 0 && first == second && second != third && third == fourth)
                .then_some(MatchMode::TwoVsTwo)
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
}

#[derive(Deserialize)]
struct StagePlayer {
    #[serde(rename = "baseInfo")]
    base_info: StagePlayerKey,
    detail: StagePlayerDetail,
}

#[derive(Deserialize)]
struct StagePlayerKey {
    userid: String,
    #[serde(default)]
    index: u32,
}

#[derive(Deserialize)]
struct StagePlayerDetail {
    #[serde(rename = "reactorCore")]
    reactor_core: Option<u32>,
    #[serde(rename = "unitsTechnology")]
    units_technology: Option<BTreeMap<u32, UnitTechnology>>,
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
    #[serde(rename = "BuyCard")]
    buy_card: Option<CardPurchase>,
    #[serde(rename = "UpgradeCard")]
    upgrade_card: Option<CardUpgrade>,
    #[serde(rename = "RollBack")]
    roll_back: Option<serde_json::Value>,
    #[serde(rename = "SelectAdvanceteam")]
    select_advance_team: Option<AdvanceSelection>,
    #[serde(rename = "ReleaseCommanderSkill")]
    release_commander_skill: Option<CommanderSkill>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct CommanderSkill {
    skill_index: u32,
    positions: Vec<LivePosition>,
    card_index: i32,
    construction_index: i32,
}

#[derive(Deserialize)]
struct AdvanceSelection {
    #[serde(default)]
    index: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CardPurchase {
    card_id: u32,
    card_index: Option<u32>,
    #[serde(skip)]
    upgrades: u32,
    #[serde(skip)]
    round: u32,
}

#[derive(Deserialize)]
struct CardUpgrade {
    #[serde(rename = "cardIndex", default)]
    card_index: u32,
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
            self.verified_draft_build = version == "2.1.0.3.2386";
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
                self.update_stage(stage);
            }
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
                }
                if self.session.round != Some(round) {
                    self.enemy_round_ops.clear();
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
        } else if line == "[C] player quit match" {
            self.reset_match();
        } else if line.starts_with("[Discord] UpdateRichPresence: Battle1V1 ")
            && self.session.phase != LivePhase::Idle
        {
            self.session.mode = Some(MatchMode::OneVsOne);
        }
    }

    fn reset_match(&mut self) {
        *self = Self {
            account: self.account.take(),
            verified_draft_build: self.verified_draft_build,
            ..Self::default()
        };
    }

    fn start(&mut self, message: MatchStart, ratings: &mut MatchRatings) {
        let mode = match_mode(&message.info, &message.playeres);
        let battle = message.info.battle_id;
        if battle.is_empty() || message.playeres.is_empty() {
            return;
        }
        let player_indices = message
            .playeres
            .iter()
            .zip(0..)
            .map(|(player, position)| player.base_info.index.unwrap_or(position))
            .collect();
        let players: Vec<_> = message
            .playeres
            .into_iter()
            .map(|participant| {
                let player = participant.base_info;
                LivePlayerInfo {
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

    fn update_stage(&mut self, stage: StageInfo) {
        let snapshot = stage.snap;
        if self.battle.as_ref() != Some(&snapshot.info.battle_id) {
            return;
        }
        let before_selection =
            stage.state == Some(1) && self.session.mode == Some(MatchMode::OneVsOne);
        if self.verified_draft_build
            && before_selection
            && self.session.phase == LivePhase::Starting
        {
            let valid_draft = snapshot.info.enable_advance_team
                && snapshot.info.battle_type == Some(3)
                && matches!(snapshot.players.as_slice(), [first, second]
                if matches!((first.base_info.index, second.base_info.index), (0, 1) | (1, 0))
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
        for stage_player in snapshot.players {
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
                if let Some(hp) = stage_player.detail.reactor_core
                    && (!before_selection || self.session.phase == LivePhase::Starting)
                {
                    player.reactor_hp = (!before_selection).then_some(hp);
                    player.unadjusted_reactor_hp = before_selection.then_some(i64::from(hp));
                }
                *index = stage_player.base_info.index;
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
            if let Some(hp) = player.unadjusted_reactor_hp
                && let Some(specialist) = player
                    .specialist_id
                    .as_ref()
                    .and_then(|id| PatchData::bundled().specialists.get(id))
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

    fn enemy_index(&self) -> Option<u32> {
        let [first, second] = self.session.players.as_slice() else {
            return None;
        };
        let [first_index, second_index] = self.player_indices.as_slice() else {
            return None;
        };
        match (first.is_local, second.is_local) {
            (true, false) => Some(*second_index),
            (false, true) => Some(*first_index),
            _ => None,
        }
    }

    fn apply_enemy_op(&mut self, data: OperationData, round: u32) {
        if data.roll_back.is_some() {
            if let Some(last_op) = self.enemy_round_ops.pop() {
                self.undo_enemy_op(last_op);
                self.sync_enemy_units();
            }
            return;
        }
        if let Some(skill) = data.release_commander_skill {
            self.session
                .enemy_round_commander_skills
                .entry(round)
                .or_default()
                .push(LiveCommanderSkill {
                    skill_index: skill.skill_index,
                    positions: skill.positions,
                    card_index: skill.card_index,
                    construction_index: skill.construction_index,
                });
            self.enemy_round_ops
                .push(EnemyRoundOp::CommanderSkill(round));
        } else if let Some(mut purchase) = data.buy_card {
            purchase.round = round;
            self.enemy_purchases.push(purchase);
            self.enemy_round_ops.push(EnemyRoundOp::Buy);
            self.sync_enemy_units();
        } else if let Some(upgrade) = data.upgrade_card
            && let Some(pos) = self
                .enemy_purchases
                .iter()
                .position(|purchase| purchase.card_index == Some(upgrade.card_index))
        {
            self.enemy_purchases[pos].upgrades += 1;
            self.enemy_round_ops.push(EnemyRoundOp::Upgrade(pos));
            self.sync_enemy_units();
        } else {
            self.enemy_round_ops.push(EnemyRoundOp::Other);
        }
    }

    fn undo_enemy_op(&mut self, op: EnemyRoundOp) {
        match op {
            EnemyRoundOp::Buy => {
                self.enemy_purchases.pop();
            }
            EnemyRoundOp::Upgrade(pos) => {
                if let Some(purchase) = self.enemy_purchases.get_mut(pos) {
                    purchase.upgrades = purchase.upgrades.saturating_sub(1);
                }
            }
            EnemyRoundOp::CommanderSkill(round) => {
                if let Some(skills) = self.session.enemy_round_commander_skills.get_mut(&round) {
                    skills.pop();
                    if skills.is_empty() {
                        self.session.enemy_round_commander_skills.remove(&round);
                    }
                }
            }
            EnemyRoundOp::Other => {}
        }
    }

    fn record_operation(&mut self, operation: Operation) {
        let Some(enemy_index) = self.enemy_index() else {
            return;
        };
        if self.session.phase != LivePhase::Deploying || operation.player_index != enemy_index {
            return;
        }
        let round = self.session.round.unwrap_or(1);
        self.apply_enemy_op(operation.data, round);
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
        let Some(enemy_index) = self.enemy_index() else {
            return;
        };
        if batch.player_index != enemy_index
            || !matches!(
                self.session.phase,
                LivePhase::Deploying | LivePhase::Fighting
            )
        {
            return;
        }
        let Some(round) = self.session.round else {
            return;
        };
        // Reconcile the current round with the authoritative batch from PushPlayerStatus.
        self.session.enemy_round_commander_skills.remove(&round);
        while let Some(op) = self.enemy_round_ops.pop() {
            self.undo_enemy_op(op);
        }
        for data in batch.data {
            self.apply_enemy_op(data, round);
        }
        self.sync_enemy_units();
    }

    fn sync_enemy_units(&mut self) {
        self.session.last_round_enemy_units = summarize_units(
            self.enemy_purchases
                .iter()
                .map(|card| (card.card_id, 1 + card.upgrades)),
        );
        let mut by_round: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
        for card in &self.enemy_purchases {
            by_round
                .entry(card.round)
                .or_default()
                .push((card.card_id, 1 + card.upgrades));
        }
        self.session.enemy_round_buys = by_round
            .into_iter()
            .map(|(round, units)| (round, summarize_units(units)))
            .collect();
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
        }
        if let Some(control) = self
            .session
            .players
            .iter()
            .zip(&self.player_indices)
            .find(|(player, _)| player.is_local)
            .and_then(|(_, index)| result.reports.remove(index))
            .and_then(|report| report.control)
        {
            self.session.last_round_own_units =
                summarize_units(control.units.iter().map(|unit| (unit.id, unit.level)));
            self.session
                .own_round_boards
                .insert(round, control.units.into_iter().map(Into::into).collect());
        }
        self.sync_enemy_units();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            session.enemy_round_commander_skills[&1],
            [LiveCommanderSkill {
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
        assert_eq!(
            parser.session().last_round_enemy_units,
            [LiveUnitSummary {
                unit_id: 9,
                level: 1,
                count: 1
            }]
        );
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
        assert_eq!(
            parser.session().last_round_enemy_units,
            [LiveUnitSummary {
                unit_id: 9,
                level: 1,
                count: 1
            },]
        );
        // Round 2: Round 1 buys persist, new buys accumulate, and RollBack undoes only the current round.
        let buy_r2 = r#"[{"data":{"BuyCard":{"cardId":7},"time":1796679300}}]"#;
        let rollback = r#"[{"data":{"RollBack":{},"time":1796679305}}]"#;
        parser.push_line("[C] match enter deploy state . round : [2]", &mut ratings);
        parser.push_line("[C] recv message [-2] - [PushOperate]", &mut ratings);
        parser.push_line(buy_r2, &mut ratings);
        assert_eq!(parser.session().enemy_round_buys.len(), 2);
        parser.push_line("[C] recv message [-3] - [PushOperate]", &mut ratings);
        parser.push_line(rollback, &mut ratings);
        assert_eq!(parser.session().enemy_round_buys.len(), 1);
        // Rolling back an untracked operation such as a move keeps the earlier purchase.
        let mv = r#"[{"data":{"MoveCard":{"cardIndex":1},"time":1796679306}}]"#;
        parser.push_line("[C] recv message [-4] - [PushOperate]", &mut ratings);
        parser.push_line(buy_r2, &mut ratings);
        parser.push_line("[C] recv message [-5] - [PushOperate]", &mut ratings);
        parser.push_line(mv, &mut ratings);
        parser.push_line("[C] recv message [-6] - [PushOperate]", &mut ratings);
        parser.push_line(rollback, &mut ratings);
        assert_eq!(parser.session().enemy_round_buys.len(), 2);
        parser.push_line("[C] recv message [-7] - [PushOperate]", &mut ratings);
        parser.push_line(rollback, &mut ratings);
        assert_eq!(parser.session().enemy_round_buys.len(), 1);
        parser.push_line("[C] match enter fight state", &mut ratings);
        parser.push_line(fight, &mut ratings);
        assert_eq!(parser.session().players[1].reactor_hp, Some(4200));
        assert_eq!(
            parser.session().last_round_enemy_units,
            [LiveUnitSummary {
                unit_id: 9,
                level: 1,
                count: 1
            }]
        );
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
}
