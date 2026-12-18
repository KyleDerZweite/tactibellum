//! Mechabellum `.grbr` replay reader.
//!
//! [`parse_replay`] turns a replay file into a [`MatchSnapshot`]:
//!
//! 1. [`envelope`] extracts the BattleRecord XML from plain or natively wrapped files.
//! 2. [`parser`] reads the source records versioned and normalizes them into [`raw`] IR.
//! 3. [`reduce`] rebuilds each player's board per round from checkpoints and actions.
//! 4. [`outcome`] reads fight results, reactor HP and damage; [`validate`] checks they agree.
//!
//! Unknown IDs stay representable and are listed in the snapshot. Nothing here touches the
//! filesystem or the network, so the crate builds for `wasm32-unknown-unknown`.

pub mod anonymize;
mod checkpoint;
pub mod envelope;
mod error;
pub mod outcome;
mod parser;
pub mod raw;
pub mod reduce;
#[cfg(feature = "tournament")]
pub mod tournament;
pub mod validate;
pub mod xml;

use std::collections::{BTreeMap, HashSet};

use tb_domain::{
    ActionRef, BattleInfo, Catalog, CatalogKind, MatchMeta, MatchMode, MatchSnapshot, PatchData,
    PlayerMeta, PlayerRoundState, ReplayWarning, RoundSnapshot, SCHEMA_VERSION,
    UnknownIdOccurrence,
};

pub use envelope::MAX_REPLAY_BYTES;
pub use error::ReplayError;
pub use parser::{BuildFamily, SUPPORTED_BUILDS, VersionFormat, parse_raw_replay};
pub use raw::RawReplay;

use crate::reduce::{Resolve, RoundContext, reduce_round};

/// Read a replay file and reconstruct it against `patch`, usually [`PatchData::bundled`].
pub fn parse_replay(
    input: &[u8],
    file_name: &str,
    patch: Option<&PatchData>,
) -> Result<MatchSnapshot, ReplayError> {
    Ok(reconstruct(&parse_raw_replay(input, file_name)?, patch))
}

/// Records unknown IDs once per kind, ID, player and round, in first-seen order.
struct Resolver<'a, 'u> {
    catalog: Catalog<'a>,
    unknown: &'u mut Vec<UnknownIdOccurrence>,
    seen: &'u mut HashSet<UnknownIdOccurrence>,
    player_id: &'u str,
    round_number: u32,
}

impl Resolve for Resolver<'_, '_> {
    fn resolve(&mut self, kind: CatalogKind, id: &str, unit_id: Option<&str>) -> ActionRef {
        let found = self.catalog.lookup(kind, id, unit_id);
        if found.is_unknown {
            let occurrence = UnknownIdOccurrence {
                kind,
                id: id.to_owned(),
                player_id: self.player_id.to_owned(),
                round_number: self.round_number,
            };
            if self.seen.insert(occurrence.clone()) {
                self.unknown.push(occurrence);
            }
        }
        ActionRef {
            additional_positions: Vec::new(),
            id: id.to_owned(),
            name: found.name,
            is_unknown: found.is_unknown,
            position: None,
        }
    }
}

fn bool_field(element: &crate::xml::Element, name: &str) -> Option<bool> {
    match element.field(name)?.trim() {
        "true" | "True" | "1" => Some(true),
        "false" | "False" | "0" => Some(false),
        _ => None,
    }
}

fn parse_battle_info(element: &crate::xml::Element) -> BattleInfo {
    let int64 = |name: &str| -> Option<i64> { element.field(name)?.parse().ok() };
    let int = |name: &str| -> Option<i32> { int64(name)?.try_into().ok() };
    let text = |name: &str| element.field(name).map(str::to_owned);
    BattleInfo {
        start_time: int64("StartTime"),
        system_seed: int64("SystemSeed"),
        battle_id: text("BattleID"),
        prepare_time: int("PrepareTime"),
        deploy_time: int("DeployTime"),
        fight_time: int("FightTime"),
        map_id: text("MapID"),
        max_round: int("MaxRound"),
        blueprint_increase_supply: int("BlueprintIncreaseSupply"),
        enable_advance_team: bool_field(element, "EnableAdvanceTeam"),
        enable_reinforcement: bool_field(element, "EnableReinforcement"),
        enable_unit_reinforcement: bool_field(element, "EnableUnitReinforcement"),
        enable_construction: bool_field(element, "EnableConstruction"),
        max_blueprint_level: int("MaxBlueprintLevel"),
        game_mode: text("GameMode"),
        match_mode: text("MatchMode"),
        score_mode: text("ScoreMode"),
        host_id: text("HostID"),
        close_unit_reinforce: bool_field(element, "CloseUnitReinforce"),
        survive_mode_difficulty: text("SurviveModeDifficulty"),
        match_type: text("MatchType"),
        game_rules: element
            .child("gameRules")
            .into_iter()
            .flat_map(|rules| rules.children_named("int"))
            .filter_map(|value| value.value()?.parse().ok())
            .collect(),
    }
}

