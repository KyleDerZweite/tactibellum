//! Fight results, reactor HP and damage per round, and the match result.
//!
//! - Every round record of a player carries the same `roundFightResult` list, one entry per
//!   fight. `preRoundFightResult` reads `Win` for both players and is ignored.
//! - Reactor HP at the start of a round is the round record's `reactorCore`.
//! - The fight report of round `r` is in match checkpoint `r + 1`. `Reports` follow player order;
//!   `Score` is the reactor damage that player dealt.
//! - A draw (`Deuce`) costs both reactors HP. When that empties one reactor, its player reads
//!   `Lose` and the survivor `Deuce`, and the survivor wins the match.
//! - A player who concedes during the last round's deployment loses, and that round has no fight.

use std::collections::BTreeMap;

use tb_domain::{
    FightResult, MatchMode, MatchResult, OutcomeSource, PlayerRoundOutcome, RoundOutcome,
};

use crate::raw::{RawPlayer, RawReplay};
use crate::reduce::action_type;
use crate::xml::{Element, index};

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

/// The fight result list as written: the first non-empty one.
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

/// Whether two 1v1 results describe one fight. `Deuce` against `Lose` is a draw that emptied a
/// reactor, so it can only be the match's final fight.
pub fn consistent(a: FightResult, b: FightResult, final_fight: bool) -> bool {
    use FightResult::{Draw, Lose, Win};
    matches!((a, b), (Win, Lose) | (Lose, Win) | (Draw, Draw))
        || (final_fight && matches!((a, b), (Draw, Lose) | (Lose, Draw)))
}

/// The player whose `reactorCore` checkpoint tracks `player`'s team HP in 2v2.
///
/// In real 2v2 replays, only the team lead's `reactorCore` updates across rounds while the ally
/// stays at initial HP. Explicit teams are preserved; when a player's team is unknown, no guess is
/// made and the player's own record is used.
pub(crate) fn reactor_hp_owner<'a>(
    active: &[&'a RawPlayer],
    player: &'a RawPlayer,
    mode: MatchMode,
) -> &'a RawPlayer {
    if mode != MatchMode::TwoVsTwo || active.len() != 4 {
        return player;
    }
    let Some(team) = player.team.as_deref() else {
        return player;
    };
    active
        .iter()
        .copied()
        .find(|candidate| candidate.team.as_deref() == Some(team))
        .unwrap_or(player)
}

fn reactor_hp(player: &RawPlayer, round: u32) -> Option<i64> {
    player
        .round(round)?
        .checkpoint
        .as_ref()?
        .field("reactorCore")?
        .parse()
        .ok()
}

fn fight_report(raw: &RawReplay, round: u32, player: usize) -> Option<&Element> {
    raw.match_checkpoint(round + 1)?
        .child("lastFightResult")?
        .child("Reports")?
        .children_named("FightReport")
        .nth(player)
}

#[derive(Debug)]
pub(crate) struct Outcomes {
    pub rounds: BTreeMap<u32, RoundOutcome>,
    pub result: MatchResult,
}

/// Whether four 2v2 results describe one team fight: teammates agree and opposing teams are
/// consistent.
fn consistent_two_vs_two(
    players: &[&RawPlayer],
    results: &[Option<FightResult>],
    final_fight: bool,
) -> bool {
    if players.len() != 4 || results.len() != 4 {
        return false;
    }
    let mut team_a: Option<(&str, FightResult)> = None;
    let mut team_b: Option<(&str, FightResult)> = None;
    for (player, result) in players.iter().zip(results) {
        let (Some(team), Some(res)) = (player.team.as_deref(), *result) else {
            return false;
        };
        match team_a {
            None => team_a = Some((team, res)),
            Some((ta, ra)) if ta == team => {
                if ra != res {
                    return false;
                }
            }
            _ => match team_b {
                None => team_b = Some((team, res)),
                Some((tb, rb)) if tb == team => {
                    if rb != res {
                        return false;
                    }
                }
                _ => return false,
            },
        }
    }
    matches!((team_a, team_b), (Some((_, a)), Some((_, b))) if consistent(a, b, final_fight))
}

