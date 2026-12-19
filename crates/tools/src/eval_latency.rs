//! Live and Coach latency on large boards.
//!
//! Builds deterministic boards from the bundled catalog, then measures one
//! projected Mechcore duel and a full Coach recommendation at each requested
//! board size. This is a capacity check on one machine, not a win-rate
//! measurement.

use std::hint::black_box;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tb_actions::Decision;
use tb_analysis::live_calc::{LiveSide, SIM_SQUADS_PER_SIDE, UnitId};
use tb_combat::NativeEvaluator;
use tb_combat_api::Evaluator;
use tb_domain::PatchData;
use tb_search::EvalCache;

use crate::Result;

/// Coaching budget used by the desktop app.
const COACH_BUDGET: Duration = Duration::from_secs(5);

/// Squad mix used to fill a synthetic board. Unknown IDs are skipped.
const MIX: &[UnitId] = &[3, 2, 1, 9, 7, 8, 6, 5, 4];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LatencyRow {
    squads: usize,
    squads_per_side: [usize; 2],
    live_median_ms: f64,
    live_p95_ms: f64,
    coach_cold_median_ms: f64,
    coach_cold_p95_ms: f64,
    coach_warm_median_ms: f64,
    coach_warm_p95_ms: f64,
    iterations: usize,
    timeouts: usize,
}

#[derive(Debug, Default)]
struct Samples(Vec<f64>);

impl Samples {
    fn push(&mut self, ms: f64) {
        self.0.push(ms);
    }

    fn median(&self) -> f64 {
        if self.0.is_empty() {
            return 0.0;
        }
        let mut sorted = self.0.clone();
        sorted.sort_by(f64::total_cmp);
        sorted[sorted.len() / 2]
    }

    fn p95(&self) -> f64 {
        if self.0.is_empty() {
            return 0.0;
        }
        let mut sorted = self.0.clone();
        sorted.sort_by(f64::total_cmp);
        let index = ((sorted.len() as f64) * 0.95).ceil() as usize;
        sorted[index.saturating_sub(1).min(sorted.len() - 1)]
    }
}

fn army(patch: &PatchData, squads: usize, level_offset: u8) -> Result<Vec<(UnitId, u32, u8)>> {
    let units: Vec<UnitId> = MIX
        .iter()
        .copied()
        .filter(|id| patch.unit(&id.to_string()).is_some())
        .collect();
    if units.is_empty() {
        return Err("bundled catalog has none of the benchmark units".into());
    }
    Ok((0..squads)
        .map(|index| {
            let level = 1 + (index as u8 + level_offset) % 3;
            (units[index % units.len()], 1, level)
        })
        .collect())
}

fn decision(patch: &PatchData, squads: usize) -> Result<Decision> {
    let own = squads.div_ceil(2);
    let enemy = squads - own;
    if own > SIM_SQUADS_PER_SIDE || enemy > SIM_SQUADS_PER_SIDE {
        return Err(
            format!("{squads} squads exceed the {SIM_SQUADS_PER_SIDE} per side limit").into(),
        );
    }
    let mut own_side = LiveSide::from_army(&army(patch, own, 0)?, None);
    own_side.remaining_supply = Some(600);
    let mut enemy_side = LiveSide::from_army(&army(patch, enemy, 1)?, None);
    enemy_side.remaining_supply = Some(600);
    Decision::from_live(&own_side, &enemy_side, 8, None, Some(3), patch).map_err(Into::into)
}

