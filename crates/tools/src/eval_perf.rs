//! Reproducible performance benchmark for Tactibellum's core and UI pipelines.

use std::collections::BTreeMap;
use std::fs;
use std::hint::black_box;
use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tb_analysis::SurrogateModel;
use tb_analysis::live_calc::ReplayMatchupIndex;
use tb_analysis::sim::{SimConfig, simulate_round};
use tb_domain::catalog::UnitReferenceData;
use tb_domain::{MatchSnapshot, PatchData};
use tb_ui::viewmodel::{
    MatchSummaryVM, build_board_units, build_match_context, build_round_vms, build_tactics_vm,
    compute_dashboard_kpis, compute_opening_heatmap, compute_specialist_stats, compute_unit_stats,
    compute_unit_tiers, opening_placement_units, resolve_own_player_index,
};

use crate::Result;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MetricResult {
    name: String,
    median_ms: f64,
    p95_ms: f64,
    min_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PerfReport {
    corpus_size: usize,
    iters: usize,
    metrics: Vec<MetricResult>,
}

fn measure<F: FnMut()>(name: &str, iters: usize, mut f: F) -> MetricResult {
    // Warmup
    f();
    let mut samples = Vec::with_capacity(iters.max(1));
    for _ in 0..iters.max(1) {
        let start = Instant::now();
        f();
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(f64::total_cmp);
    let mid = samples.len() / 2;
    let median_ms = samples[mid];
    let p95_idx = ((samples.len() as f64) * 0.95).ceil() as usize;
    let p95_ms = samples[p95_idx.saturating_sub(1).min(samples.len() - 1)];
    let min_ms = samples[0];
    MetricResult {
        name: name.to_owned(),
        median_ms,
        p95_ms,
        min_ms,
    }
}

pub fn run(
    replay_dir: &Path,
    corpus_size: usize,
    iters: usize,
    out: Option<&Path>,
    baseline: Option<&Path>,
) -> Result<()> {
    let patch = PatchData::bundled();
    let refs = UnitReferenceData::bundled();

    let mut raw_files: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in fs::read_dir(replay_dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("grbr") {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("replay.grbr")
                .to_owned();
            raw_files.push((name, fs::read(&path)?));
        }
    }
    raw_files.sort_by(|a, b| a.0.cmp(&b.0));
    if raw_files.is_empty() {
        return Err(format!("no .grbr files found in {}", replay_dir.display()).into());
    }

    let mut base_snapshots: Vec<(String, MatchSnapshot)> = Vec::new();
    for (name, bytes) in &raw_files {
        if let Ok(snap) = tb_grbr::parse_replay(bytes, name, Some(patch)) {
            base_snapshots.push((name.clone(), snap));
        }
    }
    if base_snapshots.is_empty() {
        return Err("no build-compatible replays parsed".into());
    }

    // Build a realistic corpus of `corpus_size` snapshots by cycling the parsed fixtures.
    let mut corpus: Vec<MatchSnapshot> = Vec::with_capacity(corpus_size);
    for i in 0..corpus_size {
        let (_, base) = &base_snapshots[i % base_snapshots.len()];
        let mut snap = base.clone();
        snap.meta.battle_id = Some(format!("bench-{i:04}"));
        corpus.push(snap);
    }
    let corpus_refs: Vec<&MatchSnapshot> = corpus.iter().collect();

    // Pick a 1v1 replay for single-match and sim benchmarks.
    let (ranked_name, ranked_bytes) = raw_files
        .iter()
        .find(|(n, _)| n.contains("ranked"))
        .unwrap_or(&raw_files[0]);
    let ranked_snap = corpus
        .iter()
        .find(|s| s.meta.players.len() == 2 && !s.rounds.is_empty())
        .unwrap_or(&corpus[0]);
    let pref_player = ranked_snap
        .meta
        .players
        .first()
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let own_idx = resolve_own_player_index(ranked_snap, &pref_player);
    let baseline_model = SurrogateModel::baseline();

    // Pre-build summaries for Analytics view benchmark.
    let now = 1_750_000_000u64;
    let summaries: Vec<MatchSummaryVM> = corpus
        .iter()
        .enumerate()
        .map(|(i, snap)| {
            MatchSummaryVM::from_snapshot(format!("match-{i}"), snap, Some(now), now, &pref_player)
        })
        .collect();

    let mut metrics = Vec::new();

    // 1. Parse a single .grbr replay
    metrics.push(measure("parse_replay", iters, || {
        let snap = tb_grbr::parse_replay(ranked_bytes, ranked_name, Some(patch)).unwrap();
        black_box(snap);
    }));

    // 2. Hydrate corpus summaries + dashboard KPIs
    metrics.push(measure("hydrate_corpus_summaries", iters, || {
        let out: Vec<MatchSummaryVM> = corpus
            .iter()
            .enumerate()
            .map(|(i, snap)| {
                MatchSummaryVM::from_snapshot(
                    format!("match-{i}"),
                    snap,
                    Some(now),
                    now,
                    &pref_player,
                )
            })
            .collect();
        let kpis = compute_dashboard_kpis(&out);
        black_box((out, kpis));
    }));

    // 3. Build ReplayMatchupIndex across corpus
    metrics.push(measure("replay_matchup_index", iters, || {
        let idx = ReplayMatchupIndex::from_snapshots(corpus.iter());
        black_box(idx);
    }));

    // 4. Analytics cold surrogate fit (the primary Analytics bottleneck)
    metrics.push(measure("analytics_surrogate_fit", iters.min(3), || {
        let fit = SurrogateModel::fit(&corpus_refs);
        black_box(fit);
    }));

    // 5. Analytics view aggregates (units, tiers, specialists, opening heatmap)
    metrics.push(measure("analytics_open_view", iters, || {
        let units = compute_unit_stats(&summaries);
        let tiers = compute_unit_tiers(&units);
        let specs = compute_specialist_stats(&summaries);
        let placement_units = opening_placement_units(&corpus);
        let heatmap = compute_opening_heatmap(&corpus, None, false);
        black_box((units, tiers, specs, placement_units, heatmap));
    }));

    // 6. Match open (rounds, board, tactics, context, win-probability curve)
    let empty_loadout = BTreeMap::new();
    let display_name = |name: &str| name.to_owned();
    metrics.push(measure("match_open", iters, || {
        let curve = baseline_model.predict_match_curve(ranked_snap, own_idx);
        let rounds = build_round_vms(ranked_snap, own_idx, &curve);
        let round_idx = ranked_snap.rounds.len().saturating_sub(1);
        let board = build_board_units(ranked_snap, round_idx, own_idx, display_name);
        let tactics = build_tactics_vm(
            ranked_snap,
            &ranked_snap.rounds[round_idx],
            own_idx,
            false,
            &empty_loadout,
            display_name,
        );
        let ctx = build_match_context(ranked_snap, round_idx, display_name);
        black_box((rounds, board, tactics, ctx, curve));
    }));

    // 7. Single late-game fight simulation
    let sim_round = ranked_snap.rounds.last().unwrap();
    let p0_id = ranked_snap.meta.players[0].id.as_str();
    let p1_id = ranked_snap.meta.players[1].id.as_str();
    metrics.push(measure("sim_round", iters * 2, || {
        let outcome = simulate_round(sim_round, p0_id, p1_id, patch, refs, SimConfig::default());
        black_box(outcome);
    }));

    let report = PerfReport {
        corpus_size,
        iters,
        metrics,
    };

    if let Some(out_path) = out {
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(out_path, serde_json::to_string_pretty(&report)?)?;
    }

    let base_map: BTreeMap<String, f64> = if let Some(base_path) = baseline {
        let base: PerfReport = serde_json::from_str(&fs::read_to_string(base_path)?)?;
        base.metrics
            .into_iter()
            .map(|m| (m.name, m.median_ms))
            .collect()
    } else {
        BTreeMap::new()
    };

    println!(
        "Tactibellum Performance Eval (corpus={}, iters={})",
        report.corpus_size, report.iters
    );
    println!(
        "{:<28} {:>10} {:>10} {:>10} {:>12}",
        "Metric", "Median ms", "p95 ms", "Min ms", "vs Baseline"
    );
    println!("{}", "-".repeat(74));

    let mut deltas = Vec::new();
    for m in &report.metrics {
        let delta_str = if let Some(&base_ms) = base_map.get(&m.name) {
            if base_ms > 0.0 {
                let pct = ((base_ms - m.median_ms) / base_ms) * 100.0;
                deltas.push(pct);
                format!("{pct:+.1}%")
            } else {
                "—".to_owned()
            }
        } else {
            "—".to_owned()
        };
        println!(
            "{:<28} {:>10.2} {:>10.2} {:>10.2} {:>12}",
            m.name, m.median_ms, m.p95_ms, m.min_ms, delta_str
        );
    }

    if !deltas.is_empty() {
        let avg = deltas.iter().sum::<f64>() / deltas.len() as f64;
        println!("{}", "-".repeat(74));
        println!(
            "Average improvement across {} metrics: {:+.1}%",
            deltas.len(),
            avg
        );
    }

    Ok(())
}
