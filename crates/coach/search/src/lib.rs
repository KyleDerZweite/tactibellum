//! Bounded parallel paired coaching search over native combat evaluation.
//!
//! Evaluates a shortlisted set of candidate plays from [`tb_actions::generate`]
//! against a common set of opponent scenarios (baseline plus inferred opponent purchases
//! when feasible), using an interchangeable [`Evaluator`] and seat-specific shop.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use tb_actions::{Decision, Play, generate};
use tb_domain::{PatchData, PlayerRoundState, RoundSnapshot, Text, msg, text};
mod report;
pub use report::{Recommendation, Report};
use tb_inference::priority;

const DEFAULT_MAX_CANDIDATES: usize = 6;
const DEFAULT_MAX_ENEMY_PURCHASES: usize = 1;
const DEFAULT_MAX_WORKERS: usize = 4;
const WATCHDOG_POLL_INTERVAL: Duration = Duration::from_millis(10);

use tb_actions::Shop;
use tb_combat_api::Evaluator;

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
    /// The inferred opponent play. `None` is the board as it stands.
    play: Option<Text>,
    enemy_state: PlayerRoundState,
}

/// Run bounded parallel paired coaching search using the caller’s engine and cache.
pub fn search<E: Evaluator + Shop>(
    evaluator: &E,
    cache: &EvalCache,
    d: &Decision,
    patch: &PatchData,
    cancel: &AtomicBool,
    budget: Duration,
) -> Result<Report, String> {
    // Bound waves of fights on larger boards while retaining paired responses.
    let count = d
        .round
        .players
        .values()
        .map(|s| s.units.len())
        .sum::<usize>();
    let max_candidates = match count {
        0..=40 => 6,
        41..=60 => 4,
        _ => 2,
    };
    search_with(
        d,
        patch,
        cancel,
        budget.saturating_sub(Duration::from_millis(75)),
        evaluator,
        cache,
        SearchConfig {
            max_candidates,
            ..Default::default()
        },
    )
}

