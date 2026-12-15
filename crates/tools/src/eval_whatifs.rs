//! Batch what-if automation: for every decided round in a replay directory,
//! score the top counter purchases against the simulator and summarize how
//! much headroom they claim over the recorded deployment.

use std::fs;
use std::path::Path;

use tb_analysis::{counter_scenarios, evaluate_scenarios};
use tb_domain::{FightResult, PatchData};

pub fn run(replay_dir: &Path) -> super::Result<()> {
    let mut paths = fs::read_dir(replay_dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()?;
    paths.retain(|p| {
        p.is_file()
            && p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("grbr"))
    });
    paths.sort();

    let patch = PatchData::bundled();
    let (mut parsed, mut skipped) = (0usize, 0usize);
    let (mut rounds, mut baseline_correct) = (0usize, 0usize);
    let (mut best_delta_sum, mut best_delta_won, mut best_delta_lost) = (0.0f64, 0.0f64, 0.0f64);
    let (mut won_rounds, mut lost_rounds, mut flips) = (0usize, 0usize, 0usize);

    for path in &paths {
        let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let Ok(snapshot) = tb_grbr::parse_replay(&bytes, &name, Some(patch)) else {
            skipped += 1;
            continue;
        };
        if snapshot.is_historical_2340()
            || !snapshot.is_one_vs_one()
            || snapshot.meta.players.len() != 2
        {
            skipped += 1;
            continue;
        }
        parsed += 1;
        let [p0, p1] = [&snapshot.meta.players[0].id, &snapshot.meta.players[1].id];
        for round in snapshot.rounds.iter().filter(|r| r.round_number > 0) {
            let result = |id: &str| {
                round
                    .outcome
                    .as_ref()
                    .and_then(|o| o.player(id))
                    .and_then(|p| p.result)
            };
            let actual_own_won = match (result(p0), result(p1)) {
                (Some(FightResult::Win), Some(FightResult::Lose)) => true,
                (Some(FightResult::Lose), Some(FightResult::Win)) => false,
                _ => continue,
            };
            let scenarios = counter_scenarios(round, p0, patch, 3);
            if scenarios.is_empty() {
                continue;
            }
            let evaluation = evaluate_scenarios(round, p0, p1, patch, &scenarios);
            let Some(baseline) = evaluation.baseline_prob else {
                continue;
            };
            rounds += 1;
            if (baseline >= 0.5) == actual_own_won {
                baseline_correct += 1;
            }
            let Some(best) = evaluation
                .results
                .iter()
                .filter_map(|result| result.delta_pp.map(|delta| (delta, result)))
                .max_by(|a, b| a.0.total_cmp(&b.0))
            else {
                continue;
            };
            let (delta, best_result) = best;
            best_delta_sum += delta;
            if actual_own_won {
                won_rounds += 1;
                best_delta_won += delta;
            } else {
                lost_rounds += 1;
                best_delta_lost += delta;
            }
            if best_result.sim_won != evaluation.baseline_won && best_result.sim_won.is_some() {
                flips += 1;
            }
        }
    }
    if rounds == 0 {
        return Err("no decided 1v1 rounds with counter scenarios found".into());
    }
    let mean = |sum: f64, count: usize| if count > 0 { sum / count as f64 } else { 0.0 };
    println!("Parsed {parsed} 1v1 replays (skipped {skipped}).");
    println!(
        "Baseline win-probability accuracy: {baseline_correct} / {rounds} = {:.1}%",
        100.0 * baseline_correct as f64 / rounds as f64
    );
    println!(
        "Best of top-3 counter purchases: mean delta {:+.1} pp, flips the simulated winner in {flips} rounds ({:.1}%).",
        mean(best_delta_sum, rounds),
        100.0 * flips as f64 / rounds as f64
    );
    println!(
        "Mean best delta when the recorded side won: {:+.1} pp ({} rounds); lost: {:+.1} pp ({} rounds).",
        mean(best_delta_won, won_rounds),
        won_rounds,
        mean(best_delta_lost, lost_rounds),
        lost_rounds
    );
    println!(
        "Note: deltas are simulator claims about counterfactual purchases, not measured outcomes."
    );
    Ok(())
}
