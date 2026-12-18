//! Fight results, reactor HP and damage per round, and the match result.
//!
//! - Version parsers normalize `roundFightResult` on every round record to a full list with one
//!   entry per fight; `preRoundFightResult` reads `Win` for both players and is ignored. Build
//!   2409 records carry cumulative lists and get their final fight result from match-end standings.
//! - Reactor HP at the start of a round is the round record's `reactorCore`.
//! - The fight report of round `r` is in match checkpoint `r + 1`. `Reports` follow player order;
//!   `Score` is the reactor damage that player dealt.
//! - A draw (`Deuce`) costs both reactors HP. When that empties one reactor, its player reads
//!   `Lose` and the survivor `Deuce`, and the survivor wins the match.
//! - A player who concedes during the last round's deployment loses, and that round has no fight.

use std::collections::BTreeMap;

use tb_domain::{
    Construction, FightReportDetails, FightResult, FightUnit, MatchMode, MatchResult,
    OutcomeSource, PlayerRoundOutcome, Position, RoundOutcome, StandingZone,
};

use crate::raw::{RawPlayer, RawReplay};
use crate::reduce::action_type;
use crate::xml::{Element, index, orientation, position};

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

/// The normalized full fight result list stored on the last round record, one entry per fight.
pub fn fight_result_list(player: &RawPlayer) -> Vec<&str> {
    player
        .rounds
        .last()
        .and_then(|r| r.checkpoint.as_ref()?.child("roundFightResult"))
        .map(|list| {
            list.children_named("FightResultType")
                .map(|e| e.text.trim())
                .collect()
        })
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

fn i32_field(element: &Element, names: &[&str]) -> Option<i32> {
    names
        .iter()
        .find_map(|name| element.field(name)?.parse().ok())
}

fn position_field(element: &Element, names: &[&str]) -> Option<Position> {
    names.iter().find_map(|name| position(element.child(name)))
}

fn int_list(element: Option<&Element>) -> Vec<i32> {
    element
        .into_iter()
        .flat_map(|e| e.children_named("int"))
        .filter_map(|v| v.value()?.parse().ok())
        .collect()
}

fn placed_objects(
    container: Option<&Element>,
    item_name: &str,
    index_names: &[&str],
    id_names: &[&str],
    position_names: &[&str],
) -> Vec<Construction> {
    container
        .into_iter()
        .flat_map(|c| c.children_named(item_name))
        .filter_map(|item| {
            Some(Construction {
                index: i32_field(item, index_names)?,
                id: i32_field(item, id_names)?,
                position: position_field(item, position_names)?,
                durability: int_list(item.child("durability")),
            })
        })
        .collect()
}

fn standing_zones(container: Option<&Element>) -> Vec<StandingZone> {
    container
        .into_iter()
        .flat_map(|c| c.children_named("CommanderSkillData"))
        .filter_map(|skill| Some((i32_field(skill, &["id"])?, skill.child("rangeItems")?)))
        .flat_map(|(skill_id, range_items)| {
            range_items
                .children_named("CommanderSkillRangeItemData")
                .filter_map(move |zone| {
                    let remaining_rounds = i32_field(zone, &["round"]).unwrap_or_default();
                    let active_state = i32_field(zone, &["activeState"]).unwrap_or_default();
                    if skill_id != 800001 && (remaining_rounds <= 0 || active_state == 0) {
                        return None;
                    }
                    Some(StandingZone {
                        skill_id,
                        remaining_rounds,
                        active_state,
                        positions: zone
                            .child("positions")
                            .into_iter()
                            .flat_map(|p| p.children_named("Vector2Int"))
                            .filter_map(|p| position(Some(p)))
                            .collect(),
                        grid_info: int_list(zone.child("gridInfo")),
                    })
                })
        })
        .collect()
}

fn fight_unit(data: &Element) -> Option<FightUnit> {
    let at = position(data.child("Position"));
    Some(FightUnit {
        instance_id: index(data.field("Index"))?.to_string(),
        unit_id: data.field("id")?.to_owned(),
        level: index(data.field("Level"))
            .and_then(|v| u8::try_from(v.saturating_add(1)).ok())
            .unwrap_or(1),
        x: at.map_or(0.0, |p| p.x),
        y: at.map_or(0.0, |p| p.y),
        orientation: orientation(data.field("IsRotate")),
        position_known: at.is_some(),
        exp: data
            .field("Exp")
            .and_then(|v| v.parse().ok())
            .and_then(|v: u64| u32::try_from(v).ok()),
        sell_supply: i32_field(data, &["SellSupply"]),
        item_ids: crate::reduce::equipped_items(data),
        durability: i32_field(data, &["Durability"]).map(i64::from),
        round_count: i32_field(data, &["RoundCount"]),
    })
}

fn fight_details(report: &Element) -> FightReportDetails {
    let record = report.child("FightRecord");
    FightReportDetails {
        dead_score: report.field("DeadScore").and_then(|v| v.parse().ok()),
        destroyed_crystal_count: report
            .field("DestroyedCrystalCount")
            .and_then(|v| v.parse().ok()),
        destroyed_huge_mech_count: record
            .and_then(|r| r.field("DestroyHugeMechCount"))
            .and_then(|v| v.parse().ok()),
        bonus: record
            .and_then(|r| r.field("Bonus"))
            .and_then(|v| v.parse().ok()),
        contraptions: placed_objects(
            report.child("Contraptions"),
            "ContraptionData",
            &["index"],
            &["id"],
            &["position"],
        ),
        constructions: placed_objects(
            report.child("ConstructionDatas"),
            "ConstructionSnapshotData",
            &["Index", "index"],
            &["ID", "id"],
            &["Position", "position"],
        ),
        standing_zones: standing_zones(report.child("CommanderSkills")),
        survivors: report
            .child("unitDatas")
            .into_iter()
            .flat_map(|units| units.children_named("NewUnitData"))
            .filter_map(fight_unit)
            .collect(),
        item_hashes: report
            .child("ItemHashes")
            .into_iter()
            .flat_map(|hashes| hashes.children_named("string"))
            .filter_map(|s| s.value().map(str::to_owned))
            .collect(),
        dead_units: int_list(report.child("DeadUnits")),
    }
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
                    fight: report.map(fight_details),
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