pub(crate) fn read_outcomes(raw: &RawReplay, mode: MatchMode) -> Outcomes {
    let active: Vec<&RawPlayer> = raw.players.iter().filter(|p| !p.is_ffa_center).collect();
    let lists: Vec<Vec<&str>> = active.iter().map(|p| fight_result_list(p)).collect();
    let conceded: Vec<bool> = active
        .iter()
        .map(|p| conceded_during_deployment(p))
        .collect();
    // The players' last recorded round, as validation counts it; match checkpoints can run longer.
    let last_round = active.iter().filter_map(|p| p.last_round()).max();
    let one_vs_one = mode == MatchMode::OneVsOne && active.len() == 2;
    let two_vs_two = mode == MatchMode::TwoVsTwo && active.len() == 4;
    let result_of = |player: usize, round: u32| {
        lists[player]
            .get((round as usize).checked_sub(1)?)
            .and_then(|v| FightResult::from_replay(v))
    };

    let mut rounds = BTreeMap::new();
    for &round in raw.round_numbers.iter().filter(|r| **r > 0) {
        if Some(round) == last_round && conceded.contains(&true) {
            continue;
        }
        // Game bots in brawls have no round records.
        let recorded = active
            .iter()
            .filter(|p| !p.rounds.is_empty())
            .all(|p| p.round(round).is_some());
        let mut results: Vec<Option<FightResult>> = (0..active.len())
            .map(|i| result_of(i, round).filter(|_| recorded))
            .collect();
        if (one_vs_one
            && !matches!(results[..], [Some(a), Some(b)] if consistent(a, b, Some(round) == last_round)))
            || (two_vs_two && !consistent_two_vs_two(&active, &results, Some(round) == last_round))
        {
            results = vec![None; active.len()];
        }
        let players: Vec<PlayerRoundOutcome> = active
            .iter()
            .zip(results)
            .map(|(player, result)| {
                let report = fight_report(raw, round, player.index);
                let hp_owner = reactor_hp_owner(&active, player, mode);
                PlayerRoundOutcome {
                    player_id: player.id.clone(),
                    result,
                    reactor_hp_before: reactor_hp(hp_owner, round),
                    reactor_hp_after: reactor_hp(hp_owner, round + 1),
                    damage_dealt: report.and_then(|r| r.field("Score")?.parse().ok()),
                    alive_mech_count: report
                        .and_then(|r| u32::try_from(index(r.field("AliveMechCount"))?).ok()),
                }
            })
            .collect();
        let any_result = players.iter().any(|p| p.result.is_some());
        let any_fact = any_result
            || players.iter().any(|p| {
                p.reactor_hp_before.is_some()
                    || p.reactor_hp_after.is_some()
                    || p.damage_dealt.is_some()
            });
        if any_fact {
            let source = if any_result {
                OutcomeSource::FightResultList
            } else {
                OutcomeSource::None
            };
            rounds.insert(round, RoundOutcome { source, players });
        }
    }

    let conceded_by = active
        .iter()
        .zip(&conceded)
        .find(|(_, c)| **c)
        .map(|(p, _)| p.id.clone());
    let won: Vec<bool> = if conceded_by.is_some() {
        if two_vs_two {
            active
                .iter()
                .map(|player| {
                    let team_conceded = active
                        .iter()
                        .zip(&conceded)
                        .any(|(other, &c)| c && other.team == player.team);
                    !team_conceded
                })
                .collect()
        } else {
            conceded.iter().map(|c| !c).collect()
        }
    } else {
        let last: Vec<Option<FightResult>> = active
            .iter()
            .enumerate()
            .map(|(i, p)| p.last_round().and_then(|r| result_of(i, r)))
            .collect();
        last.iter()
            .enumerate()
            .map(|(i, result)| match result {
                Some(FightResult::Win) => true,
                // A draw that emptied every other (or opposing team's) reactor.
                Some(FightResult::Draw) if two_vs_two => {
                    let my_team = active[i].team.as_deref();
                    last.iter().enumerate().all(|(j, r)| {
                        if active[j].team.as_deref() == my_team {
                            *r == Some(FightResult::Draw)
                        } else {
                            *r == Some(FightResult::Lose)
                        }
                    })
                }
                Some(FightResult::Draw) => last
                    .iter()
                    .enumerate()
                    .all(|(j, r)| j == i || *r == Some(FightResult::Lose)),
                _ => false,
            })
            .collect()
    };
    let winner_player_ids: Vec<String> = active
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
    Outcomes {
        rounds,
        result: MatchResult {
            winner_player_ids,
            conceded_by,
            settled,
        },
    }
}
