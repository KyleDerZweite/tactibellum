//! Fight results, reactor HP and damage per round, and the match result.
//!
//! - From build 2340, every round record of a player carries the same `roundFightResult` list,
//!   one entry per fight. `preRoundFightResult` then reads `Win` for both players and is ignored.
//! - Before 2340, the next round record's `preRoundFightResult` holds the previous fight's result.
//! - Reactor HP at the start of a round is the round record's `reactorCore`.
//! - The fight report of round `r` is in match checkpoint `r + 1`. `Reports` follow player order;
//!   `Score` is the reactor damage that player dealt.
//! - A player who concedes during the last round's deployment loses, and that round has no fight.

use std::collections::BTreeMap;

use tb_domain::{
    FightResult, MatchMode, MatchResult, OutcomeSource, PlayerRoundOutcome, RoundOutcome,
};

use crate::raw::{RawPlayer, RawReplay};
use crate::reduce::action_type;
use crate::xml::{Element, index};

/// First build whose round records list every fight's result.
pub const FIGHT_RESULTS_LISTED_FROM: u64 = 2340;

/// Whether the player conceded during their last round's deployment, before finishing it.
pub fn conceded_during_deployment(player: &RawPlayer) -> bool {
    let Some(last) = player.rounds.last() else {
        return false;
    };
    last.actions
        .iter()
        .map(|a| action_type(&a.source_type))
        .find(|t| matches!(*t, "PAD_GiveUp" | "PAD_FinishDeploy"))
        == Some("PAD_GiveUp")
}

/// The fight result list as written (build 2340 on): the first non-empty one.
pub fn fight_result_list(player: &RawPlayer) -> Vec<&str> {
    player
        .rounds
        .iter()
        .filter_map(|r| r.checkpoint.as_ref()?.child("roundFightResult"))
        .map(|list| {
            list.children_named("FightResultType")
                .map(|e| e.text.trim())
                .collect::<Vec<_>>()
        })
        .find(|list| !list.is_empty())
        .unwrap_or_default()
}

fn checkpoint_field<'a>(player: &'a RawPlayer, round: u32, name: &str) -> Option<&'a str> {
    player.round(round)?.checkpoint.as_ref()?.field(name)
}

fn reactor_hp(player: &RawPlayer, round: u32) -> Option<i64> {
    checkpoint_field(player, round, "reactorCore")?.parse().ok()
}

fn fight_report(raw: &RawReplay, round: u32, player: usize) -> Option<&Element> {
    raw.match_checkpoint(round + 1)?
        .child("lastFightResult")?
        .child("Reports")?
        .children_named("FightReport")
        .nth(player)
}

/// Whether two 1v1 results describe one fight. Every unit dying reads `Win` for both players,
/// which only the result lists record.
fn consistent(a: FightResult, b: FightResult, listed: bool) -> bool {
    use FightResult::{Draw, Lose, Win};
    matches!((a, b), (Win, Lose) | (Lose, Win) | (Draw, Draw)) || (listed && (a, b) == (Win, Win))
}

#[derive(Debug)]
pub(crate) struct Outcomes {
    pub rounds: BTreeMap<u32, RoundOutcome>,
    pub result: MatchResult,
}

pub(crate) fn read_outcomes(raw: &RawReplay, mode: MatchMode) -> Outcomes {
    let listed = raw.build().is_some_and(|b| b >= FIGHT_RESULTS_LISTED_FROM);
    let lists: Vec<Vec<&str>> = raw.players.iter().map(fight_result_list).collect();
    let conceded: Vec<bool> = raw.players.iter().map(conceded_during_deployment).collect();
    let last_round = raw.round_numbers.last().copied();
    let one_vs_one = mode == MatchMode::OneVsOne && raw.players.len() == 2;

    let mut rounds = BTreeMap::new();
    for &round in raw.round_numbers.iter().filter(|r| **r > 0) {
        if Some(round) == last_round && conceded.contains(&true) {
            continue;
        }
        let recorded = raw.players.iter().all(|p| p.round(round).is_some());
        let mut results: Vec<Option<FightResult>> = raw
            .players
            .iter()
            .zip(&lists)
            .map(|(player, list)| {
                if !recorded {
                    return None;
                }
                let value = if listed {
                    list.get(round as usize - 1).copied()
                } else {
                    checkpoint_field(player, round + 1, "preRoundFightResult")
                };
                FightResult::from_replay(value?)
            })
            .collect();
        if one_vs_one && !matches!(results[..], [Some(a), Some(b)] if consistent(a, b, listed)) {
            results = vec![None, None];
        }
        let players: Vec<PlayerRoundOutcome> = raw
            .players
            .iter()
            .zip(results)
            .enumerate()
            .map(|(i, (player, result))| {
                let report = fight_report(raw, round, i);
                PlayerRoundOutcome {
                    player_id: player.id.clone(),
                    result,
                    reactor_hp_before: reactor_hp(player, round),
                    reactor_hp_after: reactor_hp(player, round + 1),
                    damage_dealt: report.and_then(|r| r.field("Score")?.parse().ok()),
                    alive_mech_count: report
                        .and_then(|r| u32::try_from(index(r.field("AliveMechCount"))?).ok()),
                }
            })
            .collect();
        let any_result = players.iter().any(|p| p.result.is_some());
        let any_fact = players.iter().any(|p| {
            p.result.is_some()
                || p.reactor_hp_before.is_some()
                || p.reactor_hp_after.is_some()
                || p.damage_dealt.is_some()
        });
        if any_fact {
            let source = match (any_result, listed) {
                (false, _) => OutcomeSource::None,
                (true, true) => OutcomeSource::FightResultList,
                (true, false) => OutcomeSource::NextRoundRecord,
            };
            rounds.insert(round, RoundOutcome { source, players });
        }
    }

    Outcomes {
        rounds,
        result: match_result(raw, mode, &lists, &conceded, listed),
    }
}

fn match_result(
    raw: &RawReplay,
    mode: MatchMode,
    lists: &[Vec<&str>],
    conceded: &[bool],
    listed: bool,
) -> MatchResult {
    let conceded_by = raw
        .players
        .iter()
        .zip(conceded)
        .find(|(_, c)| **c)
        .map(|(p, _)| p.id.clone());
    let won: Vec<bool> = if conceded_by.is_some() {
        conceded.iter().map(|c| !c).collect()
    } else {
        raw.players
            .iter()
            .zip(lists)
            .map(|(player, list)| {
                let Some(last) = player.last_round() else {
                    return false;
                };
                let result = if listed {
                    last.checked_sub(1)
                        .and_then(|i| list.get(i as usize).copied())
                } else if last > 1 && player.round(last - 1).is_some() {
                    // The last record's result is reliable only when the round before it is
                    // recorded too. Replays that keep just round 0 and one late round read `Win`
                    // for every player.
                    checkpoint_field(player, last, "preRoundFightResult")
                } else {
                    None
                };
                result.and_then(FightResult::from_replay) == Some(FightResult::Win)
            })
            .collect()
    };
    let winner_player_ids: Vec<String> = raw
        .players
        .iter()
        .zip(&won)
        .filter(|(_, w)| **w)
        .map(|(p, _)| p.id.clone())
        .collect();
    let settled = match mode {
        MatchMode::OneVsOne | MatchMode::Ffa => winner_player_ids.len() == 1,
        MatchMode::TwoVsTwo => winner_player_ids.len() == 2,
        MatchMode::Unknown => !winner_player_ids.is_empty(),
    };
    MatchResult {
        winner_player_ids,
        conceded_by,
        settled,
    }
}
