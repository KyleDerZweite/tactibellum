//! Source records of a replay, before any reconstruction.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::xml::{Element, index, parse_document};
use crate::{ReplayError, envelope};

/// The game builds whose format the reader supports, oldest first. Other builds are rejected.
/// Build 2340 is historical. Builds 2367 and 2386 share the 2379 replay format.
pub const SUPPORTED_BUILDS: &[u64] = &[2340, 2367, 2379, 2386];

/// One deployment action as recorded.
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
}

impl RawReplay {
    /// The numeric build, e.g. 2379 for `Version` `2379` or `2.0.0.5.2379`.
    pub fn build(&self) -> Option<u64> {
        index(self.version.as_deref()?.rsplit('.').next())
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
}

fn round_number(
    record: &Element,
    label: &'static str,
    seen: &mut BTreeSet<u32>,
) -> Result<u32, ReplayError> {
    index(record.field("round"))
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| seen.insert(*n))
        .ok_or(ReplayError::Round(label))
}

fn action(fields: Element) -> RawAction {
    let source_type = fields.attr("type").map(str::trim).filter(|t| !t.is_empty());
    RawAction {
        source_type: source_type.unwrap_or("Unspecified").to_owned(),
        fields,
    }
}

fn player(
    mut record: Element,
    index: usize,
    is_ffa: bool,
    seen: &mut BTreeSet<String>,
) -> Result<RawPlayer, ReplayError> {
    let position = index + 1;
    let id = record
        .field("id")
        .map(str::to_owned)
        .filter(|id| seen.insert(id.clone()));
    let id = id.ok_or(ReplayError::PlayerId)?;
    let name = record
        .field("name")
        .map_or_else(|| format!("Player {position}"), str::to_owned);
    let data = record.child("data");
    let team = record
        .field("team")
        .or_else(|| data?.field("team"))
        .map(str::to_owned);
    let max_reactor_core = data
        .and_then(|d| d.field("MaxReactorCore"))
        .and_then(|v| v.parse::<i64>().ok());
    let max_round_supply = data
        .and_then(|d| d.field("maxRoundSupply"))
        .and_then(|v| v.parse::<i64>().ok());
    let profile = crate::checkpoint::profile(data);
    let mut rounds_seen = BTreeSet::new();
    let records = record
        .children
        .iter_mut()
        .find(|c| c.name == "playerRoundRecords")
        .map(|c| std::mem::take(&mut c.children))
        .unwrap_or_default();
    let mut rounds = records
        .into_iter()
        .filter(|r| r.name == "PlayerRoundRecord")
        .map(|mut r| {
            let round_number = round_number(&r, "player", &mut rounds_seen)?;
            let take = |r: &mut Element, name: &str| {
                let i = r.children.iter().position(|c| c.name == name)?;
                Some(r.children.swap_remove(i))
            };
            let checkpoint = take(&mut r, "playerData");
            let actions = take(&mut r, "actionRecords")
                .map(|a| {
                    a.children
                        .into_iter()
                        .filter(|c| c.name == "MatchActionData")
                        .map(action)
                        .collect()
                })
                .unwrap_or_default();
            Ok(RawRound {
                round_number,
                checkpoint,
                actions,
            })
        })
        .collect::<Result<Vec<_>, ReplayError>>()?;
    rounds.sort_by_key(|r| r.round_number);
    // In VS_4_Scuffle (FFA), slots 4..8 are neutral center AI waves with no round records,
    // sentinel MaxReactorCore (i32::MAX / 2 = 1_073_741_823), and 0 supply.
    let is_ffa_center = is_ffa
        && rounds.is_empty()
        && (index >= 4 || max_reactor_core == Some(1_073_741_823) || max_round_supply == Some(0));
    Ok(RawPlayer {
        profile,
        index,
        id,
        name,
        team,
        is_ffa_center,
        rounds,
    })
}

