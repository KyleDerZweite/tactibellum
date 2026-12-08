//! Match markers observed in build 2386's Unity Player.log.

use std::collections::BTreeMap;

use serde::Deserialize;
use tb_domain::MatchMode;
use tb_domain::live::{
    LivePhase, LivePlayerInfo, LiveSession, LiveUnitSummary, MatchRatings, PlayerRating,
};

#[derive(Debug, Default)]
pub struct LiveLogParser {
    account: Option<String>,
    battle: Option<String>,
    session: LiveSession,
    player_indices: Vec<u32>,
    completed_round: Option<u32>,
    awaiting_operation: bool,
    awaiting_player_status: bool,
    awaiting_settlement: bool,
    enemy_purchases: Vec<CardPurchase>,
    enemy_round_ops: Vec<EnemyRoundOp>,
}

#[derive(Debug)]
enum EnemyRoundOp {
    Buy,
    Upgrade(usize),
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
    detail: ReactorInfo,
}

#[derive(Deserialize)]
struct StagePlayerKey {
    userid: String,
    #[serde(default)]
    index: u32,
}

#[derive(Deserialize)]
struct ReactorInfo {
    #[serde(rename = "reactorCore", default)]
    reactor_core: u32,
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
struct FightUnit {
    id: u32,
    level: u32,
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
        let awaiting_operation = std::mem::take(&mut self.awaiting_operation);
        let awaiting_player_status = std::mem::take(&mut self.awaiting_player_status);
        let awaiting_settlement = std::mem::take(&mut self.awaiting_settlement);
        if line.ends_with(" - [PushOperate]") && line.contains(" recv message ") {
            self.awaiting_operation = true;
        } else if line.ends_with(" - [PushPlayerStatus]") && line.contains(" recv message ") {
            self.awaiting_player_status = true;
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
                self.update_stage(stage.snap);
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
                    equipped_techs: participant
                        .units_technology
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
                        .collect(),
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

    fn update_stage(&mut self, snapshot: StageSnapshot) {
        if self.battle.as_ref() != Some(&snapshot.info.battle_id) {
            return;
        }
        for stage_player in snapshot.players {
            if let Some((player, index)) = self
                .session
                .players
                .iter_mut()
                .zip(&mut self.player_indices)
                .find(|(player, _)| player.id == stage_player.base_info.userid)
            {
                player.reactor_hp = Some(stage_player.detail.reactor_core);
                *index = stage_player.base_info.index;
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
        if let Some(mut purchase) = data.buy_card {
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
        } else if data.roll_back.is_some()
            && let Some(last_op) = self.enemy_round_ops.pop()
        {
            match last_op {
                EnemyRoundOp::Buy => {
                    self.enemy_purchases.pop();
                }
                EnemyRoundOp::Upgrade(pos) => {
                    if let Some(purchase) = self.enemy_purchases.get_mut(pos) {
                        purchase.upgrades = purchase.upgrades.saturating_sub(1);
                    }
                }
            }
            self.sync_enemy_units();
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
        while let Some(op) = self.enemy_round_ops.pop() {
            match op {
                EnemyRoundOp::Buy => {
                    self.enemy_purchases.pop();
                }
                EnemyRoundOp::Upgrade(pos) => {
                    if let Some(purchase) = self.enemy_purchases.get_mut(pos) {
                        purchase.upgrades = purchase.upgrades.saturating_sub(1);
                    }
                }
            }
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

    fn record_fight(&mut self, result: FightResult) {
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
            first.reactor_hp = first
                .reactor_hp
                .map(|hp| hp.saturating_sub(second_report.base.score));
            second.reactor_hp = second
                .reactor_hp
                .map(|hp| hp.saturating_sub(first_report.base.score));
        }
        self.session.last_round_own_units = self
            .session
            .players
            .iter()
            .zip(&self.player_indices)
            .find(|(player, _)| player.is_local)
            .and_then(|(_, index)| result.reports.get(index))
            .and_then(|report| report.control.as_ref())
            .map(|control| summarize_units(control.units.iter().map(|unit| (unit.id, unit.level))))
            .unwrap_or_default();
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