/// ISO 8601 UTC time for Unix seconds, e.g. `2026-09-24T18:25:31.000Z`.
fn iso_time(seconds: i64) -> String {
    let (days, secs) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// Reconstruct every round of `raw`.
pub fn reconstruct(raw: &RawReplay, patch: Option<&PatchData>) -> MatchSnapshot {
    let catalog = Catalog::new(patch);
    let mut warnings = Vec::new();
    let mut unknown_ids = Vec::new();
    let mut seen = HashSet::new();
    let mut rounds: BTreeMap<u32, BTreeMap<String, PlayerRoundState>> = raw
        .round_numbers
        .iter()
        .filter(|r| **r > 0)
        .map(|r| (*r, BTreeMap::new()))
        .collect();

    let active_players: Vec<_> = raw.players.iter().filter(|p| !p.is_ffa_center).collect();

    for player in &active_players {
        let mut previous: Option<PlayerRoundState> = None;
        for (i, round) in player.rounds.iter().enumerate() {
            let resolver = Resolver {
                catalog,
                unknown: &mut unknown_ids,
                seen: &mut seen,
                player_id: &player.id,
                round_number: round.round_number,
            };
            let mut ctx = RoundContext {
                catalog,
                resolver,
                warnings: Vec::new(),
            };
            let mut state = reduce_round(
                &player.id,
                round,
                previous.as_ref(),
                player.rounds.get(i + 1),
                &mut ctx,
            );
            state.checkpoint = checkpoint::read(raw, player, round);
            warnings.extend(ctx.warnings.into_iter().map(|message| ReplayWarning {
                message,
                player_id: Some(player.id.clone()),
                round_number: Some(round.round_number),
            }));
            if round.round_number == 0 {
                continue;
            }
            if let Some(players) = rounds.get_mut(&round.round_number) {
                players.insert(player.id.clone(), state.clone());
            }
            previous = Some(state);
        }
    }
    for (round_number, players) in &rounds {
        for player in active_players
            .iter()
            .filter(|p| !players.contains_key(&p.id))
        {
            warnings.push(ReplayWarning {
                message: "Player round is missing from the replay.".into(),
                player_id: Some(player.id.clone()),
                round_number: Some(*round_number),
            });
        }
    }
    let mode = raw
        .match_mode()
        .map_or(MatchMode::Unknown, MatchMode::from_replay);
    if mode == MatchMode::TwoVsTwo && active_players.len() == 4 {
        for players in rounds.values_mut() {
            for player in &active_players {
                let hp_owner = outcome::reactor_hp_owner(&active_players, player, mode);
                if hp_owner.id == player.id {
                    continue;
                }
                let lead_hp = players.get(&hp_owner.id).and_then(|s| s.reactor_hp);
                if let Some(state) = players.get_mut(&player.id) {
                    state.reactor_hp = lead_hp;
                }
            }
        }
    }
    let verified = match mode {
        MatchMode::OneVsOne => active_players.len() == 2,
        MatchMode::TwoVsTwo | MatchMode::Ffa => active_players.len() == 4,
        MatchMode::Unknown => false,
    };
    if !verified {
        warnings.push(ReplayWarning {
            message: "Only 1v1, 2v2, and 4-player FFA replay reconstruction has been verified."
                .into(),
            player_id: None,
            round_number: None,
        });
    }
    if raw.build() == Some(2340) {
        warnings.push(ReplayWarning {
            message: "Historical build 2340. Combat estimates use newer balance data.".into(),
            player_id: None,
            round_number: None,
        });
    }
    if rounds.is_empty() {
        warnings.push(ReplayWarning {
            message: "The replay contains no deployment rounds.".into(),
            player_id: None,
            round_number: None,
        });
    }

    let mut outcomes = outcome::read_outcomes(raw, mode);
    let start = raw
        .battle_info
        .field("StartTime")
        .and_then(|t| t.parse::<i64>().ok())
        .filter(|t| *t > 0);
    MatchSnapshot {
        schema_version: SCHEMA_VERSION.to_owned(),
        meta: MatchMeta {
            file_name: raw.file_name.clone(),
            game_version: raw.version.clone(),
            catalog_version: catalog.version().map(str::to_owned),
            battle_id: raw.battle_info.field("BattleID").map(str::to_owned),
            played_at: start.map(iso_time),
            map_id: raw.battle_info.field("MapID").map(str::to_owned),
            battle_info: Some(parse_battle_info(&raw.battle_info)),
            mode,
            players: active_players
                .iter()
                .map(|p| PlayerMeta {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    team: p.team.clone(),
                    mmr: None,
                    mmr_delta: None,
                    is_ranked: None,
                })
                .collect(),
            result: outcomes.result,
            problems: validate::validate(raw),
            unknown_ids,
            warnings,
        },
        rounds: rounds
            .into_iter()
            .map(|(round_number, players)| RoundSnapshot {
                round_number,
                players,
                outcome: outcomes.rounds.remove(&round_number),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_unix_times() {
        assert_eq!(iso_time(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_time(1_790_195_131), "2026-09-23T20:25:31.000Z");
        assert_eq!(iso_time(951_782_400), "2000-02-29T00:00:00.000Z");
    }
}
