//! Overnight local Mechcore board-label generator.
//!
//! Reads an anonymized build-2386 1v1 replay corpus (`.jsonl.gz` or `.jsonl`),
//! samples diverse legal paired deployment actions for both seats via
//! `tb_actions` (including `"Save"`), evaluates each resulting board with
//! `tb_combat::from_snapshot` + `tb_combat::fight` using the recorded seed or a
//! deterministic seed derived from the sample index, and stream-appends
//! schema-v2 JSONL records to `--out` with safe interrupted-tail recovery and
//! resume by `index`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use clap::Parser;
use flate2::read::MultiGzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tb_actions::{Decision, Play};
use tb_analysis::metrics::unit_value;
use tb_domain::{PatchData, PlayerRoundState, RoundSnapshot, UnitStatus};

const TARGET_BUILD: &str = "2386";
const TOURNAMENT_BUILD: &str = "2.0.0.5.2340";
const SCHEMA_VERSION: u8 = 2;
const DEFAULT_SUPPLY: u32 = 400;
const DEFAULT_SLOTS: u8 = 2;
const FLANK_X_THRESHOLD: f64 = 100.0;

#[derive(Debug, Parser)]
#[command(
    name = "generate_boards",
    about = "Generate Mechcore-labelled 2386 boards as resumable JSONL"
)]
struct Cli {
    /// Path to anonymized 2386 corpus (.jsonl.gz or .jsonl).
    #[arg(long)]
    input: PathBuf,

    /// Output JSONL file (created or resumed by index).
    #[arg(long)]
    out: PathBuf,

    /// Wall-clock time cap in hours.
    #[arg(long, default_value_t = 8.0)]
    hours: f64,

    /// Number of parallel Mechcore worker threads.
    #[arg(long)]
    workers: Option<usize>,

    /// Maximum candidate prefix, including resumed indices. Failed fights leave gaps.
    #[arg(long)]
    limit: Option<usize>,

    /// Number of diverse legal (blue, red) action pairs sampled per corpus round.
    #[arg(long, default_value_t = 6)]
    pairs_per_round: usize,

    /// Base deterministic seed for pair sampling and fallback fight seeds.
    #[arg(long, default_value_t = 0x5442_2386_0001)]
    seed: u64,
}

#[derive(Debug, Deserialize)]
struct CorpusRow {
    event: Option<String>,
    build: Option<String>,
    mode: Option<String>,
    map_id: Option<serde_json::Value>,
    battle: Option<String>,
    snapshot: Option<RoundSnapshot>,
    layout: Option<tb_combat::Deployment>,
    simulator_build: Option<String>,
    round: Option<u32>,
    context: Option<[TournamentContext; 2]>,
    actions: Option<[Vec<serde_json::Value>; 2]>,
}

#[derive(Debug, Default, Deserialize)]
struct TournamentContext {
    #[serde(default)]
    unlocked_units: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct BoardRecord {
    layout: tb_combat::Deployment,
    engine: String,
    source_build: String,
    event: Option<String>,
    plays: [(String, u32); 2],
    schema: u8,
    index: u64,
    battle: String,
    round: u32,
    build: String,
    features: Vec<f64>,
    damage: [i32; 2],
    winner: i8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RunConfig {
    // The first V2 pilot predates the explicit generator field.
    #[serde(default = "initial_generator")]
    generator: u32,
    schema: u8,
    build: String,
    input_sha256: String,
    seed: u64,
    pairs_per_round: usize,
}

fn initial_generator() -> u32 {
    1
}

#[derive(Debug)]
struct WorkItem {
    source_build: String,
    event: Option<String>,
    plays: [(String, u32); 2],
    index: u64,
    battle: String,
    round: u32,
    map_id: Option<i32>,
    seed: i32,
    board: RoundSnapshot,
    standing_source: Option<tb_combat::Deployment>,
}

/// Deterministic SplitMix64 PRNG (no external RNG dependency).
#[derive(Debug, Clone)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, upper: usize) -> usize {
        if upper <= 1 {
            return 0;
        }
        (self.next_u64() % (upper as u64)) as usize
    }
}