/// Run bounded parallel paired coaching search with a custom [`Evaluator`], [`EvalCache`],
/// and [`SearchConfig`].
pub fn search_with<E: Evaluator + Shop>(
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
            refusal: None,
            cache_hits: 0,
            timed_out: budget.is_zero(),
            inferred: d.inferred,
        });
    }
    let mut projected = d.clone();
    projected.round.outcome = None;
    tb_actions::project_positions(&mut projected, patch)?;
    evaluator.price(&mut projected, patch)?;
    let d = &projected;
    let plays = generate(d, patch)?;
    let candidates = shortlist(d, plays, config.max_candidates.max(1));
    let enemy_id = if d.own_blue { &d.red } else { &d.blue };
    let scenarios =
        build_enemy_scenarios(evaluator, d, patch, enemy_id, config.max_enemy_purchases)?;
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
    let refusal = Mutex::new(None);
    let cache_hits = AtomicU32::new(0);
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

                    let (result, hit) = evaluate_cached(
                        evaluator,
                        cache,
                        &combined,
                        &d.blue,
                        &d.red,
                        d.map_id,
                        &local_cancel,
                    );

                    if hit {
                        cache_hits.fetch_add(1, Ordering::Relaxed);
                    }
                    match result {
                        Ok(dmg) => {
                            let margin = margin_for(dmg, d.own_blue);
                            if let Ok(mut row) = outcomes[cand_idx].lock() {
                                row[scen_idx] = Some(margin);
                            }
                            evaluated.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(reason) => {
                            if !local_cancel.load(Ordering::Relaxed)
                                && !cancel.load(Ordering::Relaxed)
                            {
                                refused.fetch_add(1, Ordering::Relaxed);
                                refusal
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .get_or_insert(reason);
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
        return Err(msg!("Combat worker failed").into());
    }
    let mut rows = aggregate_and_rank(&candidates, &scenarios, &outcomes);
    for row in &mut rows {
        if let Some(play) = candidates.iter().find(|p| p.label == row.label) {
            row.matchup = matchup(d, play, patch);
        }
    }

    Ok(Report {
        rows,
        elapsed_ms: elapsed_ms(start),
        evaluated: evaluated.load(Ordering::Relaxed),
        refused: refused.load(Ordering::Relaxed),
        refusal: refusal.into_inner().unwrap_or_default(),
        cache_hits: cache_hits.load(Ordering::Relaxed),
        timed_out: timed_out.load(Ordering::Relaxed),
        inferred: d.inferred || has_inferred_enemy,
    })
}

// A curated matchup is context for a purchase, not a causal explanation of damage.
fn matchup(d: &Decision, play: &Play, patch: &PatchData) -> Option<Text> {
    let own = &d.round.players[d.own_id()].units;
    let enemy = &d.round.players[d.enemy_id()].units;
    let matrix = tb_analysis::counter_matrix::CounterMatrix::bundled();
    play.round.players[d.own_id()]
        .units
        .iter()
        .skip(own.len())
        .flat_map(|added| {
            enemy.iter().filter_map(move |foe| {
                let entry = matrix.counter(&foe.unit_id, &added.unit_id)?;
                Some((
                    entry.score,
                    text!(
                        "{} vs {} · {}",
                        &patch.unit(&added.unit_id)?.name,
                        &patch.unit(&foe.unit_id)?.name,
                        Text::new(&entry.reason, Vec::new())
                    ),
                ))
            })
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, text)| text)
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
            .then_with(|| pa.label.to_string().cmp(&pb.label.to_string()))
    });

    let mut out = vec![save_play];
    let own = &d.round.players[d.own_id()];
    // Reserve room for confirmed abilities and a device. These change combat
    // without adding a unit, so a purchase prior alone cannot select them.
    let mut seen = std::collections::BTreeSet::new();
    let mut device = None;
    let mut different = Vec::new();
    let mut variants = Vec::new();
    for pair in rest {
        let state = &pair.1.round.players[d.own_id()];
        if state.active_spells.len() > own.active_spells.len()
            || state.removed_units.len() > own.removed_units.len()
            || d.availability.redeploy.is_some_and(|i| {
                own.units
                    .get(i)
                    .zip(state.units.get(i))
                    .is_some_and(|(a, b)| (a.x, a.y) != (b.x, b.y))
            })
        {
            out.push(pair.1);
        } else if state.devices.len() > own.devices.len() && device.is_none() {
            device = Some(pair.1);
        } else if seen.insert(
            state
                .units
                .iter()
                .map(|u| (u.unit_id.clone(), u.level, u.tech_ids.clone()))
                .collect::<Vec<_>>(),
        ) {
            different.push(pair);
        } else {
            variants.push(pair);
        }
    }
    out.truncate(max_candidates);
    let room = max_candidates.saturating_sub(out.len());
    let reserve = usize::from(device.is_some() && room > 1);
    out.extend(
        different
            .into_iter()
            .chain(variants)
            .take(room - reserve)
            .map(|(_, p)| p),
    );
    if out.len() < max_candidates
        && let Some(p) = device
    {
        out.push(p);
    }
    out
}

