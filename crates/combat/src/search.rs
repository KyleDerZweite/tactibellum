//! Bounded parallel paired coaching search over native combat evaluation.
//!
//! Evaluates a shortlisted set of candidate plays from [`tb_analysis::decision::generate`]
//! against a common set of opponent scenarios (baseline plus inferred opponent purchases
//! when feasible), using an interchangeable [`Evaluator`] (defaulting to [`NativeEvaluator`]
//! over [`crate::fight`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use tb_analysis::coach::{Recommendation, Report, priority};
use tb_analysis::decision::{Decision, Play, generate};
use tb_domain::{PatchData, PlayerRoundState, RoundSnapshot};

const DEFAULT_MAX_CANDIDATES: usize = 6;
const DEFAULT_MAX_ENEMY_PURCHASES: usize = 1;
const DEFAULT_MAX_WORKERS: usize = 4;
const WATCHDOG_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Interchangeable combat evaluator for coaching search.
///
/// Returns `[blue_core_damage, red_core_damage]` (reactor damage taken in blue, red order),
/// matching [`crate::fight`].
pub trait Evaluator: Sync {
    fn evaluate(
        &self,
        round: &RoundSnapshot,
        blue: &str,
        red: &str,
        map_id: Option<i32>,
        cancel: &AtomicBool,
    ) -> Result<[i32; 2], String>;
}

/// Default native evaluator backed by [`crate::adapter::from_snapshot`] and [`crate::fight`].
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeEvaluator;

impl Evaluator for NativeEvaluator {
    fn evaluate(
        &self,
        round: &RoundSnapshot,
        blue: &str,
        red: &str,
        map_id: Option<i32>,
        cancel: &AtomicBool,
    ) -> Result<[i32; 2], String> {
        let layout = crate::adapter::from_snapshot(round, blue, red, map_id)?;
        crate::fight(layout, cancel)
    }
}

/// Configuration for [`search_with`].
#[derive(Debug, Clone, Copy)]
pub struct SearchConfig {
    /// Maximum number of candidate plays to evaluate (always includes the save play).
    pub max_candidates: usize,
    /// Maximum number of inferred opponent purchase scenarios in addition to baseline.
    pub max_enemy_purchases: usize,
    /// Upper bound on worker threads used for parallel evaluation.
    pub max_workers: usize,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            max_candidates: DEFAULT_MAX_CANDIDATES,
            max_enemy_purchases: DEFAULT_MAX_ENEMY_PURCHASES,
            max_workers: DEFAULT_MAX_WORKERS,
        }
    }
}

/// Thread-safe evaluation cache keyed by canonical `serde_json` serialization of the
/// fight inputs.
#[derive(Debug, Default)]
pub struct EvalCache {
    entries: Mutex<HashMap<String, Result<[i32; 2], String>>>,
}

impl EvalCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn key(round: &RoundSnapshot, blue: &str, red: &str, map_id: Option<i32>) -> Option<String> {
        serde_json::to_string(&(blue, red, map_id, round)).ok()
    }

    fn get(&self, key: &str) -> Option<Result<[i32; 2], String>> {
        self.entries
            .lock()
            .ok()
            .and_then(|map| map.get(key).cloned())
    }

    fn insert(&self, key: String, value: Result<[i32; 2], String>) {
        if let Ok(mut map) = self.entries.lock() {
            if map.len() >= 128 {
                map.clear();
            }
            map.insert(key, value);
        }
    }

    pub fn len(&self) -> usize {
        self.entries.lock().map(|m| m.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone)]
struct EnemyScenario {
    label: String,
    enemy_state: PlayerRoundState,
}

/// Run bounded parallel paired coaching search using [`NativeEvaluator`].
pub fn search(
    d: &Decision,
    patch: &PatchData,
    cancel: &AtomicBool,
    budget: Duration,
) -> Result<Report, String> {
    static CACHE: std::sync::LazyLock<EvalCache> = std::sync::LazyLock::new(EvalCache::new);
    search_with(
        d,
        patch,
        cancel,
        budget,
        &NativeEvaluator,
        &CACHE,
        SearchConfig::default(),
    )
}