fn deterministic_seed(index: u64, base_seed: u64) -> i32 {
    let mut rng = SplitMix64::new(base_seed ^ index.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let raw = (rng.next_u64() as u32) & 0x7FFF_FFFF;
    if raw == 0 { 1 } else { raw as i32 }
}

fn parse_map_id(value: Option<&serde_json::Value>) -> Option<i32> {
    match value? {
        serde_json::Value::String(raw) => raw.trim().parse::<i32>().ok(),
        serde_json::Value::Number(number) => number.as_i64().and_then(|v| i32::try_from(v).ok()),
        _ => None,
    }
}

/// Builds a generator-ready board from a tournament row's projected 2386 layout.
///
/// The layout is already the post-deployment board (matching the local corpus
/// snapshot semantics). Player keys are normalized to `"0"`/`"1"`, unlocked
/// unit names from the historical 2340 context are mapped to catalog IDs, and
/// units upgraded by this round's historical actions keep `Upgraded` status so
/// generated plays do not upgrade the same squad twice in one round.
fn tournament_board(
    layout: &tb_combat::Deployment,
    row: &CorpusRow,
) -> Result<RoundSnapshot, String> {
    let mut board = layout.snapshot()?;
    let mut players = BTreeMap::new();
    for (source, seat, ctx_idx) in [("blue", "0", 0usize), ("red", "1", 1usize)] {
        let mut state = board
            .players
            .remove(source)
            .ok_or_else(|| format!("layout missing {source} side"))?;
        state.player_id = seat.to_owned();
        if let Some(ctx) = row.context.as_ref().and_then(|c| c.get(ctx_idx)) {
            for name in &ctx.unlocked_units {
                if let Some(id) = tb_combat::unit_type_id(name)
                    && !state.unlocked_units.contains(&id)
                {
                    state.unlocked_units.push(id);
                }
            }
        }
        let upgraded: BTreeSet<String> = row
            .actions
            .as_ref()
            .and_then(|a| a.get(ctx_idx))
            .into_iter()
            .flatten()
            .filter(|a| a.get("type").and_then(serde_json::Value::as_str) == Some("upgrade_unit"))
            .filter_map(|a| a.get("index").and_then(serde_json::Value::as_i64))
            .map(|idx| idx.to_string())
            .collect();
        if !upgraded.is_empty() {
            for unit in &mut state.units {
                if unit.status != UnitStatus::New && upgraded.contains(&unit.instance_id) {
                    unit.status = UnitStatus::Upgraded;
                }
            }
        }
        players.insert(seat.to_owned(), state);
    }
    board.players = players;
    Ok(board)
}

fn extract_recorded_seed(layout: Option<&tb_combat::Deployment>) -> Option<i32> {
    let layout = layout?;
    let value = serde_json::to_value(layout).ok()?;
    let seed = value.get("seed")?.as_i64()?;
    let seed = i32::try_from(seed).ok()?;
    (seed > 0).then_some(seed)
}

fn winner_from_damage(damage: [i32; 2]) -> i8 {
    let [blue_taken, red_taken] = damage;
    match red_taken.cmp(&blue_taken) {
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
    }
}

fn anonymous_battle_group(battle: Option<&str>, row_idx: usize) -> String {
    if let Some(id) = battle.map(str::trim).filter(|s| !s.is_empty()) {
        return id.to_owned();
    }
    let mut hasher = Sha256::new();
    hasher.update(b"tb-board-group-v1:");
    hasher.update((row_idx as u64).to_le_bytes());
    let digest = hasher.finalize();
    format!("anon-{}", hex::encode(&digest[..8]))
}

fn build_decision(
    mut round: RoundSnapshot,
    layout: Option<&tb_combat::Deployment>,
    map_id: Option<i32>,
) -> Decision {
    // Strip recorded outcomes immediately to prevent any outcome leakage.
    round.outcome = None;

    // Recover multi-point spell targets from deployment layout (same as eval_coach).
    if let Some(layout) = layout
        && let Ok(record) = layout.snapshot()
    {
        for (seat, side) in [("0", "blue"), ("1", "red")] {
            if let Some(player) = round.players.get_mut(seat)
                && let Some(source_player) = record.players.get(side)
            {
                for (spell, source) in player
                    .active_spells
                    .iter_mut()
                    .zip(&source_player.active_spells)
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
        player.supply_available = Some(f64::from(DEFAULT_SUPPLY));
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
        map_id,
        slots: DEFAULT_SLOTS,
        supply: DEFAULT_SUPPLY,
        inferred: true,
    }
}

/// Deterministically sample up to `max_pairs` diverse `(blue_idx, red_idx)` pairs.
/// Always includes `"Save"` (index 0) when available, and avoids duplicate pairs.
fn sample_action_pairs(
    blue_len: usize,
    red_len: usize,
    max_pairs: usize,
    row_idx: usize,
    base_seed: u64,
) -> Vec<(usize, usize)> {
    if blue_len == 0 || red_len == 0 || max_pairs == 0 {
        return Vec::new();
    }

    let total_possible = blue_len.saturating_mul(red_len);
    let target = max_pairs.min(total_possible);
    let mut rng = SplitMix64::new(
        base_seed ^ (row_idx as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93) ^ 0xA076_1D64_78BD_642F,
    );

    let mut chosen = Vec::with_capacity(target);
    let mut seen = BTreeSet::new();

    let mut push_pair = |chosen: &mut Vec<(usize, usize)>, b: usize, r: usize| {
        if chosen.len() < target && seen.insert((b, r)) {
            chosen.push((b, r));
        }
    };

    // 1. Always include Save vs Save as anchor.
    push_pair(&mut chosen, 0, 0);

    // 2. Include Save vs active opponent and active self vs Save for diversity.
    if red_len > 1 {
        let r = 1 + rng.gen_range(red_len - 1);
        push_pair(&mut chosen, 0, r);
    }
    if blue_len > 1 {
        let b = 1 + rng.gen_range(blue_len - 1);
        push_pair(&mut chosen, b, 0);
    }

    // 3. Fill remaining slots with diverse non-Save-biased pairs without replacement.
    let mut attempts = 0usize;
    let max_attempts = target.saturating_mul(16).max(32);
    while chosen.len() < target && attempts < max_attempts {
        attempts += 1;
        let b = if blue_len > 1 && (!attempts.is_multiple_of(4)) {
            1 + rng.gen_range(blue_len - 1)
        } else {
            rng.gen_range(blue_len)
        };
        let r = if red_len > 1 && (!attempts.is_multiple_of(5)) {
            1 + rng.gen_range(red_len - 1)
        } else {
            rng.gen_range(red_len)
        };
        push_pair(&mut chosen, b, r);
    }

    // 4. Deterministic fallback scan if random draws collided on small action spaces.
    if chosen.len() < target {
        'outer: for b in 0..blue_len {
            for r in 0..red_len {
                push_pair(&mut chosen, b, r);
                if chosen.len() >= target {
                    break 'outer;
                }
            }
        }
    }

    chosen
}

fn combine_plays(blue_play: &Play, red_play: &Play, red_id: &str) -> RoundSnapshot {
    let mut board = blue_play.round.clone();
    board.outcome = None;
    if let Some(red_state) = red_play.round.players.get(red_id) {
        board.players.insert(red_id.to_owned(), red_state.clone());
    }
    board
}

#[derive(Debug, Default)]
struct SideSummary {
    unit_values: BTreeMap<String, f64>,
    unit_counts: BTreeMap<String, f64>,
    total_army_value: f64,
    total_squads: f64,
    total_levels: f64,
    mean_level: f64,
    max_level: f64,
    total_techs: f64,
    unique_techs: f64,
    tech_cost: f64,
    item_count: f64,
    active_spells: f64,
    tower_upgrades: f64,
    devices: f64,
    air_value: f64,
    anti_air_value: f64,
    ground_value: f64,
    unlocked_units: f64,
    mean_forward: f64,
    frontline_forward: f64,
    backline_forward: f64,
    x_std: f64,
    y_std: f64,
    mean_abs_x: f64,
    flank_value: f64,
}

fn summarize_side(state: &PlayerRoundState, patch: &PatchData, forward_sign: f64) -> SideSummary {
    let mut s = SideSummary {
        active_spells: state.active_spells.len() as f64,
        tower_upgrades: state.tower_upgrades.len() as f64,
        devices: state.devices.len() as f64,
        unlocked_units: state.unlocked_units.len() as f64,
        ..SideSummary::default()
    };

    let mut unique_tech_set: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut xs = Vec::new();
    let mut forwards = Vec::new();

    for unit in &state.units {
        let val = unit_value(unit, patch);
        *s.unit_values.entry(unit.unit_id.clone()).or_default() += val;
        *s.unit_counts.entry(unit.unit_id.clone()).or_default() += 1.0;

        s.total_army_value += val;
        s.total_squads += 1.0;
        let lvl = f64::from(unit.level);
        s.total_levels += lvl;
        if lvl > s.max_level {
            s.max_level = lvl;
        }
        s.total_techs += unit.tech_ids.len() as f64;
        for tech_id in &unit.tech_ids {
            if unique_tech_set.insert((unit.unit_id.as_str(), tech_id.as_str()))
                && let Some(tech) = patch.tech(&unit.unit_id, tech_id)
            {
                s.tech_cost += tech.cost.unwrap_or(0.0);
            }
        }
        if unit.item_id.is_some() {
            s.item_count += 1.0;
        }
        if let Some(def) = patch.unit(&unit.unit_id) {
            if def.is_air {
                s.air_value += val;
            } else {
                s.ground_value += val;
            }
            if def.can_target_air {
                s.anti_air_value += val;
            }
        }
        if unit.position_known && unit.x.is_finite() && unit.y.is_finite() {
            let fwd = unit.y * forward_sign;
            xs.push(unit.x);
            forwards.push(fwd);
            if unit.x.abs() >= FLANK_X_THRESHOLD || fwd > 0.0 {
                s.flank_value += val;
            }
        }
    }

    s.unique_techs = unique_tech_set.len() as f64;
    if s.total_squads > 0.0 {
        s.mean_level = s.total_levels / s.total_squads;
    }

    if !forwards.is_empty() {
        let n = forwards.len() as f64;
        let mean_x = xs.iter().sum::<f64>() / n;
        let mean_fwd = forwards.iter().sum::<f64>() / n;
        s.mean_forward = mean_fwd;
        s.frontline_forward = forwards.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        s.backline_forward = forwards.iter().copied().fold(f64::INFINITY, f64::min);
        s.x_std = (xs.iter().map(|x| (x - mean_x).powi(2)).sum::<f64>() / n).sqrt();
        s.y_std = (forwards.iter().map(|y| (y - mean_fwd).powi(2)).sum::<f64>() / n).sqrt();
        s.mean_abs_x = xs.iter().map(|x| x.abs()).sum::<f64>() / n;
    }

    s
}

/// Fixed-length signed blue-minus-red feature vector derived solely from the
/// deployment board state and patch catalog (no Fast sim or outcome leakage).
///
/// Layout (`2 * patch.units.len() + 23` finite `f64` values):
/// 1. Per-unit army value diff (`patch.units` sorted by unit ID)
/// 2. Per-unit squad count diff (`patch.units` sorted by unit ID)
/// 3. 16 aggregate army, level, tech, item, spell, tower, device, role, unlock diffs
/// 4. 7 symmetric spatial diffs (forwardness, frontline, backline, x/y spread, width, flank value)
fn extract_features(board: &RoundSnapshot, patch: &PatchData) -> Result<Vec<f64>, String> {
    let blue = board
        .players
        .get("0")
        .ok_or_else(|| "missing blue player '0'".to_owned())?;
    let red = board
        .players
        .get("1")
        .ok_or_else(|| "missing red player '1'".to_owned())?;

    let b = summarize_side(blue, patch, 1.0);
    let r = summarize_side(red, patch, -1.0);

    let mut features = Vec::with_capacity(patch.units.len() * 2 + 23);

    for unit_id in patch.units.keys() {
        let bv = b.unit_values.get(unit_id).copied().unwrap_or(0.0);
        let rv = r.unit_values.get(unit_id).copied().unwrap_or(0.0);
        features.push(bv - rv);
    }
    for unit_id in patch.units.keys() {
        let bc = b.unit_counts.get(unit_id).copied().unwrap_or(0.0);
        let rc = r.unit_counts.get(unit_id).copied().unwrap_or(0.0);
        features.push(bc - rc);
    }

    features.extend_from_slice(&[
        b.total_army_value - r.total_army_value,
        b.total_squads - r.total_squads,
        b.total_levels - r.total_levels,
        b.mean_level - r.mean_level,
        b.max_level - r.max_level,
        b.total_techs - r.total_techs,
        b.unique_techs - r.unique_techs,
        b.tech_cost - r.tech_cost,
        b.item_count - r.item_count,
        b.active_spells - r.active_spells,
        b.tower_upgrades - r.tower_upgrades,
        b.devices - r.devices,
        b.air_value - r.air_value,
        b.anti_air_value - r.anti_air_value,
        b.ground_value - r.ground_value,
        b.unlocked_units - r.unlocked_units,
        b.mean_forward - r.mean_forward,
        b.frontline_forward - r.frontline_forward,
        b.backline_forward - r.backline_forward,
        b.x_std - r.x_std,
        b.y_std - r.y_std,
        b.mean_abs_x - r.mean_abs_x,
        b.flank_value - r.flank_value,
    ]);

    if features.iter().any(|v| !v.is_finite()) {
        return Err("non-finite feature value".to_owned());
    }
    Ok(features)
}

fn sidecar_path(out: &Path) -> PathBuf {
    let mut os = out.as_os_str().to_os_string();
    os.push(".meta.json");
    PathBuf::from(os)
}

fn hash_file_sha256(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn verify_existing_sidecar(meta_path: &Path, expected: &RunConfig) -> Result<bool, String> {
    if !meta_path.exists() {
        return Ok(false);
    }
    let raw = std::fs::read_to_string(meta_path)
        .map_err(|e| format!("read sidecar {}: {e}", meta_path.display()))?;
    let existing: RunConfig = serde_json::from_str(&raw)
        .map_err(|e| format!("parse sidecar {}: {e}", meta_path.display()))?;
    if &existing != expected {
        return Err(format!(
            "incompatible resume config in {}: expected generator={}, input_sha256={}, seed={}, pairs_per_round={}; found generator={}, input_sha256={}, seed={}, pairs_per_round={}",
            meta_path.display(),
            expected.generator,
            expected.input_sha256,
            expected.seed,
            expected.pairs_per_round,
            existing.generator,
            existing.input_sha256,
            existing.seed,
            existing.pairs_per_round,
        ));
    }
    Ok(true)
}

fn write_sidecar(meta_path: &Path, config: &RunConfig) -> Result<(), String> {
    let json = serde_json::to_string_pretty(config)
        .map_err(|e| format!("serialize sidecar {}: {e}", meta_path.display()))?;
    let mut file = File::create(meta_path)
        .map_err(|e| format!("create sidecar {}: {e}", meta_path.display()))?;
    file.write_all(json.as_bytes())
        .and_then(|()| file.write_all(b"\n"))
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("write sidecar {}: {e}", meta_path.display()))
}

/// Recover an existing JSONL output file: collect all completed `index` values
/// and repair only an incomplete trailing line after at least one valid record.
/// Refuses to truncate unrecognized files or invalid complete rows.
fn recover_and_load_completed(
    file: &mut File,
    path: &Path,
) -> Result<(BTreeSet<u64>, bool), String> {
    let total_len = file
        .metadata()
        .map_err(|e| format!("stat {}: {e}", path.display()))?
        .len();
    if total_len == 0 {
        return Ok((BTreeSet::new(), false));
    }

    file.seek(SeekFrom::Start(0))
        .map_err(|e| format!("seek {}: {e}", path.display()))?;
    let mut reader = BufReader::new(&*file);

    let mut completed = BTreeSet::new();
    let mut valid_end: u64 = 0;
    let mut line_no: usize = 0;
    let mut buf = Vec::new();
    let mut has_incomplete_tail = false;

    loop {
        buf.clear();
        let n = reader
            .read_until(b'\n', &mut buf)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        line_no += 1;
        if !buf.ends_with(b"\n") {
            has_incomplete_tail = true;
            break;
        }
        let line = std::str::from_utf8(&buf)
            .map_err(|e| format!("invalid UTF-8 at line {line_no} of {}: {e}", path.display()))?;
        let record: BoardRecord = serde_json::from_str(line.trim_end()).map_err(|e| {
            format!(
                "invalid record at line {line_no} of {}: {e}",
                path.display()
            )
        })?;
        if record.engine != tb_combat::REVISION
            || record.schema != SCHEMA_VERSION
            || record.build != TARGET_BUILD
        {
            return Err(format!(
                "incompatible record at line {line_no} of {} (schema={}, build={})",
                path.display(),
                record.schema,
                record.build
            ));
        }
        if !completed.insert(record.index) {
            return Err(format!("duplicate index at line {line_no}"));
        }
        valid_end += n as u64;
    }

    if has_incomplete_tail {
        if valid_end == 0 {
            return Err(format!(
                "refusing to truncate unrecognized file {} (no valid records before incomplete tail)",
                path.display()
            ));
        }
        file.set_len(valid_end)
            .map_err(|e| format!("truncate {}: {e}", path.display()))?;
        file.sync_data()
            .map_err(|e| format!("sync {}: {e}", path.display()))?;
        return Ok((completed, true));
    }

    Ok((completed, false))
}

fn open_corpus_reader(path: &Path) -> Result<Box<dyn BufRead>, String> {
    let mut file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut magic = [0u8; 2];
    let n = file
        .read(&mut magic)
        .map_err(|e| format!("peek {}: {e}", path.display()))?;
    file.seek(SeekFrom::Start(0))
        .map_err(|e| format!("seek {}: {e}", path.display()))?;

    if n == 2 && magic == [0x1f, 0x8b] {
        Ok(Box::new(BufReader::new(MultiGzDecoder::new(file))))
    } else {
        Ok(Box::new(BufReader::new(file)))
    }
}

fn run(cli: Cli) -> Result<(), String> {
    if !cli.hours.is_finite() || cli.hours <= 0.0 {
        return Err("--hours must be a positive finite number".to_owned());
    }
    if cli.pairs_per_round == 0 {
        return Err("--pairs-per-round must be >= 1".to_owned());
    }

    let workers = cli
        .workers
        .unwrap_or_else(|| {
            thread::available_parallelism()
                .map(std::num::NonZeroUsize::get)
                .unwrap_or(1)
        })
        .max(1);

    let input_sha256 = hash_file_sha256(&cli.input)?;
    let expected_config = RunConfig {
        generator: 1,
        schema: SCHEMA_VERSION,
        build: TARGET_BUILD.to_owned(),
        input_sha256,
        seed: cli.seed,
        pairs_per_round: cli.pairs_per_round,
    };

    if let Some(parent) = cli.out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create output dir {}: {e}", parent.display()))?;
    }

    let mut out_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&cli.out)
        .map_err(|e| format!("open output {}: {e}", cli.out.display()))?;
    out_file
        .try_lock()
        .map_err(|e| format!("lock output {} for exclusive use: {e}", cli.out.display()))?;

    let meta_path = sidecar_path(&cli.out);
    let has_sidecar = verify_existing_sidecar(&meta_path, &expected_config)?;

    let (completed, truncated) = recover_and_load_completed(&mut out_file, &cli.out)?;
    if !has_sidecar {
        if !completed.is_empty() {
            return Err(format!(
                "output {} has {} existing records but missing config sidecar {}; refusing incompatible resume",
                cli.out.display(),
                completed.len(),
                meta_path.display()
            ));
        }
        write_sidecar(&meta_path, &expected_config)?;
    }

    if truncated {
        eprintln!(
            "Recovered {}: truncated interrupted tail; {} completed records retained.",
            cli.out.display(),
            completed.len()
        );
    } else if !completed.is_empty() {
        eprintln!(
            "Resuming {}: {} completed records already present.",
            cli.out.display(),
            completed.len()
        );
    }

    if let Some(limit) = cli.limit
        && completed.len() >= limit
    {
        eprintln!(
            "Already at or above --limit ({} >= {}); nothing to do.",
            completed.len(),
            limit
        );
        return Ok(());
    }

    out_file
        .seek(SeekFrom::End(0))
        .map_err(|e| format!("seek output {}: {e}", cli.out.display()))?;
    let writer = Arc::new(Mutex::new(BufWriter::new(out_file)));
    let io_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    let start = Instant::now();
    let deadline = start + Duration::from_secs_f64(cli.hours * 3600.0);
    let cancel = Arc::new(AtomicBool::new(false));
    let written_total = Arc::new(AtomicUsize::new(completed.len()));
    let skipped_fights = Arc::new(AtomicUsize::new(0));
    let patch = PatchData::bundled();

    let (tx, rx) = mpsc::sync_channel::<WorkItem>(workers * 4);
    let rx = Arc::new(Mutex::new(rx));

    let stop_watchdog = Arc::new(AtomicBool::new(false));
    let watchdog_cancel = Arc::clone(&cancel);
    let watchdog_stop = Arc::clone(&stop_watchdog);
    let watchdog = thread::spawn(move || {
        while !watchdog_stop.load(Ordering::Relaxed) {
            if Instant::now() >= deadline {
                watchdog_cancel.store(true, Ordering::Relaxed);
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
    });

    let mut producer_error: Option<String> = None;
    let mut next_index: u64 = 0;
    let mut skipped_rows: usize = 0;
    let mut skipped_rounds: usize = 0;

    thread::scope(|scope| {
        for _ in 0..workers {
            let rx = Arc::clone(&rx);
            let writer = Arc::clone(&writer);
            let io_error = Arc::clone(&io_error);
            let cancel = Arc::clone(&cancel);
            let written_total = Arc::clone(&written_total);
            let skipped_fights = Arc::clone(&skipped_fights);
            let limit = cli.limit;

            scope.spawn(move || {
                loop {
                    if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                        cancel.store(true, Ordering::Relaxed);
                        break;
                    }
                    let item = {
                        let guard = rx.lock().expect("work queue poisoned");
                        guard.recv().ok()
                    };
                    let Some(item) = item else {
                        break;
                    };
                    if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                        cancel.store(true, Ordering::Relaxed);
                        break;
                    }

                    let Ok(features) = extract_features(&item.board, patch) else {
                        skipped_fights.fetch_add(1, Ordering::Relaxed);
                        continue;
                    };
                    let Ok(mut deployment) =
                        tb_combat::from_snapshot(&item.board, "0", "1", item.map_id)
                    else {
                        skipped_fights.fetch_add(1, Ordering::Relaxed);
                        continue;
                    };
                    if let Some(source) = &item.standing_source {
                        deployment.inherit_standing_skills(source);
                    }
                    deployment.apply_recorded_seed(Some(item.seed));

                    let Ok(damage) = tb_combat::fight(deployment.clone(), &cancel) else {
                        skipped_fights.fetch_add(1, Ordering::Relaxed);
                        continue;
                    };

                    let record = BoardRecord {
                        layout: deployment,
                        engine: tb_combat::REVISION.into(),
                        source_build: item.source_build,
                        event: item.event,
                        plays: item.plays,
                        schema: SCHEMA_VERSION,
                        index: item.index,
                        battle: item.battle,
                        round: item.round,
                        build: TARGET_BUILD.to_owned(),
                        features,
                        damage,
                        winner: winner_from_damage(damage),
                    };

                    let Ok(line) = serde_json::to_string(&record) else {
                        skipped_fights.fetch_add(1, Ordering::Relaxed);
                        continue;
                    };

                    let mut out = writer.lock().expect("writer poisoned");
                    if let Some(max_total) = limit
                        && written_total.load(Ordering::Relaxed) >= max_total
                    {
                        cancel.store(true, Ordering::Relaxed);
                        break;
                    }
                    if let Err(e) = writeln!(out, "{line}").and_then(|()| out.flush()) {
                        let mut slot = io_error.lock().expect("io_error poisoned");
                        if slot.is_none() {
                            *slot = Some(format!("write output: {e}"));
                        }
                        cancel.store(true, Ordering::Relaxed);
                        break;
                    }
                    let count = written_total.fetch_add(1, Ordering::Relaxed) + 1;
                    if let Some(max_total) = limit
                        && count >= max_total
                    {
                        cancel.store(true, Ordering::Relaxed);
                        break;
                    }
                }
            });
        }
        // Drop outer receiver so tx.send() unblocks immediately if all workers exit early.
        drop(rx);

        let reader = match open_corpus_reader(&cli.input) {
            Ok(r) => r,
            Err(e) => {
                producer_error = Some(e);
                drop(tx);
                return;
            }
        };

        'rounds: for (row_idx, line) in reader.lines().enumerate() {
            if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                cancel.store(true, Ordering::Relaxed);
                break;
            }
            let line = match line {
                Ok(l) => l,
                Err(e) => {
                    producer_error = Some(format!(
                        "read {} line {}: {e}",
                        cli.input.display(),
                        row_idx + 1
                    ));
                    cancel.store(true, Ordering::Relaxed);
                    break;
                }
            };
            let Ok(row) = serde_json::from_str::<CorpusRow>(&line) else {
                skipped_rows += 1;
                continue;
            };
            let (board, map_id) = if let Some(snapshot) = row.snapshot.as_ref() {
                if row.build.as_deref() != Some(TARGET_BUILD)
                    || row.mode.as_deref() != Some("1v1")
                    || snapshot.round_number == 0
                    || !snapshot.players.contains_key("0")
                    || !snapshot.players.contains_key("1")
                {
                    skipped_rows += 1;
                    continue;
                }
                (snapshot.clone(), parse_map_id(row.map_id.as_ref()))
            } else {
                let Some(layout) = row.layout.as_ref() else {
                    skipped_rows += 1;
                    continue;
                };
                let Ok(layout_round) = u32::try_from(layout.round()) else {
                    skipped_rows += 1;
                    continue;
                };
                if row.build.as_deref() != Some(TOURNAMENT_BUILD)
                    || row.simulator_build.as_deref() != Some(tb_combat::game_build())
                    || layout.build() != tb_combat::game_build()
                    || layout_round == 0
                    || row.round.is_some_and(|r| r != layout_round)
                {
                    skipped_rows += 1;
                    continue;
                }
                match tournament_board(layout, &row) {
                    Ok(board) => (board, parse_map_id(row.map_id.as_ref())),
                    Err(_) => {
                        skipped_rows += 1;
                        continue;
                    }
                }
            };

            let battle = anonymous_battle_group(row.battle.as_deref(), row_idx);
            let recorded_seed = extract_recorded_seed(row.layout.as_ref());
            let standing_source = row.layout.clone();
            let mut d = build_decision(board, row.layout.as_ref(), map_id);
            if tb_actions::project_positions(&mut d, patch).is_err() {
                skipped_rounds += 1;
                continue;
            }

            d.own_blue = true;
            if tb_combat::shop::resolve(&mut d, patch).is_err() {
                skipped_rounds += 1;
                continue;
            }
            let Ok(blue_plays) = tb_actions::generate(&d, patch) else {
                skipped_rounds += 1;
                continue;
            };

            d.own_blue = false;
            if tb_combat::shop::resolve(&mut d, patch).is_err() {
                skipped_rounds += 1;
                continue;
            }
            let Ok(red_plays) = tb_actions::generate(&d, patch) else {
                skipped_rounds += 1;
                continue;
            };

            let pairs = sample_action_pairs(
                blue_plays.len(),
                red_plays.len(),
                cli.pairs_per_round,
                row_idx,
                cli.seed,
            );

            for (bi, ri) in pairs {
                // Bound the deterministic candidate prefix, independent of worker finish order.
                if cli.limit.is_some_and(|limit| next_index >= limit as u64) {
                    break 'rounds;
                }
                let index = next_index;
                next_index += 1;

                if completed.contains(&index) {
                    continue;
                }
                if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
                    cancel.store(true, Ordering::Relaxed);
                    break;
                }

                let board = combine_plays(&blue_plays[bi], &red_plays[ri], &d.red);
                let seed = recorded_seed.unwrap_or_else(|| deterministic_seed(index, cli.seed));
                let item = WorkItem {
                    source_build: row.build.clone().unwrap(),
                    event: row.event.clone(),
                    plays: [&blue_plays[bi], &red_plays[ri]].map(|p| (p.label.clone(), p.cost)),
                    index,
                    battle: battle.clone(),
                    round: d.round.round_number,
                    map_id: d.map_id,
                    seed,
                    board,
                    standing_source: standing_source.clone(),
                };
                if tx.send(item).is_err() {
                    break;
                }
            }
        }

        drop(tx);
    });

    stop_watchdog.store(true, Ordering::Relaxed);
    let _ = watchdog.join();

    if let Some(err) = producer_error {
        return Err(err);
    }
    if let Some(err) = io_error.lock().expect("io_error poisoned").take() {
        return Err(err);
    }

    {
        let mut out = writer.lock().expect("writer poisoned");
        out.flush()
            .and_then(|()| out.get_ref().sync_data())
            .map_err(|e| format!("flush/sync output {}: {e}", cli.out.display()))?;
    }

    if next_index == 0 && !cancel.load(Ordering::Relaxed) {
        return Err(format!(
            "no eligible build-{TARGET_BUILD} 1v1 rows found in {}",
            cli.input.display()
        ));
    }

    let final_total = written_total.load(Ordering::Relaxed);
    let added = final_total.saturating_sub(completed.len());
    eprintln!(
        "Done in {:.1}s: total={} (+{} new), skipped_rows={}, skipped_rounds={}, skipped_fights={}, feature_len={}",
        start.elapsed().as_secs_f64(),
        final_total,
        added,
        skipped_rows,
        skipped_rounds,
        skipped_fights.load(Ordering::Relaxed),
        patch.units.len() * 2 + 23
    );

    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tb_domain::{BoardUnit, UnitStatus};

    fn sample_unit(id: &str, unit_id: &str, level: u8, x: f64, y: f64) -> BoardUnit {
        BoardUnit {
            instance_id: id.to_owned(),
            unit_id: unit_id.to_owned(),
            level,
            x,
            y,
            orientation: None,
            position_known: true,
            tech_ids: Vec::new(),
            item_id: None,
            status: UnitStatus::Existing,
        }
    }

    fn empty_player(id: &str) -> PlayerRoundState {
        PlayerRoundState {
            player_id: id.to_owned(),
            specialist_id: None,
            active_officer_ids: Vec::new(),
            supply_spent: 0.0,
            checkpoint_supply: None,
            supply_available: None,
            estimated_army_value: 0.0,
            deployments_used: 0,
            reactor_hp: None,
            unlocked_units: Vec::new(),
            active_spells: Vec::new(),
            tower_upgrades: Vec::new(),
            devices: Vec::new(),
            units: Vec::new(),
            removed_units: Vec::new(),
            actions: Vec::new(),
        }
    }

    #[test]
    fn winner_from_damage_maps_blue_red_and_draw() {
        assert_eq!(winner_from_damage([0, 300]), 1);
        assert_eq!(winner_from_damage([300, 0]), -1);
        assert_eq!(winner_from_damage([0, 0]), 0);
        assert_eq!(winner_from_damage([150, 150]), 0);
    }

    #[test]
    fn deterministic_seed_is_positive_and_reproducible() {
        let a = deterministic_seed(42, 0x1234);
        let b = deterministic_seed(42, 0x1234);
        let c = deterministic_seed(43, 0x1234);
        assert!(a > 0);
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn sample_action_pairs_includes_save_is_unique_and_deterministic() {
        let p1 = sample_action_pairs(10, 8, 6, 7, 99);
        let p2 = sample_action_pairs(10, 8, 6, 7, 99);
        assert_eq!(p1, p2);
        assert_eq!(p1.len(), 6);
        assert!(p1.contains(&(0, 0)));
        assert!(p1.iter().any(|&(b, r)| b == 0 && r > 0));
        assert!(p1.iter().any(|&(b, r)| b > 0 && r == 0));
        let unique: BTreeSet<_> = p1.iter().copied().collect();
        assert_eq!(unique.len(), p1.len());
    }

    #[test]
    fn features_are_fixed_length_finite_and_antisymmetric() {
        let patch = PatchData::bundled();
        let mut unit_ids = patch.units.keys();
        let u0 = unit_ids.next().expect("catalog has units").clone();
        let u1 = unit_ids.next().expect("catalog has 2+ units").clone();

        let mut p0 = empty_player("0");
        p0.units.push(sample_unit("a1", &u0, 2, -120.0, -40.0));
        p0.units.push(sample_unit("a2", &u1, 1, 30.0, -90.0));
        p0.unlocked_units.push(u0.clone());

        let mut p1 = empty_player("1");
        p1.units.push(sample_unit("b1", &u1, 3, 50.0, 60.0));

        let mut players = BTreeMap::new();
        players.insert("0".to_owned(), p0.clone());
        players.insert("1".to_owned(), p1.clone());
        let board = RoundSnapshot {
            round_number: 3,
            players,
            outcome: None,
        };

        // Swap blue and red, mirroring y -> -y so forwardness is preserved.
        let mut p0_swapped = p1;
        p0_swapped.player_id = "0".to_owned();
        for u in &mut p0_swapped.units {
            u.y = -u.y;
        }
        let mut p1_swapped = p0;
        p1_swapped.player_id = "1".to_owned();
        for u in &mut p1_swapped.units {
            u.y = -u.y;
        }
        let mut swapped_players = BTreeMap::new();
        swapped_players.insert("0".to_owned(), p0_swapped);
        swapped_players.insert("1".to_owned(), p1_swapped);
        let swapped = RoundSnapshot {
            round_number: 3,
            players: swapped_players,
            outcome: None,
        };

        let f_orig = extract_features(&board, patch).expect("orig features");
        let f_swap = extract_features(&swapped, patch).expect("swapped features");

        assert_eq!(f_orig.len(), patch.units.len() * 2 + 23);
        assert_eq!(f_orig.len(), f_swap.len());
        assert!(f_orig.iter().all(|v| v.is_finite()));
        assert!(f_swap.iter().all(|v| v.is_finite()));

        for (a, b) in f_orig.iter().zip(&f_swap) {
            assert!((a + b).abs() < 1e-9, "expected antisymmetry: {a} vs {b}");
        }
    }

    fn test_layout() -> tb_combat::Deployment {
        serde_json::from_str(include_str!("../../../fixtures/fight-2386.json")).unwrap()
    }

    #[test]
    fn recover_truncates_interrupted_tail_and_resumes_by_index() {
        let mut tmp = tempfile::NamedTempFile::new().expect("temp file");
        let line0 = serde_json::to_string(&BoardRecord {
            layout: test_layout(),
            engine: tb_combat::REVISION.into(),
            source_build: TARGET_BUILD.into(),
            event: None,
            plays: Default::default(),
            schema: SCHEMA_VERSION,
            index: 0,
            battle: "anon-0001".to_owned(),
            round: 2,
            build: TARGET_BUILD.to_owned(),
            features: vec![0.0, 1.5],
            damage: [0, 200],
            winner: 1,
        })
        .unwrap();
        let line1 = serde_json::to_string(&BoardRecord {
            layout: test_layout(),
            engine: tb_combat::REVISION.into(),
            source_build: TARGET_BUILD.into(),
            event: None,
            plays: Default::default(),
            schema: SCHEMA_VERSION,
            index: 2,
            battle: "anon-0001".to_owned(),
            round: 2,
            build: TARGET_BUILD.to_owned(),
            features: vec![-0.5, 0.0],
            damage: [100, 0],
            winner: -1,
        })
        .unwrap();

        writeln!(tmp, "{line0}").unwrap();
        writeln!(tmp, "{line1}").unwrap();
        // Simulate an interrupted partial JSON line without trailing newline.
        write!(tmp, "{{\"schema\":1,\"index\":3,\"battle\":\"anon").unwrap();
        tmp.flush().unwrap();

        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(tmp.path())
            .expect("open temp file");
        let (completed, truncated) =
            recover_and_load_completed(&mut file, tmp.path()).expect("recover");
        assert!(truncated);
        assert_eq!(completed, BTreeSet::from([0u64, 2u64]));

        let remaining = std::fs::read_to_string(tmp.path()).expect("read back");
        assert_eq!(remaining.lines().count(), 2);
        assert!(remaining.ends_with('\n'));
    }

    #[test]
    fn recover_refuses_to_truncate_unrecognized_or_invalid_complete_rows() {
        let mut non_gen = tempfile::NamedTempFile::new().expect("temp file");
        write!(non_gen, "not a generator file").unwrap();
        non_gen.flush().unwrap();
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(non_gen.path())
            .unwrap();
        assert!(recover_and_load_completed(&mut f, non_gen.path()).is_err());
        assert_eq!(
            std::fs::read_to_string(non_gen.path()).unwrap(),
            "not a generator file"
        );

        let mut bad_row = tempfile::NamedTempFile::new().expect("temp file");
        let valid = serde_json::to_string(&BoardRecord {
            layout: test_layout(),
            engine: tb_combat::REVISION.into(),
            source_build: TARGET_BUILD.into(),
            event: None,
            plays: Default::default(),
            schema: SCHEMA_VERSION,
            index: 0,
            battle: "anon-0001".to_owned(),
            round: 2,
            build: TARGET_BUILD.to_owned(),
            features: vec![0.0, 1.5],
            damage: [0, 200],
            winner: 1,
        })
        .unwrap();
        writeln!(bad_row, "{valid}").unwrap();
        writeln!(bad_row, "{{\"not\":\"a valid board record\"}}").unwrap();
        bad_row.flush().unwrap();
        let mut f2 = OpenOptions::new()
            .read(true)
            .write(true)
            .open(bad_row.path())
            .unwrap();
        assert!(recover_and_load_completed(&mut f2, bad_row.path()).is_err());
        assert_eq!(
            std::fs::read_to_string(bad_row.path())
                .unwrap()
                .lines()
                .count(),
            2
        );
    }

    #[test]
    fn sidecar_rejects_incompatible_resume_config() {
        let dir = tempfile::tempdir().expect("temp dir");
        let out = dir.path().join("boards.jsonl");
        let meta = sidecar_path(&out);
        let cfg = RunConfig {
            generator: 1,
            schema: SCHEMA_VERSION,
            build: TARGET_BUILD.to_owned(),
            input_sha256: "abc123".to_owned(),
            seed: 42,
            pairs_per_round: 6,
        };
        write_sidecar(&meta, &cfg).expect("write sidecar");
        assert!(verify_existing_sidecar(&meta, &cfg).expect("matching sidecar"));

        let mut wrong_seed = cfg.clone();
        wrong_seed.seed = 99;
        assert!(verify_existing_sidecar(&meta, &wrong_seed).is_err());
    }

    #[test]
    fn tournament_board_maps_players_unlocks_and_upgrade_status() {
        let patch = PatchData::bundled();
        let mut unit_ids = patch.units.keys();
        let u0 = unit_ids.next().expect("unit").clone();
        let u1 = unit_ids.next().expect("second unit").clone();

        let mut p0 = empty_player("0");
        p0.units.push(sample_unit("0", &u0, 1, -100.0, -100.0));
        p0.units.push(sample_unit("1", &u1, 2, 0.0, -100.0));
        let mut p1 = empty_player("1");
        p1.units.push(sample_unit("0", &u0, 1, 100.0, 100.0));
        let mut players = BTreeMap::new();
        players.insert("0".to_owned(), p0);
        players.insert("1".to_owned(), p1);
        let snapshot = RoundSnapshot {
            round_number: 3,
            players,
            outcome: None,
        };
        let layout = tb_combat::from_snapshot(&snapshot, "0", "1", Some(1021)).expect("layout");
        let row = CorpusRow {
            event: None,
            build: Some(TOURNAMENT_BUILD.to_owned()),
            mode: None,
            map_id: Some(serde_json::json!(1021)),
            battle: Some("battle".to_owned()),
            snapshot: None,
            layout: None,
            simulator_build: Some(tb_combat::game_build().to_owned()),
            round: Some(3),
            context: Some([
                TournamentContext {
                    unlocked_units: vec!["fang".to_owned()],
                },
                TournamentContext {
                    unlocked_units: vec!["fang".to_owned(), "fang".to_owned()],
                },
            ]),
            actions: Some([
                vec![serde_json::json!({"type": "upgrade_unit", "index": 1})],
                Vec::new(),
            ]),
        };

        let board = tournament_board(&layout, &row).expect("tournament board");
        assert_eq!(board.round_number, 3);
        assert!(board.players.contains_key("0"));
        assert!(board.players.contains_key("1"));
        assert_eq!(board.players["0"].player_id, "0");
        assert_eq!(board.players["1"].player_id, "1");
        let fang_id = tb_combat::unit_type_id("fang").expect("fang type id");
        assert!(board.players["0"].unlocked_units.contains(&fang_id));
        assert_eq!(
            board.players["1"]
                .unlocked_units
                .iter()
                .filter(|id| *id == &fang_id)
                .count(),
            1
        );
        let upgraded = board.players["0"]
            .units
            .iter()
            .filter(|u| u.status == UnitStatus::Upgraded)
            .map(|u| u.instance_id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(upgraded, vec!["1"]);
    }

    #[test]
    fn record_serialization_matches_schema_v2() {
        let rec = BoardRecord {
            layout: test_layout(),
            engine: tb_combat::REVISION.into(),
            source_build: TARGET_BUILD.into(),
            event: None,
            plays: Default::default(),
            schema: SCHEMA_VERSION,
            index: 7,
            battle: "anon-abcd".to_owned(),
            round: 4,
            build: TARGET_BUILD.to_owned(),
            features: vec![100.0, -50.0, 0.0],
            damage: [0, 450],
            winner: 1,
        };
        let v: serde_json::Value = serde_json::to_value(&rec).unwrap();
        let decoded: BoardRecord = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(
            tb_combat::fight(decoded.layout, &AtomicBool::new(false)).unwrap(),
            [300, 0]
        );
        assert_eq!(v["schema"], 2);
        assert_eq!(v["index"], 7);
        assert_eq!(v["battle"], "anon-abcd");
        assert_eq!(v["round"], 4);
        assert_eq!(v["build"], "2386");
        assert_eq!(v["damage"], serde_json::json!([0, 450]));
        assert_eq!(v["winner"], 1);
    }
}
