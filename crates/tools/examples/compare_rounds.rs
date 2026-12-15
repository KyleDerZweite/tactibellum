use std::env;
use std::fs;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use tb_analysis::{SimConfig, SurrogateModel, simulate_round};
use tb_domain::catalog::UnitReferenceData;
use tb_domain::{FightResult, PatchData};

fn damage_winner(damage: [i32; 2]) -> Option<usize> {
    match damage {
        [0, d] if d > 0 => Some(0),
        [d, 0] if d > 0 => Some(1),
        _ => None,
    }
}

fn winner_label(winner: Option<usize>) -> &'static str {
    match winner {
        Some(0) => "P0",
        Some(1) => "P1",
        _ => "draw/none",
    }
}

fn run() -> Result<(), String> {
    let path = env::args_os()
        .nth(1)
        .ok_or_else(|| "usage: compare_rounds <replay.grbr>".to_string())?;

    let bytes =
        fs::read(path).map_err(|err| format!("failed to read input replay ({:?})", err.kind()))?;
    let patch = PatchData::bundled();
    let refs = UnitReferenceData::bundled();

    let snapshot = tb_grbr::parse_replay(&bytes, "replay.grbr", Some(patch))
        .map_err(|_| "failed to parse replay".to_string())?;

    let version = snapshot.meta.game_version.as_deref().unwrap_or("unknown");
    if version != "2386" {
        return Err(format!(
            "expected build 2386 duel replay, got build {version}"
        ));
    }
    if !snapshot.is_one_vs_one() || snapshot.meta.players.len() != 2 {
        return Err("expected a 1v1 duel replay with 2 players".to_string());
    }

    let p0 = snapshot.meta.players[0].id.as_str();
    let p1 = snapshot.meta.players[1].id.as_str();

    let surrogate = SurrogateModel::baseline();
    let mut replay_layouts = tb_combat::replay(&bytes).unwrap_or_default();
    let cancel = AtomicBool::new(false);

    println!(
        "Build: {version} | Engine: {} | Rounds: {}",
        tb_combat::game_build(),
        snapshot
            .rounds
            .iter()
            .filter(|r| r.round_number > 0)
            .count()
    );
    println!(
        "{:>5} | {:>9} | {:>12} | {:>9} | {:>10} | {:>13}",
        "Round", "Actual", "Surrogate P0", "Fast Sim", "Native", "Native Damage"
    );
    println!("{}", "-".repeat(72));

    let mut total_rounds = 0usize;
    let mut decided_rounds = 0usize;

    let mut surr_scored = 0usize;
    let mut surr_correct = 0usize;
    let mut surr_brier_sum = 0.0f64;

    let mut fast_scored = 0usize;
    let mut fast_correct = 0usize;
    let mut fast_undecided = 0usize;

    let mut native_settled = 0usize;
    let mut native_refused = 0usize;
    let mut native_missing = 0usize;
    let mut native_scored = 0usize;
    let mut native_correct = 0usize;
    let mut native_undecided = 0usize;

    for round in snapshot.rounds.iter().filter(|r| r.round_number > 0) {
        total_rounds += 1;

        let result_for = |id: &str| {
            round
                .outcome
                .as_ref()
                .and_then(|o| o.player(id))
                .and_then(|p| p.result)
        };
        let actual = match (result_for(p0), result_for(p1)) {
            (Some(FightResult::Win), Some(FightResult::Lose)) => Some(0usize),
            (Some(FightResult::Lose), Some(FightResult::Win)) => Some(1usize),
            _ => None,
        };

        let surr_prob = surrogate
            .predict_round_win(round, p0, p1, patch)
            .map(|(p, _)| p);

        let fast_outcome = simulate_round(round, p0, p1, patch, refs, SimConfig::default());
        let fast_winner = fast_outcome.winner;

        let (native_status, native_winner, native_damage) =
            match replay_layouts.remove(&round.round_number) {
                Some(Ok(layout)) => match tb_combat::fight(layout, &cancel) {
                    Ok(damage) => {
                        native_settled += 1;
                        let w = damage_winner(damage);
                        (winner_label(w), w, Some(damage))
                    }
                    Err(_) => {
                        native_refused += 1;
                        ("refused", None, None)
                    }
                },
                Some(Err(_)) => {
                    native_refused += 1;
                    ("refused", None, None)
                }
                None => {
                    native_missing += 1;
                    ("missing", None, None)
                }
            };

        if let Some(actual_w) = actual {
            decided_rounds += 1;

            if let Some(p0_win) = surr_prob {
                surr_scored += 1;
                let actual_p0 = if actual_w == 0 { 1.0 } else { 0.0 };
                let pred_w = if p0_win >= 0.5 { 0 } else { 1 };
                if pred_w == actual_w {
                    surr_correct += 1;
                }
                surr_brier_sum += (p0_win - actual_p0).powi(2);
            }

            fast_scored += 1;
            match fast_winner {
                Some(w) if w == actual_w => fast_correct += 1,
                None => fast_undecided += 1,
                _ => {}
            }

            if native_damage.is_some() {
                native_scored += 1;
                match native_winner {
                    Some(w) if w == actual_w => native_correct += 1,
                    None => native_undecided += 1,
                    _ => {}
                }
            }
        }

        let surr_str = surr_prob
            .map(|p| format!("{p:.3}"))
            .unwrap_or_else(|| "n/a".to_string());
        let damage_str = native_damage
            .map(|[d0, d1]| format!("[{d0}, {d1}]"))
            .unwrap_or_else(|| "-".to_string());

        println!(
            "{:>5} | {:>9} | {:>12} | {:>9} | {:>10} | {:>13}",
            round.round_number,
            winner_label(actual),
            surr_str,
            winner_label(fast_winner),
            native_status,
            damage_str
        );
    }

    println!();
    println!("Aggregate (rounds={total_rounds}, decided={decided_rounds}):");
    if surr_scored > 0 {
        let acc = 100.0 * surr_correct as f64 / surr_scored as f64;
        let brier = surr_brier_sum / surr_scored as f64;
        println!("  Surrogate : {surr_correct}/{surr_scored} ({acc:.1}%), Brier={brier:.4}");
    } else {
        println!("  Surrogate : no scored rounds");
    }

    if fast_scored > 0 {
        let acc = 100.0 * fast_correct as f64 / fast_scored as f64;
        println!(
            "  Fast sim  : {fast_correct}/{fast_scored} ({acc:.1}%), undecided={fast_undecided}"
        );
    } else {
        println!("  Fast sim  : no scored rounds");
    }

    if native_scored > 0 {
        let acc = 100.0 * native_correct as f64 / native_scored as f64;
        println!(
            "  Native    : {native_correct}/{native_scored} ({acc:.1}%), settled={native_settled}, refused={native_refused}, missing={native_missing}, undecided={native_undecided}"
        );
    } else {
        println!(
            "  Native    : no scored rounds (settled={native_settled}, refused={native_refused}, missing={native_missing})"
        );
    }

    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}
