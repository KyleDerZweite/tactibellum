//! Consistency checks. None proves a replay genuine, but real replays pass them and an edited
//! replay usually fails at least one. Details name players by position, never by name or ID.

use std::collections::BTreeMap;

use tb_domain::{FightResult, ReplayProblem};

use crate::outcome::{conceded_during_deployment, consistent, fight_result_list};
use crate::raw::RawReplay;
use crate::xml::{Element, index};

/// Most unit groups one side can field in a round. Real armies stay far below it.
pub const MAX_ARMY: usize = 300;

fn problem(code: &str, detail: String) -> ReplayProblem {
    ReplayProblem {
        code: code.to_owned(),
        detail,
    }
}

/// Unit (ID, x, y) counts, to compare two listings of one army regardless of order.
fn army(units: Option<&Element>) -> BTreeMap<(String, String, String), u32> {
    let mut counts = BTreeMap::new();
    for unit in units
        .into_iter()
        .flat_map(|u| u.children_named("NewUnitData"))
    {
        let at = unit.child("Position");
        let coordinate = |axis| {
            at.and_then(|p| p.field(axis))
                .unwrap_or_default()
                .to_owned()
        };
        let key = (
            unit.field("id").unwrap_or_default().to_owned(),
            coordinate("x"),
            coordinate("y"),
        );
        *counts.entry(key).or_default() += 1;
    }
    counts
}

fn battle_id_problem(id: &str) -> Option<ReplayProblem> {
    let well_formed = id.split_once("--").is_some_and(|(date, n)| {
        date.len() == 8
            && date.bytes().all(|b| b.is_ascii_digit())
            && !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit())
    });
    // Offline games (against bots or in the sandbox) carry a local timestamp instead.
    let offline = id.contains("__")
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'-' || b == b'_');
    if offline {
        Some(problem("offline", "the match was played offline".into()))
    } else if !well_formed {
        Some(problem(
            "battle-id",
            "the match ID has an unexpected format".into(),
        ))
    } else {
        None
    }
}

/// Everything about the replay that does not add up, sorted by code.
pub fn validate(raw: &RawReplay) -> Vec<ReplayProblem> {
    let mut problems = Vec::new();
    let build = raw.build();
    if build.is_none() {
        problems.push(problem("version", "the game version is unreadable".into()));
    }
    problems.extend(battle_id_problem(
        raw.battle_info.field("BattleID").unwrap_or_default(),
    ));

    let max_round = index(raw.battle_info.field("MaxRound")).unwrap_or(0);
    let asynchronous = raw.battle_info.field("GameMode") == Some("AsyncBattle");
    for (i, player) in raw.players.iter().enumerate() {
        let label = i + 1;
        let last = u64::from(player.last_round().unwrap_or(0));
        // Round records run at most one past the last fight.
        if max_round > 0 && last > max_round + 1 {
            problems.push(problem(
                "round-count",
                format!("Player {label} has round {last}, but the match allows {max_round}"),
            ));
        }
        for round in &player.rounds {
            let units = round.checkpoint.as_ref().and_then(|c| c.child("units"));
            let count = units.map_or(0, |u| u.children_named("NewUnitData").count());
            if count > MAX_ARMY {
                problems.push(problem(
                    "army-size",
                    format!(
                        "Player {label} fields {count} units in round {}, more than {MAX_ARMY}",
                        round.round_number
                    ),
                ));
            }
            // Round record r holds the army that fought round r - 1, which match checkpoint r
            // reports. Asynchronous opponents are replayed recordings and do not line up.
            let report = raw.match_checkpoint(round.round_number).and_then(|c| {
                c.child("lastFightResult")?
                    .child("Reports")?
                    .children_named("FightReport")
                    .nth(i)
            });
            let (Some(report), false) = (report, asynchronous) else {
                continue;
            };
            let (reported, recorded) = (army(report.child("unitDatas")), army(units));
            if !reported.is_empty() && !recorded.is_empty() && reported != recorded {
                problems.push(problem(
                    "army-mismatch",
                    format!(
                        "Player {label}'s round {} army differs from that round's fight report",
                        round.round_number
                    ),
                ));
            }
        }
    }

    // Brawl reactors count score upward, so these checks hold for 1v1 only.
    let one_vs_one = raw.match_mode() == Some("VS_1_1") && raw.players.len() == 2;
    if one_vs_one && !asynchronous {
        problems.extend(result_problems(raw));
    }
    problems.sort();
    problems.dedup();
    problems
}

/// The listed results decide every fight, so they must agree with the rest of the replay: a lost
/// fight costs reactor HP, a won one does not, and the two lists describe the same fights.
fn result_problems(raw: &RawReplay) -> Vec<ReplayProblem> {
    let mut problems = Vec::new();
    let last_fought = !raw.players.iter().any(conceded_during_deployment);
    let mut lists = Vec::new();
    let mut final_fight = 0;
    for (i, player) in raw.players.iter().enumerate() {
        let label = i + 1;
        let results = fight_result_list(player);
        let fights = player.last_round().unwrap_or(0).saturating_sub(1) as usize;
        let fought = fights + usize::from(last_fought);
        final_fight = final_fight.max(fought);
        if fought > 0 && results.len() != fought {
            problems.push(problem(
                "fight-results",
                format!(
                    "Player {label} lists {} fight results for {fought} fights",
                    results.len()
                ),
            ));
        }
        if let Some(bad) = results
            .iter()
            .find(|r| FightResult::from_replay(r).is_none())
        {
            problems.push(problem(
                "fight-results",
                format!("Player {label} has fight result {bad:?}"),
            ));
        }
        let hp = |round: u32| -> Option<i64> {
            player
                .round(round)?
                .checkpoint
                .as_ref()?
                .field("reactorCore")?
                .parse()
                .ok()
        };
        for (n, result) in results.iter().enumerate() {
            let fight = n as u32 + 1;
            let (Some(before), Some(after)) = (hp(fight), hp(fight + 1)) else {
                continue;
            };
            let explained = match FightResult::from_replay(result) {
                Some(FightResult::Lose) => after < before,
                Some(FightResult::Win) => after >= before,
                _ => true,
            };
            if !explained {
                let verb = if result.trim() == "Win" {
                    "won"
                } else {
                    "lost"
                };
                problems.push(problem(
                    "results-hp",
                    format!("Player {label} {verb} fight {fight}, but reactor HP went from {before} to {after}"),
                ));
            }
        }
        lists.push(results);
    }
    if let [a, b] = lists.as_slice() {
        let agree = |n: usize, x: &str, y: &str| matches!((FightResult::from_replay(x), FightResult::from_replay(y)), (Some(x), Some(y)) if consistent(x, y, n + 1 == final_fight));
        if let Some(n) = a
            .iter()
            .zip(b)
            .enumerate()
            .position(|(n, (x, y))| !agree(n, x, y))
        {
            problems.push(problem(
                "fight-results",
                format!("the players' results for fight {} don't agree", n + 1),
            ));
        }
    }
    problems
}