fn build_enemy_scenarios(
    evaluator: &impl Shop,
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
        play: None,
        enemy_state: baseline_state,
    }];

    if max_enemy_purchases == 0 {
        return Ok(scenarios);
    }

    let mut enemy_decision = Decision {
        round: d.round.clone(),
        blue: d.blue.clone(),
        red: d.red.clone(),
        map_id: d.map_id,
        availability: tb_actions::Availability {
            full_xp: Some(Vec::new()),
            ..Default::default()
        },
        loadouts: d.loadouts.clone(),
        own_blue: !d.own_blue,
        supply: infer_enemy_supply(d, enemy_id),
        slots: 2,
        inferred: true,
    };

    evaluator.price(&mut enemy_decision, patch)?;
    let Ok(enemy_plays) = generate(&enemy_decision, patch) else {
        return Ok(scenarios);
    };

    // Skip index 0 (the opponent's save play, which is already covered by `baseline`).
    let mut scored: Vec<(f64, Play)> = enemy_plays
        .into_iter()
        .skip(1)
        .map(|play| {
            let score = priority(&enemy_decision, &play);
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
            .then_with(|| pa.label.to_string().cmp(&pb.label.to_string()))
    });

    for (_, play) in scored.into_iter().take(max_enemy_purchases) {
        if let Some(enemy_state) = play.round.players.get(enemy_id) {
            scenarios.push(EnemyScenario {
                play: Some(play.label),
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
            return avail.floor() as u32;
        }
        if let Some(ckpt) = enemy
            .checkpoint_supply
            .filter(|v| v.is_finite() && *v >= 0.0)
        {
            return (ckpt - enemy.supply_spent.max(0.0)).max(0.0).floor() as u32;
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
) -> (Result<[i32; 2], String>, bool) {
    let key = EvalCache::key(round, blue, red, map_id);
    if let Some(k) = key.as_deref()
        && let Some(hit) = cache.get(k)
    {
        return (hit, true);
    }

    let result = evaluator.evaluate(round, blue, red, map_id, cancel);

    // Never poison the cache with a cancellation error.
    if !cancel.load(Ordering::Relaxed)
        && let Some(k) = key
    {
        cache.insert(k, result.clone());
    }

    (result, false)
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
    let save = outcomes[0]
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut rows = Vec::with_capacity(candidates.len());

    for (cand_idx, play) in candidates.iter().enumerate() {
        if !complete.contains(&cand_idx) {
            continue;
        }
        let guard = outcomes[cand_idx].lock().unwrap_or_else(|e| e.into_inner());
        let mut sum: i64 = 0;
        let mut gain = 0_i64;
        let mut worst_gain = i64::MAX;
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
            let delta = i64::from(margin) - i64::from(save[scen_idx].expect("shared scenario"));
            gain += delta;
            worst_gain = worst_gain.min(delta);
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
        let enemy_play = scenarios
            .get(worst_scen_idx)
            .and_then(|scenario| scenario.play.as_ref());
        let downside = format_downside(enemy_play, worst_margin);

        rows.push(Recommendation {
            label: play.label.clone(),
            // `shortlist` keeps the save play first.
            is_save: cand_idx == 0,
            cost: play.cost,
            gain_vs_save: gain as f64 / f64::from(trials),
            worst_gain_vs_save: worst_gain,
            matchup: None,
            mean_margin: sum as f64 / f64::from(trials),
            worst_margin,
            wins,
            trials,
            downside,
            board: play.round.clone(),
        });
    }

    rows.sort_by(|a, b| {
        b.mean_margin
            .total_cmp(&a.mean_margin)
            .then_with(|| b.worst_margin.cmp(&a.worst_margin))
            .then_with(|| b.wins.cmp(&a.wins))
            .then_with(|| a.cost.cmp(&b.cost))
            .then_with(|| a.label.to_string().cmp(&b.label.to_string()))
    });

    rows
}

fn format_downside(enemy_play: Option<&Text>, worst_margin: i32) -> Text {
    let scenario =
        enemy_play.map_or_else(|| text!("current board"), |play| text!("enemy: {}", play));
    if worst_margin == 0 {
        text!("{} (draw)", scenario)
    } else {
        text!("{} ({} HP)", scenario, format!("{worst_margin:+}"))
    }
}

fn elapsed_ms(start: Instant) -> u64 {
    start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use tb_combat::NativeEvaluator;

    fn label(text: &'static str) -> Text {
        Text::new(text, Vec::new())
    }

    fn empty_player(id: &str, supply: f64) -> PlayerRoundState {
        PlayerRoundState {
            checkpoint: Default::default(),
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

    impl Shop for CountingEvaluator {
        fn price(&self, d: &mut Decision, patch: &PatchData) -> Result<(), String> {
            NativeEvaluator.price(d, patch)
        }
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
    fn devices_and_ready_skills_reach_combat() {
        use tb_analysis::live_calc::LiveSide;
        let patch = PatchData::bundled();
        let own = LiveSide::from_army(&[(15, 1, 1)], None);
        let enemy = LiveSide::from_army(&[(10, 1, 1)], None);
        let mut d = Decision::from_live(&own, &enemy, 3, None, Some(0), patch).unwrap();
        d.supply = 100;
        d.availability.ready_skill = Some("300001".into());
        tb_actions::project_positions(&mut d, patch).unwrap();
        let plays = generate(&d, patch).unwrap();
        let mut tested = 0;
        for p in &plays {
            if p.label.to_string().starts_with("Deploy ")
                || p.label.to_string().starts_with("Cast ")
            {
                NativeEvaluator
                    .evaluate(&p.round, &d.blue, &d.red, None, &AtomicBool::new(false))
                    .unwrap_or_else(|e| panic!("{}: {e}", p.label));
                tested += 1;
            }
        }
        assert_eq!(tested, 4);
        let shortlist = shortlist(&d, plays, 6);
        assert!(
            shortlist
                .iter()
                .any(|p| p.label.to_string().starts_with("Deploy "))
        );
        assert!(
            shortlist
                .iter()
                .any(|p| p.label.to_string().starts_with("Cast "))
        );
    }

    #[test]
    fn every_offered_area_skill_runs_in_the_pinned_engine() {
        use tb_analysis::live_calc::LiveSide;
        let patch = PatchData::bundled();
        let own = LiveSide::from_army(&[(15, 1, 1)], None);
        let enemy = LiveSide::from_army(&[(10, 1, 1)], None);
        let mut d = Decision::from_live(&own, &enemy, 5, None, Some(0), patch).unwrap();
        tb_actions::project_positions(&mut d, patch).unwrap();
        let mut failures = Vec::new();
        for id in tb_actions::AREA_SKILLS {
            d.availability.ready_skill = Some(id.to_string());
            let cast = generate(&d, patch).unwrap().remove(1);
            assert!(cast.label.to_string().starts_with("Cast "));
            if let Err(e) = NativeEvaluator.evaluate(
                &cast.round,
                &d.blue,
                &d.red,
                None,
                &AtomicBool::new(false),
            ) {
                failures.push((cast.label, e));
            }
        }
        assert!(failures.is_empty(), "{failures:?}");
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
        tb_actions::project_positions(&mut d, patch).unwrap();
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
                label: label("risky"),
                cost: 200,
                round: round.clone(),
            },
            Play {
                label: label("steady"),
                cost: 200,
                round: round.clone(),
            },
            Play {
                label: label("best"),
                cost: 300,
                round: round.clone(),
            },
            Play {
                label: label("steady_cheap"),
                cost: 100,
                round,
            },
        ];
        let scenarios = vec![
            EnemyScenario {
                play: None,
                enemy_state: empty_player("red", 400.0),
            },
            EnemyScenario {
                play: Some(label("flank")),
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
        let labels: Vec<String> = rows.iter().map(|r| r.label.to_string()).collect();
        assert_eq!(labels, vec!["best", "steady_cheap", "steady", "risky"]);
        assert_eq!(rows[0].mean_margin, 250.0);
        assert_eq!(rows[0].gain_vs_save, 150.0);
        assert_eq!(rows[0].worst_gain_vs_save, 0);
        assert_eq!(rows[1].worst_gain_vs_save, -200);
        assert_eq!(rows[0].worst_margin, 100);
        assert_eq!(rows[0].wins, 2);
        assert_eq!(rows[0].trials, 2);
        assert_eq!(rows[3].downside.to_string(), "enemy: flank (-200 HP)");
        assert!(rows[3].is_save && rows[..3].iter().all(|row| !row.is_save));
        outcomes[1].lock().unwrap()[1] = None;
        let paired = aggregate_and_rank(&candidates, &scenarios, &outcomes);
        assert!(paired.iter().all(|row| row.trials == 1));
        outcomes[0].lock().unwrap()[0] = None;
        assert!(aggregate_and_rank(&candidates, &scenarios, &outcomes).is_empty());
    }

    #[test]
    fn baseline_notes_read_as_the_current_board() {
        let note = |play: Option<&Text>, margin| format_downside(play, margin).to_string();
        assert_eq!(note(None, -120), "current board (-120 HP)");
        assert_eq!(note(None, 0), "current board (draw)");
        assert_eq!(
            note(Some(&label("Buy Vulcan")), 40),
            "enemy: Buy Vulcan (+40 HP)"
        );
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

        assert_eq!(first, (Ok([0, 0]), false));
        assert_eq!(second, (Ok([0, 0]), true));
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
        assert!(res.0.is_err());
        assert!(cache.is_empty());
    }

    #[test]
    fn exhausted_enemy_budget_does_not_inherit_our_supply() {
        let mut d = Decision {
            round: sample_round(),
            blue: "blue".to_owned(),
            red: "red".to_owned(),
            map_id: Some(1001),
            availability: Default::default(),
            loadouts: None,
            own_blue: true,
            supply: 200,
            slots: 2,
            inferred: false,
        };
        let red = d.round.players.get_mut("red").unwrap();
        red.supply_available = None;
        red.supply_spent = 400.;
        assert_eq!(infer_enemy_supply(&d, "red"), 0);
        assert_eq!(
            build_enemy_scenarios(&NativeEvaluator, &d, PatchData::bundled(), "red", 1)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn zero_budget_returns_timed_out_immediately() {
        let d = Decision {
            round: sample_round(),
            blue: "blue".to_owned(),
            red: "red".to_owned(),
            map_id: Some(1001),
            availability: Default::default(),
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
            availability: Default::default(),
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