/// Run bounded parallel paired coaching search with a custom [`Evaluator`], [`EvalCache`],
/// and [`SearchConfig`].
pub fn search_with<E: Evaluator>(
    d: &Decision,
    patch: &PatchData,
    cancel: &AtomicBool,
    budget: Duration,
    evaluator: &E,
    cache: &EvalCache,
    config: SearchConfig,
) -> Result<Report, String> {
    let start = Instant::now();
    let deadline = start.checked_add(budget);

    if budget.is_zero() || cancel.load(Ordering::Acquire) {
        return Ok(Report {
            rows: Vec::new(),
            elapsed_ms: 0,
            evaluated: 0,
            refused: 0,
            timed_out: budget.is_zero(),
            inferred: d.inferred,
        });
    }
    let mut projected = d.clone();
    projected.round.outcome = None;
    tb_analysis::decision::project_positions(&mut projected, patch)?;
    let d = &projected;
    let plays = generate(d, patch)?;
    let candidates = shortlist(d, plays, config.max_candidates.max(1));
    let enemy_id = if d.own_blue { &d.red } else { &d.blue };
    let scenarios = build_enemy_scenarios(d, patch, enemy_id, config.max_enemy_purchases)?;
    let has_inferred_enemy = scenarios.len() > 1;

    // Order tasks scenario-major so baseline finishes across all candidates before
    // inferred enemy scenarios, preserving paired comparisons under tight budgets.
    let mut tasks = Vec::with_capacity(candidates.len() * scenarios.len());
    for scen_idx in 0..scenarios.len() {
        for cand_idx in 0..candidates.len() {
            tasks.push((cand_idx, scen_idx));
        }
    }

    let num_candidates = candidates.len();
    let num_scenarios = scenarios.len();
    let outcomes: Vec<Mutex<Vec<Option<i32>>>> = (0..num_candidates)
        .map(|_| Mutex::new(vec![None; num_scenarios]))
        .collect();

    let worker_failed = AtomicBool::new(false);
    let local_cancel = AtomicBool::new(false);
    let timed_out = AtomicBool::new(false);
    let evaluated = AtomicU32::new(0);
    let refused = AtomicU32::new(0);
    let next_task = AtomicUsize::new(0);
    let done_signal = (Mutex::new(false), Condvar::new());

    let max_workers = config.max_workers.max(1);
    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(max_workers)
        .min(tasks.len());

    std::thread::scope(|scope| {
        // Watchdog propagates external cancellation and enforces the wall-clock deadline
        // even while an individual fight is in progress.
        let watchdog = scope.spawn(|| {
            let (lock, cvar) = &done_signal;
            let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*done {
                if cancel.load(Ordering::Relaxed) {
                    local_cancel.store(true, Ordering::Relaxed);
                    break;
                }
                let wait_for = match deadline {
                    Some(dl) => match dl.checked_duration_since(Instant::now()) {
                        Some(rem) if !rem.is_zero() => rem.min(WATCHDOG_POLL_INTERVAL),
                        _ => {
                            timed_out.store(true, Ordering::Relaxed);
                            local_cancel.store(true, Ordering::Relaxed);
                            break;
                        }
                    },
                    None => WATCHDOG_POLL_INTERVAL,
                };
                let (guard, _) = cvar
                    .wait_timeout(done, wait_for)
                    .unwrap_or_else(|e| e.into_inner());
                done = guard;
            }
        });

        let mut handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            handles.push(scope.spawn(|| {
                loop {
                    if local_cancel.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                        local_cancel.store(true, Ordering::Relaxed);
                        break;
                    }
                    if let Some(dl) = deadline
                        && Instant::now() >= dl
                    {
                        timed_out.store(true, Ordering::Relaxed);
                        local_cancel.store(true, Ordering::Relaxed);
                        break;
                    }

                    let idx = next_task.fetch_add(1, Ordering::Relaxed);
                    let Some(&(cand_idx, scen_idx)) = tasks.get(idx) else {
                        break;
                    };

                    let combined = combine_round(
                        &candidates[cand_idx],
                        enemy_id,
                        &scenarios[scen_idx].enemy_state,
                    );

                    let result = evaluate_cached(
                        evaluator,
                        cache,
                        &combined,
                        &d.blue,
                        &d.red,
                        d.map_id,
                        &local_cancel,
                    );

                    match result {
                        Ok(dmg) => {
                            let margin = margin_for(dmg, d.own_blue);
                            if let Ok(mut row) = outcomes[cand_idx].lock() {
                                row[scen_idx] = Some(margin);
                            }
                            evaluated.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(_) => {
                            if !local_cancel.load(Ordering::Relaxed)
                                && !cancel.load(Ordering::Relaxed)
                            {
                                refused.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                }
            }));
        }

        for handle in handles {
            if handle.join().is_err() {
                local_cancel.store(true, Ordering::Release);
                worker_failed.store(true, Ordering::Release);
            }
        }

        {
            let (lock, cvar) = &done_signal;
            let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
            *done = true;
            cvar.notify_all();
        }
        let _ = watchdog.join();
    });

    if worker_failed.load(Ordering::Acquire) {
        return Err("Combat worker failed".into());
    }
    let rows = aggregate_and_rank(&candidates, &scenarios, &outcomes);

    Ok(Report {
        rows,
        elapsed_ms: elapsed_ms(start),
        evaluated: evaluated.load(Ordering::Relaxed),
        refused: refused.load(Ordering::Relaxed),
        timed_out: timed_out.load(Ordering::Relaxed),
        inferred: d.inferred || has_inferred_enemy,
    })
}

fn shortlist(d: &Decision, plays: Vec<Play>, max_candidates: usize) -> Vec<Play> {
    let mut iter = plays.into_iter();
    let Some(save_play) = iter.next() else {
        return Vec::new();
    };

    let mut rest: Vec<(f64, Play)> = iter
        .map(|play| {
            let score = priority(d, &play);
            let score = if score.is_finite() {
                score
            } else {
                f64::NEG_INFINITY
            };
            (score, play)
        })
        .collect();

    rest.sort_by(|(sa, pa), (sb, pb)| {
        sb.total_cmp(sa)
            .then_with(|| pa.cost.cmp(&pb.cost))
            .then_with(|| pa.label.cmp(&pb.label))
    });

    let mut out = vec![save_play];
    // Try distinct actions before spending the budget on placement variants.
    let mut seen = std::collections::BTreeSet::new();
    let (different, variants): (Vec<_>, Vec<_>) = rest.into_iter().partition(|(_, p)| {
        let units = &p.round.players[d.own_id()].units;
        seen.insert(
            units
                .iter()
                .map(|u| (u.unit_id.clone(), u.level, u.tech_ids.clone()))
                .collect::<Vec<_>>(),
        )
    });
    out.extend(
        different
            .into_iter()
            .chain(variants)
            .take(max_candidates.saturating_sub(1))
            .map(|(_, p)| p),
    );
    out
}

fn build_enemy_scenarios(
    d: &Decision,
    patch: &PatchData,
    enemy_id: &str,
    max_enemy_purchases: usize,
) -> Result<Vec<EnemyScenario>, String> {
    let baseline_state = d
        .round
        .players
        .get(enemy_id)
        .ok_or_else(|| {
            format!(
                "opponent {enemy_id:?} not found in round {}",
                d.round.round_number
            )
        })?
        .clone();

    let mut scenarios = vec![EnemyScenario {
        label: "baseline".to_owned(),
        enemy_state: baseline_state,
    }];

    if max_enemy_purchases == 0 {
        return Ok(scenarios);
    }

    let enemy_decision = Decision {
        round: d.round.clone(),
        blue: d.blue.clone(),
        red: d.red.clone(),
        map_id: d.map_id,
        loadouts: d.loadouts.clone(),
        own_blue: !d.own_blue,
        supply: infer_enemy_supply(d, enemy_id),
        slots: d.slots.max(1),
        inferred: true,
    };

    let Ok(enemy_plays) = generate(&enemy_decision, patch) else {
        return Ok(scenarios);
    };

    // Skip index 0 (the opponent's save play, which is already covered by `baseline`).
    let mut scored: Vec<(f64, Play)> = enemy_plays
        .into_iter()
        .skip(1)
        .map(|play| {
            let score = tb_analysis::coach::opponent_priority(&enemy_decision, &play);
            let score = if score.is_finite() {
                score
            } else {
                f64::NEG_INFINITY
            };
            (score, play)
        })
        .collect();

    scored.sort_by(|(sa, pa), (sb, pb)| {
        sb.total_cmp(sa)
            .then_with(|| pa.cost.cmp(&pb.cost))
            .then_with(|| pa.label.cmp(&pb.label))
    });

    for (_, play) in scored.into_iter().take(max_enemy_purchases) {
        if let Some(enemy_state) = play.round.players.get(enemy_id) {
            scenarios.push(EnemyScenario {
                label: format!("enemy: {}", play.label),
                enemy_state: enemy_state.clone(),
            });
        }
    }

    Ok(scenarios)
}

fn infer_enemy_supply(d: &Decision, enemy_id: &str) -> u32 {
    if let Some(enemy) = d.round.players.get(enemy_id) {
        if let Some(avail) = enemy
            .supply_available
            .filter(|v| v.is_finite() && *v >= 0.0)
        {
            return avail.round() as u32;
        }
        if let Some(ckpt) = enemy
            .checkpoint_supply
            .filter(|v| v.is_finite() && *v > 0.0)
        {
            let rem = (ckpt - enemy.supply_spent.max(0.0)).max(0.0);
            if rem > 0.0 {
                return rem.round() as u32;
            }
        }
    }
    d.supply
}

fn combine_round(own_play: &Play, enemy_id: &str, enemy_state: &PlayerRoundState) -> RoundSnapshot {
    let mut round = own_play.round.clone();
    round
        .players
        .insert(enemy_id.to_owned(), enemy_state.clone());
    round
}

fn evaluate_cached<E: Evaluator>(
    evaluator: &E,
    cache: &EvalCache,
    round: &RoundSnapshot,
    blue: &str,
    red: &str,
    map_id: Option<i32>,
    cancel: &AtomicBool,
) -> Result<[i32; 2], String> {
    let key = EvalCache::key(round, blue, red, map_id);
    if let Some(k) = key.as_deref()
        && let Some(hit) = cache.get(k)
    {
        return hit;
    }

    let result = evaluator.evaluate(round, blue, red, map_id, cancel);

    // Never poison the cache with a cancellation error.
    if !cancel.load(Ordering::Relaxed)
        && let Some(k) = key
    {
        cache.insert(k, result.clone());
    }

    result
}

/// Reactor damage margin from the acting player's perspective.
/// Positive means the acting player dealt more reactor damage than taken (win).
fn margin_for(damage: [i32; 2], own_blue: bool) -> i32 {
    if own_blue {
        damage[1].saturating_sub(damage[0])
    } else {
        damage[0].saturating_sub(damage[1])
    }
}

fn aggregate_and_rank(
    candidates: &[Play],
    scenarios: &[EnemyScenario],
    outcomes: &[Mutex<Vec<Option<i32>>>],
) -> Vec<Recommendation> {
    // Include only plays that completed the baseline and compare every row
    // on exactly the same scenarios. A refusal is never a loss or draw.
    let complete = outcomes
        .iter()
        .enumerate()
        .filter_map(|(i, row)| row.lock().ok()?.first()?.as_ref().map(|_| i))
        .collect::<Vec<_>>();
    if complete.first() != Some(&0) {
        return Vec::new();
    }
    let shared = (0..scenarios.len())
        .map(|j| {
            complete
                .iter()
                .all(|&i| outcomes[i].lock().is_ok_and(|row| row[j].is_some()))
        })
        .collect::<Vec<_>>();
    let mut rows = Vec::with_capacity(candidates.len());

    for (cand_idx, play) in candidates.iter().enumerate() {
        if !complete.contains(&cand_idx) {
            continue;
        }
        let guard = outcomes[cand_idx].lock().unwrap_or_else(|e| e.into_inner());
        let mut sum: i64 = 0;
        let mut trials: u32 = 0;
        let mut wins: u32 = 0;
        let mut worst: Option<(i32, usize)> = None;

        for (scen_idx, margin_opt) in guard.iter().enumerate() {
            if !shared[scen_idx] {
                continue;
            }
            let Some(&margin) = margin_opt.as_ref() else {
                continue;
            };
            sum += i64::from(margin);
            trials += 1;
            if margin > 0 {
                wins += 1;
            }
            if worst.is_none_or(|(w, _)| margin < w) {
                worst = Some((margin, scen_idx));
            }
        }

        if trials == 0 {
            continue;
        }

        let (worst_margin, worst_scen_idx) = worst.unwrap_or((0, 0));
        let scen_label = scenarios
            .get(worst_scen_idx)
            .map(|s| s.label.as_str())
            .unwrap_or("baseline");
        let downside = format_downside(scen_label, worst_margin);

        rows.push(Recommendation {
            label: play.label.clone(),
            cost: play.cost,
            mean_margin: sum as f64 / f64::from(trials),
            worst_margin,
            wins,
            trials,
            downside,
        });
    }

    rows.sort_by(|a, b| {
        b.mean_margin
            .total_cmp(&a.mean_margin)
            .then_with(|| b.worst_margin.cmp(&a.worst_margin))
            .then_with(|| b.wins.cmp(&a.wins))
            .then_with(|| a.cost.cmp(&b.cost))
            .then_with(|| a.label.cmp(&b.label))
    });

    rows
}

fn format_downside(scenario_label: &str, worst_margin: i32) -> String {
    if worst_margin < 0 {
        format!("{scenario_label} ({worst_margin} HP)")
    } else if worst_margin == 0 {
        format!("{scenario_label} (draw)")
    } else {
        format!("{scenario_label} (+{worst_margin} HP)")
    }
}

fn elapsed_ms(start: Instant) -> u64 {
    start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn empty_player(id: &str, supply: f64) -> PlayerRoundState {
        PlayerRoundState {
            player_id: id.to_owned(),
            specialist_id: None,
            active_officer_ids: Vec::new(),
            supply_spent: 0.0,
            checkpoint_supply: Some(supply),
            supply_available: Some(supply),
            estimated_army_value: 0.0,
            deployments_used: 0,
            reactor_hp: Some(4000),
            unlocked_units: Vec::new(),
            active_spells: Vec::new(),
            tower_upgrades: Vec::new(),
            devices: Vec::new(),
            units: Vec::new(),
            removed_units: Vec::new(),
            actions: Vec::new(),
        }
    }

    fn sample_round() -> RoundSnapshot {
        let mut players = BTreeMap::new();
        players.insert("blue".to_owned(), empty_player("blue", 400.0));
        players.insert("red".to_owned(), empty_player("red", 400.0));
        RoundSnapshot {
            round_number: 1,
            players,
            outcome: None,
        }
    }

    struct CountingEvaluator {
        calls: AtomicU32,
        delay: Duration,
        fail: bool,
    }

    impl Evaluator for CountingEvaluator {
        fn evaluate(
            &self,
            round: &RoundSnapshot,
            blue: &str,
            red: &str,
            _map_id: Option<i32>,
            cancel: &AtomicBool,
        ) -> Result<[i32; 2], String> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            if !self.delay.is_zero() {
                let start = Instant::now();
                while start.elapsed() < self.delay {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("cancelled".to_owned());
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            if self.fail {
                return Err("refused layout".to_owned());
            }
            let blue_units = round
                .players
                .get(blue)
                .map(|p| p.units.len() as i32)
                .unwrap_or(0);
            let red_units = round
                .players
                .get(red)
                .map(|p| p.units.len() as i32)
                .unwrap_or(0);
            let diff = (blue_units - red_units) * 100;
            if diff >= 0 {
                Ok([0, diff])
            } else {
                Ok([-diff, 0])
            }
        }
    }

    #[test]
    fn freehand_live_positions_reach_the_native_engine() {
        use tb_analysis::live_calc::LiveSide;
        let patch = PatchData::bundled();
        let mut own = LiveSide::from_army(&[(15, 1, 1)], None);
        own.squads[0].position = Some((-7., -141.));
        let mut enemy = LiveSide::from_army(&[(10, 1, 1)], None);
        enemy.squads[0].position = Some((21., 63.));
        let mut d = Decision::from_live(&own, &enemy, 1, None, Some(2), patch).unwrap();
        tb_analysis::decision::project_positions(&mut d, patch).unwrap();
        NativeEvaluator
            .evaluate(&d.round, &d.blue, &d.red, None, &AtomicBool::new(false))
            .unwrap();
    }

    #[test]
    fn margin_sign_respects_side() {
        // Blue took 300, red took 0 -> blue lost by 300, red won by 300.
        assert_eq!(margin_for([300, 0], true), -300);
        assert_eq!(margin_for([300, 0], false), 300);
        assert_eq!(margin_for([0, 250], true), 250);
        assert_eq!(margin_for([0, 250], false), -250);
    }

    #[test]
    fn ranking_orders_by_mean_margin_then_worst_case_then_cost() {
        let round = sample_round();
        let candidates = vec![
            Play {
                label: "risky".to_owned(),
                cost: 200,
                round: round.clone(),
            },
            Play {
                label: "steady".to_owned(),
                cost: 200,
                round: round.clone(),
            },
            Play {
                label: "best".to_owned(),
                cost: 300,
                round: round.clone(),
            },
            Play {
                label: "steady_cheap".to_owned(),
                cost: 100,
                round,
            },
        ];
        let scenarios = vec![
            EnemyScenario {
                label: "baseline".to_owned(),
                enemy_state: empty_player("red", 400.0),
            },
            EnemyScenario {
                label: "enemy: flank".to_owned(),
                enemy_state: empty_player("red", 200.0),
            },
        ];
        // risky: mean 100, worst -200
        // steady: mean 100, worst 0, cost 200
        // best: mean 250, worst 100
        // steady_cheap: mean 100, worst 0, cost 100
        let outcomes = vec![
            Mutex::new(vec![Some(400), Some(-200)]),
            Mutex::new(vec![Some(200), Some(0)]),
            Mutex::new(vec![Some(400), Some(100)]),
            Mutex::new(vec![Some(200), Some(0)]),
        ];

        let rows = aggregate_and_rank(&candidates, &scenarios, &outcomes);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, vec!["best", "steady_cheap", "steady", "risky"]);
        assert_eq!(rows[0].mean_margin, 250.0);
        assert_eq!(rows[0].worst_margin, 100);
        assert_eq!(rows[0].wins, 2);
        assert_eq!(rows[0].trials, 2);
        assert_eq!(rows[3].downside, "enemy: flank (-200 HP)");
        outcomes[1].lock().unwrap()[1] = None;
        let paired = aggregate_and_rank(&candidates, &scenarios, &outcomes);
        assert!(paired.iter().all(|row| row.trials == 1));
        outcomes[0].lock().unwrap()[0] = None;
        assert!(aggregate_and_rank(&candidates, &scenarios, &outcomes).is_empty());
    }

    #[test]
    fn cache_avoids_duplicate_evaluations() {
        let round = sample_round();
        let eval = CountingEvaluator {
            calls: AtomicU32::new(0),
            delay: Duration::ZERO,
            fail: false,
        };
        let cache = EvalCache::new();
        let cancel = AtomicBool::new(false);

        let first = evaluate_cached(&eval, &cache, &round, "blue", "red", Some(1), &cancel);
        let second = evaluate_cached(&eval, &cache, &round, "blue", "red", Some(1), &cancel);

        assert_eq!(first, Ok([0, 0]));
        assert_eq!(second, Ok([0, 0]));
        assert_eq!(eval.calls.load(Ordering::Relaxed), 1);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn cancelled_evaluation_is_not_cached() {
        let round = sample_round();
        let eval = CountingEvaluator {
            calls: AtomicU32::new(0),
            delay: Duration::from_millis(50),
            fail: false,
        };
        let cache = EvalCache::new();
        let cancel = AtomicBool::new(true);

        let res = evaluate_cached(&eval, &cache, &round, "blue", "red", Some(1), &cancel);
        assert!(res.is_err());
        assert!(cache.is_empty());
    }

    #[test]
    fn zero_budget_returns_timed_out_immediately() {
        let d = Decision {
            round: sample_round(),
            blue: "blue".to_owned(),
            red: "red".to_owned(),
            map_id: Some(1001),
            loadouts: None,
            own_blue: true,
            supply: 200,
            slots: 2,
            inferred: false,
        };
        let patch = PatchData::bundled();
        let eval = CountingEvaluator {
            calls: AtomicU32::new(0),
            delay: Duration::ZERO,
            fail: false,
        };
        let cache = EvalCache::new();
        let cancel = AtomicBool::new(false);

        let report = search_with(
            &d,
            patch,
            &cancel,
            Duration::ZERO,
            &eval,
            &cache,
            SearchConfig::default(),
        )
        .unwrap();

        assert!(report.timed_out);
        assert_eq!(report.evaluated, 0);
        assert_eq!(eval.calls.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn refused_evaluations_increment_refused_count() {
        let d = Decision {
            round: sample_round(),
            blue: "blue".to_owned(),
            red: "red".to_owned(),
            map_id: Some(1001),
            loadouts: None,
            own_blue: true,
            supply: 200,
            slots: 2,
            inferred: false,
        };
        let patch = PatchData::bundled();
        let eval = CountingEvaluator {
            calls: AtomicU32::new(0),
            delay: Duration::ZERO,
            fail: true,
        };
        let cache = EvalCache::new();
        let cancel = AtomicBool::new(false);

        let report = search_with(
            &d,
            patch,
            &cancel,
            Duration::from_secs(2),
            &eval,
            &cache,
            SearchConfig {
                max_candidates: 2,
                max_enemy_purchases: 0,
                max_workers: 2,
            },
        )
        .unwrap();

        assert!(!report.timed_out);
        assert_eq!(report.evaluated, 0);
        assert!(report.refused >= 1);
    }
}
