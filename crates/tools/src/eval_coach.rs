//! Stress projected boards with fixed additional resources. Never use these
//! counterfactual results as labels for unseen purchases.
use super::Result;
use flate2::read::MultiGzDecoder;
use serde::Deserialize;
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
    sync::atomic::AtomicBool,
    time::Duration,
};
use tb_actions::{Decision, Play, generate};
use tb_analysis::SurrogateModel;
use tb_combat::NativeEvaluator;
use tb_combat_api::Evaluator;
use tb_domain::{FightResult, PatchData, RoundSnapshot};
use tb_inference::{opponent_priority, priority};
use tb_search::search;

#[derive(Deserialize)]
struct Row {
    build: String,
    mode: Option<String>,
    map_id: Option<String>,
    snapshot: RoundSnapshot,
    layout: Option<tb_combat::Deployment>,
}

fn scenario(
    mut round: RoundSnapshot,
    layout: Option<tb_combat::Deployment>,
    map_id: Option<String>,
) -> Decision {
    round.outcome = None;
    // Older archives retained only the first target in the snapshot.
    // Recover the remaining points from the same deployment, never an outcome.
    if let Some(layout) = layout
        && let Ok(record) = layout.snapshot()
    {
        for (seat, side) in [("0", "blue"), ("1", "red")] {
            if let Some(player) = round.players.get_mut(seat) {
                for (spell, source) in player
                    .active_spells
                    .iter_mut()
                    .zip(&record.players[side].active_spells)
                {
                    if spell.id == source.id
                        && spell.position == source.position
                        && spell.additional_positions.is_empty()
                    {
                        spell
                            .additional_positions
                            .clone_from(&source.additional_positions);
                    }
                }
            }
        }
    }
    for player in round.players.values_mut() {
        player.actions.clear();
        player.supply_available = Some(400.0);
        player.supply_spent = 0.0;
    }
    Decision {
        round,
        blue: "0".into(),
        red: "1".into(),
        availability: tb_actions::Availability {
            full_xp: Some(Vec::new()),
            ..Default::default()
        },
        loadouts: Some(Default::default()),
        own_blue: true,
        map_id: map_id.and_then(|s| s.parse().ok()),
        slots: 2,
        supply: 400,
        inferred: true,
    }
}

#[derive(Deserialize)]
struct Opening {
    episode: u32,
    split: Split,
    #[serde(flatten)]
    row: Row,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Split {
    Train,
    Test,
}

/// Each line is a previously revealed position. Never emit player or source IDs.
pub fn matrices() -> Result<()> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Opening {
            episode,
            split,
            row,
        } = serde_json::from_str(&line?)?;
        if row.build != "2386" || row.mode.as_deref() != Some("1v1") {
            return Err("expected a 2386 duel".into());
        }
        let d = scenario(row.snapshot, row.layout, row.map_id);
        let round = d.round.round_number;
        let mut game = duel(d, PatchData::bundled())?;
        game["schema"] = "payoff/v1".into();
        game["build"] = "2386".into();
        game["battle"] = episode.to_string().into();
        game["split"] = serde_json::to_value(split)?;
        game["round"] = round.into();
        game["engine_revision"] = tb_combat::REVISION.into();
        serde_json::to_writer(&mut out, &game)?;
        writeln!(out)?;
    }
    Ok(())
}

pub fn run(
    input: &Path,
    limit: usize,
    self_play: bool,
    benchmark: bool,
    rounds: &[u32],
) -> Result<()> {
    let patch = PatchData::bundled();
    let mut pending = rounds
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    if pending.len() > limit {
        return Err("increase --limit to cover selected rounds".into());
    }
    let mut times = vec![];
    let (
        mut improved,
        mut expired,
        mut failed,
        mut refused,
        mut paired,
        mut labelled,
        mut correct,
        mut brier,
    ) = (0, 0, 0, 0, 0, 0, 0, 0.0);
    let model = SurrogateModel::baseline();
    for line in BufReader::new(MultiGzDecoder::new(File::open(input)?)).lines() {
        let row: Row = serde_json::from_str(&line?)?;
        if row.build != "2386" || row.mode.as_deref() != Some("1v1") {
            continue;
        }
        let mut round = row.snapshot;
        let result = round.outcome.take().and_then(|o| o.player("0")?.result);
        if let Some(r @ (FightResult::Win | FightResult::Lose)) = result
            && let Some((p, _)) = model.predict_round_win(&round, "0", "1", patch)
        {
            labelled += 1;
            let win = r == FightResult::Win;
            correct += usize::from((p >= 0.5) == win);
            brier += (p - f64::from(win)).powi(2);
        }
        if times.len() + failed >= limit
            || (!rounds.is_empty() && !pending.remove(&round.round_number))
        {
            continue;
        }
        let d = scenario(round, row.layout, row.map_id);
        let cancel = AtomicBool::new(false);
        if benchmark {
            benchmark_search(&d, patch, &cancel)?;
        }
        let report = match search(
            &NativeEvaluator,
            &tb_search::EvalCache::new(),
            &d,
            patch,
            &cancel,
            Duration::from_secs(5),
        ) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("Search rejected: {e}");
                failed += 1;
                continue;
            }
        };
        times.push(report.elapsed_ms);
        expired += usize::from(report.timed_out);
        refused += report.refused;
        if let Some(save) = report.rows.iter().find(|r| r.label == "Save")
            && report.rows.len() > 1
        {
            paired += 1;
            improved += usize::from(report.rows[0].mean_margin > save.mean_margin);
        }
        println!(
            "round={} ms={} trials={} rows={} best={:?}",
            d.round.round_number,
            report.elapsed_ms,
            report.evaluated,
            report.rows.len(),
            report.rows.first().map(|r| (&r.label, r.mean_margin))
        );
        if self_play && let Err(reason) = duel(d, patch) {
            return Err(format!("Restricted game unavailable: {reason}").into());
        }
    }
    if !pending.is_empty() {
        return Err(format!("missing requested rounds {pending:?}").into());
    }
    if labelled == 0 {
        return Err("no labelled build 2386 rounds".into());
    }
    times.sort_unstable();
    println!(
        "surrogate {correct}/{labelled} Brier {:.4}",
        brier / labelled as f64
    );
    if !times.is_empty() {
        println!(
            "searches={} rejected={failed} paired={paired} beat_save={improved} expired={expired} refused={refused} p50={}ms p95={}ms",
            times.len(),
            times[(times.len() - 1) / 2],
            times[(times.len() * 95).div_ceil(100) - 1]
        );
    }
    if failed > 0 || (limit > 0 && paired == 0) {
        return Err("incomplete coaching benchmark".into());
    }
    Ok(())
}

