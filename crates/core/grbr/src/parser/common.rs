//! Shared BattleRecord XML parsing into the version-neutral raw IR.

use std::collections::BTreeSet;

use crate::error::ReplayError;
use crate::parser::VersionFormat;
use crate::raw::{RawAction, RawMatchCheckpoint, RawPlayer, RawReplay, RawRound};
use crate::xml::{Element, index};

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

pub(super) fn parse(
    mut root: Element,
    file_name: &str,
    version: String,
    format: VersionFormat,
) -> Result<RawReplay, ReplayError> {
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
        version: Some(version),
        battle_info,
        players,
        match_checkpoints,
        round_numbers: round_numbers.into_iter().collect(),
        format,
    })
}
