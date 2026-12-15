use std::fs;
use std::path::Path;

use tb_analysis::{SimConfig, simulate_round};
use tb_domain::catalog::UnitReferenceData;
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

    let (patch, refs) = (PatchData::bundled(), UnitReferenceData::bundled());
    let (mut parsed, mut skipped) = (0usize, 0usize);
    let (mut correct, mut total, mut undecided) = (0usize, 0usize, 0usize);
    let (mut spent, mut slowest) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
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
            let actual = match (result(p0), result(p1)) {
                (Some(FightResult::Win), Some(FightResult::Lose)) => 0,
                (Some(FightResult::Lose), Some(FightResult::Win)) => 1,
                _ => continue,
            };
            let started = std::time::Instant::now();
            let outcome = simulate_round(round, p0, p1, patch, refs, SimConfig::default());
            let took = started.elapsed();
            spent += took;
            slowest = slowest.max(took);
            total += 1;
            match outcome.winner {
                Some(w) if w == actual => correct += 1,
                None => undecided += 1,
                _ => {}
            }
        }
    }
    if total == 0 {
        return Err("no decided 1v1 fight rounds found".into());
    }
    println!("Parsed {parsed} 1v1 replays (skipped {skipped}).");
    println!(
        "Round-winner accuracy: {correct} / {total} = {:.1}% ({undecided} simulated draws or timeouts counted as wrong).",
        100.0 * correct as f64 / total as f64
    );
    println!(
        "Simulation time per fight: {:.2} ms mean, {:.2} ms slowest.",
        1000.0 * spent.as_secs_f64() / total as f64,
        1000.0 * slowest.as_secs_f64()
    );
    Ok(())
}