fn millis(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn measure_live(decision: &Decision, patch: &PatchData, iters: usize) -> Result<Samples> {
    let evaluator = NativeEvaluator;
    let cancel = AtomicBool::new(false);
    let mut projected = decision.clone();
    tb_actions::project_positions(&mut projected, patch)?;
    let mut samples = Samples::default();
    for _ in 0..iters.max(1) {
        let start = Instant::now();
        let outcome = evaluator.evaluate(
            &projected.round,
            &projected.blue,
            &projected.red,
            projected.map_id,
            &cancel,
        )?;
        samples.push(millis(start));
        black_box(outcome);
    }
    Ok(samples)
}

fn measure_coach(
    decision: &Decision,
    patch: &PatchData,
    iters: usize,
    shared: Option<&EvalCache>,
) -> Result<(Samples, usize)> {
    let evaluator = NativeEvaluator;
    let cancel = AtomicBool::new(false);
    let mut samples = Samples::default();
    let mut timeouts = 0;
    if let Some(cache) = shared {
        tb_search::search(&evaluator, cache, decision, patch, &cancel, COACH_BUDGET)?;
    }
    for _ in 0..iters.max(1) {
        let local;
        let cache: &EvalCache = match shared {
            Some(cache) => cache,
            None => {
                local = EvalCache::new();
                &local
            }
        };
        let start = Instant::now();
        let report = tb_search::search(&evaluator, cache, decision, patch, &cancel, COACH_BUDGET)?;
        samples.push(millis(start));
        timeouts += usize::from(report.timed_out);
        if report.rows.len() < 2 {
            eprintln!(
                "board with {} squads returned {} rows{}; the search hit its budget before a full comparison",
                decision
                    .round
                    .players
                    .values()
                    .map(|state| state.units.len())
                    .sum::<usize>(),
                report.rows.len(),
                report
                    .refusal
                    .as_deref()
                    .map(|reason| format!(": {reason}"))
                    .unwrap_or_default()
            );
        }
    }
    Ok((samples, timeouts))
}

pub(crate) fn run(squads: &[usize], iters: usize, out: Option<&Path>) -> Result<()> {
    if squads.is_empty() {
        return Err("pass at least one board size with --squads".into());
    }
    let patch = PatchData::bundled();
    let mut rows = Vec::new();
    for &total in squads {
        let decision = decision(patch, total)?;
        let per_side = [
            decision.round.players[&decision.blue].units.len(),
            decision.round.players[&decision.red].units.len(),
        ];
        let live = measure_live(&decision, patch, iters)?;
        let (cold, timeouts) = measure_coach(&decision, patch, iters, None)?;
        let warm_cache = EvalCache::new();
        let (warm, _) = measure_coach(&decision, patch, iters, Some(&warm_cache))?;
        rows.push(LatencyRow {
            squads: total,
            squads_per_side: per_side,
            live_median_ms: live.median(),
            live_p95_ms: live.p95(),
            coach_cold_median_ms: cold.median(),
            coach_cold_p95_ms: cold.p95(),
            coach_warm_median_ms: warm.median(),
            coach_warm_p95_ms: warm.p95(),
            iterations: iters.max(1),
            timeouts,
        });
    }

    if let Some(path) = out {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(&rows)?)?;
    }

    println!(
        "Tactibellum latency (iters={}, coach budget={}s)",
        iters.max(1),
        COACH_BUDGET.as_secs()
    );
    println!(
        "{:>6}  {:>8}  {:>11}  {:>9}  {:>16}  {:>14}  {:>16}  {:>14}  {:>8}",
        "Squads",
        "Per side",
        "Live median",
        "Live p95",
        "Coach cold med",
        "Coach cold p95",
        "Coach warm med",
        "Coach warm p95",
        "Timeouts"
    );
    for row in &rows {
        println!(
            "{:>6}  {:>8}  {:>10.0}ms  {:>8.0}ms  {:>15.0}ms  {:>13.0}ms  {:>15.0}ms  {:>13.0}ms  {:>8}",
            row.squads,
            format!("{}v{}", row.squads_per_side[0], row.squads_per_side[1]),
            row.live_median_ms,
            row.live_p95_ms,
            row.coach_cold_median_ms,
            row.coach_cold_p95_ms,
            row.coach_warm_median_ms,
            row.coach_warm_p95_ms,
            row.timeouts
        );
    }
    Ok(())
}