/// Real replays write `<data><team>0</team>` for every player and assign teams by slot index.
/// When all active players share the same raw team (or none), infer teams from `MatchMode` and slot.
fn assign_default_teams(players: &mut [RawPlayer], match_mode: Option<&str>) {
    let active_indices: Vec<usize> = players
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.is_ffa_center)
        .map(|(i, _)| i)
        .collect();
    if active_indices.is_empty() {
        return;
    }
    let first_team = players[active_indices[0]].team.as_deref();
    let uniform = active_indices
        .iter()
        .all(|&i| players[i].team.as_deref() == first_team);
    if !uniform {
        return;
    }
    match (match_mode.map(str::trim), active_indices.len()) {
        (Some("VS_1_1"), 2) => {
            players[active_indices[0]].team = Some("0".to_owned());
            players[active_indices[1]].team = Some("1".to_owned());
        }
        (Some("VS_2_2"), 4) => {
            players[active_indices[0]].team = Some("0".to_owned());
            players[active_indices[1]].team = Some("0".to_owned());
            players[active_indices[2]].team = Some("1".to_owned());
            players[active_indices[3]].team = Some("1".to_owned());
        }
        (Some("VS_4_Scuffle" | "FFA"), 4) => {
            for (slot, &i) in active_indices.iter().enumerate() {
                players[i].team = Some(slot.to_string());
            }
            for player in players.iter_mut().filter(|p| p.is_ffa_center) {
                player.team = Some("4".to_owned());
            }
        }
        _ => {}
    }
}

/// Read a replay file into its source records.
pub fn parse_raw_replay(input: &[u8], file_name: &str) -> Result<RawReplay, ReplayError> {
    let xml = envelope::xml_text(input)?;
    if xml.is_empty() {
        return Err(ReplayError::Empty);
    }
    let mut root = parse_document(xml)?;
    if root.name != "BattleRecord" {
        return Err(ReplayError::NotBattleRecord);
    }
    let mut take = |name: &str| {
        root.children
            .iter()
            .position(|c| c.name == name)
            .map(|i| root.children.swap_remove(i))
    };
    let player_records = take("playerRecords")
        .map(|p| p.children)
        .unwrap_or_default();
    let match_datas = take("matchDatas").map(|m| m.children).unwrap_or_default();
    let battle_info = take("BattleInfo").unwrap_or_default();
    let version = root.field("Version").map(str::to_owned);
    match version.as_deref().and_then(|v| index(v.rsplit('.').next())) {
        None => return Err(ReplayError::MissingVersion),
        Some(build) if !SUPPORTED_BUILDS.contains(&build) => {
            return Err(ReplayError::UnsupportedBuild(build));
        }
        Some(_) => {}
    }

    let match_mode = battle_info.field("MatchMode").map(str::to_owned);
    let is_ffa = matches!(
        match_mode.as_deref().map(str::trim),
        Some("VS_4_Scuffle" | "FFA")
    );
    let mut ids = BTreeSet::new();
    let mut players = player_records
        .into_iter()
        .filter(|p| p.name == "PlayerRecord")
        .enumerate()
        .map(|(i, p)| player(p, i, is_ffa, &mut ids))
        .collect::<Result<Vec<_>, _>>()?;
    if players.is_empty() {
        return Err(ReplayError::NoPlayers);
    }
    assign_default_teams(&mut players, match_mode.as_deref());

    let mut seen = BTreeSet::new();
    let match_checkpoints = match_datas
        .into_iter()
        .filter(|m| m.name == "MatchSnapshotData")
        .map(|fields| {
            Ok(RawMatchCheckpoint {
                round_number: round_number(&fields, "match", &mut seen)?,
                fields,
            })
        })
        .collect::<Result<Vec<_>, ReplayError>>()?;

    let round_numbers: BTreeSet<u32> = match_checkpoints
        .iter()
        .map(|c| c.round_number)
        .chain(
            players
                .iter()
                .flat_map(|p| p.rounds.iter().map(|r| r.round_number)),
        )
        .collect();

    Ok(RawReplay {
        file_name: file_name.to_owned(),
        version,
        battle_info,
        players,
        match_checkpoints,
        round_numbers: round_numbers.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(build("beta"), Err(ReplayError::MissingVersion));
    }
}