// Restricted simultaneous game. Each seat can save or use a shortlisted
// response. Best responses to historical frequencies approximate mixed play.
fn duel(mut d: Decision, patch: &PatchData) -> Result<serde_json::Value> {
    tb_actions::project_positions(&mut d, patch)?;
    let shortlist = |d: &Decision, score: fn(&Decision, &Play) -> f64| -> Result<Vec<Play>> {
        let mut plays = generate(d, patch)?;
        plays[1..].sort_by(|a, b| score(d, b).total_cmp(&score(d, a)));
        plays.truncate(3);
        Ok(plays)
    };
    tb_combat::shop::resolve(&mut d, patch)?;
    let us = shortlist(&d, priority)?;
    d.own_blue = false;
    tb_combat::shop::resolve(&mut d, patch)?;
    let them = shortlist(&d, opponent_priority)?;
    let mut matrix = vec![vec![0.; them.len()]; us.len()];
    for (i, a) in us.iter().enumerate() {
        for (j, b) in them.iter().enumerate() {
            let mut board = a.round.clone();
            board
                .players
                .insert(d.red.clone(), b.round.players[&d.red].clone());
            let [blue, red] = NativeEvaluator.evaluate(
                &board,
                &d.blue,
                &d.red,
                d.map_id,
                &AtomicBool::new(false),
            )?;
            matrix[i][j] = f64::from(red - blue);
        }
    }
    let (low, high) = bounds(&matrix, 256);
    eprintln!(
        "restricted self-play {}x{} margin bounds [{low:.1}, {high:.1}] HP",
        us.len(),
        them.len()
    );
    Ok(serde_json::json!({
        "matrix": matrix,
        "own_actions": us.iter().map(|p| &p.label).collect::<Vec<_>>(),
        "enemy_actions": them.iter().map(|p| &p.label).collect::<Vec<_>>(),
        "extra_supply": d.supply,
        "slots": d.slots,
    }))
}

fn bounds(matrix: &[Vec<f64>], steps: usize) -> (f64, f64) {
    let mut rows = vec![0.; matrix.len()];
    let mut cols = vec![0.; matrix[0].len()];
    let (mut a, mut b) = (0, 0);
    for _ in 0..steps {
        for (i, r) in rows.iter_mut().enumerate() {
            *r += matrix[i][b];
        }
        for (j, c) in cols.iter_mut().enumerate() {
            *c += matrix[a][j];
        }
        a = (0..rows.len())
            .max_by(|&i, &j| rows[i].total_cmp(&rows[j]))
            .unwrap();
        b = (0..cols.len())
            .min_by(|&i, &j| cols[i].total_cmp(&cols[j]))
            .unwrap();
    }
    (cols[b] / steps as f64, rows[a] / steps as f64)
}

#[test]
fn self_play_bounds_contain_the_mixed_value() {
    let (lo, hi) = bounds(&[vec![1., -1.], vec![-1., 1.]], 1024);
    assert!(lo <= 0. && hi >= 0. && hi - lo < 0.1);
}

fn benchmark_search(d: &Decision, patch: &PatchData, cancel: &AtomicBool) -> Result<()> {
    use tb_search::{EvalCache, SearchConfig, search_with};
    let run = |max_workers, cache: &EvalCache| {
        search_with(
            d,
            patch,
            cancel,
            Duration::from_secs(120),
            &NativeEvaluator,
            cache,
            SearchConfig {
                max_workers,
                ..Default::default()
            },
        )
    };
    let serial = run(1, &EvalCache::new())?;
    let cache = EvalCache::new();
    let parallel = run(4, &cache)?;
    let warm = run(4, &cache)?;
    if warm.cache_hits != warm.evaluated + warm.refused {
        return Err("warm cache miss".into());
    }
    for result in [&serial, &parallel, &warm] {
        if result.timed_out
            || result.refused != 0
            || result.rows.len() < 2
            || result.rows != serial.rows
            || result.evaluated != serial.evaluated
        {
            return Err(format!("round {} incomplete or inconsistent benchmark: {} evaluated, {} refused, {:?}, timeout={}",d.round.round_number,result.evaluated,result.refused,result.refusal,result.timed_out).into());
        }
    }
    println!(
        "benchmark fights={} serial_ms={} parallel_ms={} warm_ms={} cached={}",
        serial.evaluated,
        serial.elapsed_ms,
        parallel.elapsed_ms,
        warm.elapsed_ms,
        cache.len()
    );
    Ok(())
}
