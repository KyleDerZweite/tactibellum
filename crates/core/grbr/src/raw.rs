//! Common source IR of a replay, shared by all build parsers.

use serde::Serialize;

use crate::parser::VersionFormat;
use crate::xml::Element;

/// One deployment action as recorded (or normalized by a version parser).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RawAction {
    /// The `xsi:type`, e.g. `PAD_BuyUnit`.
    pub source_type: String,
    pub fields: Element,
}

/// One player's record of one round.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RawRound {
    pub round_number: u32,
    /// `playerData`: the player's state at the start of the round.
    pub checkpoint: Option<Element>,
    pub actions: Vec<RawAction>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RawPlayer {
    pub profile: tb_domain::DeploymentCheckpoint,
    /// 0-based `PlayerRecord` slot index, matching `FightReport` order and `Seat`.
    pub index: usize,
    pub id: String,
    pub name: String,
    pub team: Option<String>,
    /// True for neutral/AI center wave slots in 4-player FFA (`VS_4_Scuffle`).
    pub is_ffa_center: bool,
    /// Sorted by round number.
    pub rounds: Vec<RawRound>,
}

impl RawPlayer {
    pub fn round(&self, round_number: u32) -> Option<&RawRound> {
        self.rounds.iter().find(|r| r.round_number == round_number)
    }

    pub fn last_round(&self) -> Option<u32> {
        self.rounds.last().map(|r| r.round_number)
    }
}

/// `MatchSnapshotData`: match-wide state at the start of a round.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RawMatchCheckpoint {
    pub round_number: u32,
    pub fields: Element,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RawReplay {
    pub file_name: String,
    pub version: Option<String>,
    pub battle_info: Element,
    pub players: Vec<RawPlayer>,
    pub match_checkpoints: Vec<RawMatchCheckpoint>,
    /// Every round number any record mentions, ascending.
    pub round_numbers: Vec<u32>,
    /// Version-specific semantics used to normalize this replay.
    #[serde(skip)]
    pub format: VersionFormat,
}

impl RawReplay {
    /// The numeric build, e.g. 2379 for `Version` `2379` or `2.0.0.5.2379`.
    pub fn build(&self) -> Option<u64> {
        Some(self.format.build())
    }

    pub fn format(&self) -> VersionFormat {
        self.format
    }

    pub fn match_mode(&self) -> Option<&str> {
        self.battle_info.field("MatchMode")
    }

    pub fn match_checkpoint(&self, round_number: u32) -> Option<&Element> {
        self.match_checkpoints
            .iter()
            .find(|c| c.round_number == round_number)
            .map(|c| &c.fields)
    }

    /// The last match checkpoint by round number, used for match-end standings.
    pub fn last_match_checkpoint(&self) -> Option<&Element> {
        self.match_checkpoints
            .iter()
            .max_by_key(|c| c.round_number)
            .map(|c| &c.fields)
    }
}

#[cfg(test)]
mod tests {
    use crate::error::ReplayError;
    use crate::parser::parse_raw_replay;

    const MINIMAL: &str = "<BattleRecord><Version>2379</Version><playerRecords><PlayerRecord><id>1</id></PlayerRecord></playerRecords></BattleRecord>";

    fn error(input: &str) -> ReplayError {
        parse_raw_replay(input.as_bytes(), "test").unwrap_err()
    }

    #[test]
    fn rejects_malformed_or_unsupported_input() {
        assert_eq!(error(""), ReplayError::Empty);
        assert!(matches!(
            error("<BattleRecord>"),
            ReplayError::Malformed { .. }
        ));
        assert_eq!(error("<Other/>"), ReplayError::NotBattleRecord);
        assert_eq!(
            error("<BattleRecord><Version>2379</Version></BattleRecord>"),
            ReplayError::NoPlayers
        );
        assert_eq!(
            error(&format!(
                "<!DOCTYPE BattleRecord [<!ENTITY a \"custom\">]>{MINIMAL}"
            )),
            ReplayError::Dtd
        );
        assert_eq!(
            error(&format!("<!ENTITY a \"custom\">{MINIMAL}")),
            ReplayError::Dtd
        );
        assert!(matches!(
            error(&format!("{MINIMAL}<Other/>")),
            ReplayError::Malformed { .. }
        ));
        assert!(matches!(
            error(&format!("{MINIMAL}text after XML")),
            ReplayError::Malformed { .. }
        ));
        assert_eq!(
            error(&MINIMAL.replace(
                "</PlayerRecord>",
                "</PlayerRecord><PlayerRecord><id>1</id></PlayerRecord>"
            )),
            ReplayError::PlayerId
        );
        let duplicate_round = "<playerRoundRecords><PlayerRoundRecord><round>1</round></PlayerRoundRecord><PlayerRoundRecord><round>1</round></PlayerRoundRecord></playerRoundRecords>";
        assert_eq!(
            error(&MINIMAL.replace("<id>1</id>", &format!("<id>1</id>{duplicate_round}"))),
            ReplayError::Round("player")
        );
    }

    #[test]
    fn preserves_unmapped_match_checkpoint_fields() {
        let xml = MINIMAL.replace(
            "</BattleRecord>",
            "<matchDatas><MatchSnapshotData><round>2</round><futureState><value>42</value></futureState></MatchSnapshotData></matchDatas></BattleRecord>",
        );
        let raw = parse_raw_replay(xml.as_bytes(), "test").unwrap();
        assert_eq!(raw.round_numbers, [2]);
        assert_eq!(
            raw.match_checkpoint(2)
                .unwrap()
                .child("futureState")
                .unwrap()
                .field("value"),
            Some("42")
        );
    }

    #[test]
    fn reads_builds_from_short_and_long_versions() {
        let build = |v: &str| {
            let xml = MINIMAL.replace("2379", v);
            parse_raw_replay(xml.as_bytes(), "test").map(|r| r.build())
        };
        assert_eq!(build("2379"), Ok(Some(2379)));
        assert_eq!(build("2.1.0.2.2379"), Ok(Some(2379)));
        assert_eq!(build("2386"), Ok(Some(2386)));
        assert_eq!(build("2367"), Ok(Some(2367)));
        assert_eq!(build("2.0.0.5.2340"), Ok(Some(2340)));
        assert_eq!(build("2340"), Ok(Some(2340)));
        assert_eq!(build("2409"), Ok(Some(2409)));
        assert_eq!(build("beta"), Err(ReplayError::MissingVersion));
    }
}
