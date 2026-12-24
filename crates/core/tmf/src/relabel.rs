//! Parallel round-isolated Mechcore outcome labels for an existing corpus.
use crate::{corpus, error::Result, schema::TABLES};
use rayon::prelude::{IntoParallelRefIterator, ParallelIterator};
use serde_json::Value as Json;
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

const SOURCE_DEFAULT: &str = "tournament";
const BUILD_DEFAULT: &str = "2340";
const FAILURES_FILE: &str = "failures.jsonl";
type BoardResult = (String, std::result::Result<(V, Vec<V>), String>);

/// Labels name the simulator's rules, so another engine build writes its own partition.
fn default_evaluator() -> String {
    format!("mechcore_{}", tb_combat::simulator_build())
}

struct Options {
    root: PathBuf,
    source: String,
    build: String,
    evaluator: String,
    rounds: Option<BTreeSet<i32>>,
    limit: Option<usize>,
    threads: usize,
    overwrite: bool,
}

fn default_root() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set; pass --root")?;
    Ok(PathBuf::from(home).join(".local/share/tactibellum/corpus"))
}

fn parse_rounds(spec: &str) -> Result<BTreeSet<i32>> {
    let mut out = BTreeSet::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once("..") {
            let a: i32 = a.parse()?;
            let b: i32 = b.parse()?;
            for r in a..=b {
                out.insert(r);
            }
        } else {
            out.insert(part.parse()?);
        }
    }
    Ok(out)
}

fn parse_args(args: &[String]) -> Result<Options> {
    let default_threads = num_cpus::get().saturating_sub(1).max(1);
    let mut options = Options {
        root: default_root()?,
        source: SOURCE_DEFAULT.to_owned(),
        build: BUILD_DEFAULT.to_owned(),
        evaluator: default_evaluator(),
        rounds: None,
        limit: None,
        threads: default_threads,
        overwrite: false,
    };
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let mut next = |name: &str| -> Result<String> {
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("missing value for {name}").into())
        };
        match arg.as_str() {
            "--root" => options.root = PathBuf::from(next("--root")?),
            "--source" => options.source = next("--source")?,
            "--build" => options.build = next("--build")?,
            "--evaluator" => options.evaluator = next("--evaluator")?,
            "--rounds" => {
                let spec = next("--rounds")?;
                let rounds = options.rounds.get_or_insert_with(BTreeSet::new);
                rounds.extend(parse_rounds(&spec)?);
            }
            "--limit" => options.limit = Some(next("--limit")?.parse()?),
            "--threads" => options.threads = next("--threads")?.parse()?,
            "--overwrite" => options.overwrite = true,
            other => return Err(format!("unknown relabel argument: {other}").into()),
        }
        i += 1;
    }
    if options.threads == 0 {
        return Err("--threads must be at least 1".into());
    }
    Ok(options)
}

fn rounds_root(root: &Path, source: &str, build: &str) -> PathBuf {
    root.join(format!("source={source}/build={build}"))
}

fn available_rounds(dir: &Path) -> Result<BTreeSet<i32>> {
    let mut rounds = BTreeSet::new();
    if !dir.exists() {
        return Ok(rounds);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(value) = name.strip_prefix("round=") else {
            continue;
        };
        if entry.file_type()?.is_dir()
            && let Ok(round) = value.parse::<i32>()
        {
            rounds.insert(round);
        }
    }
    Ok(rounds)
}

fn load_layouts(
    build_dir: &Path,
    rounds: &BTreeSet<i32>,
) -> Result<BTreeMap<(String, i32), Vec<u8>>> {
    let matches_dir = build_dir.join("matches");
    let rows = corpus::read_table_rows(&matches_dir, "raw_extensions")?;
    let mut layouts = BTreeMap::new();
    for row in rows {
        if !matches!(
            row["key"].as_str(),
            Some("tournament_round" | crate::pack::PROJECTED_ROUND)
        ) {
            continue;
        }
        let round = row["round"].as_i64().and_then(|r| i32::try_from(r).ok());
        let Some(round) = round else {
            continue;
        };
        if !rounds.contains(&round) {
            continue;
        }
        let Some(match_id) = row["match_id"].as_str() else {
            continue;
        };
        let Some(encoded) = row["value"].as_str() else {
            continue;
        };
        let bytes = hex::decode(encoded)?;
        let round_row: Json = serde_json::from_slice(&bytes)?;
        if round_row["layout"].is_null() {
            continue;
        }
        let layout_bytes = serde_json::to_vec(&round_row["layout"])?;
        layouts.insert((match_id.to_owned(), round), layout_bytes);
    }
    Ok(layouts)
}

fn unit_rows(
    side: u8,
    match_id: &str,
    round: u32,
    evaluator: &str,
    labels: &Json,
) -> std::result::Result<(i64, Vec<V>), String> {
    let key = ["blue", "red"][usize::from(side)];
    let outcome = &labels["outcome"][key];
    let core_damage = outcome["core_damage"]
        .as_i64()
        .ok_or("missing core damage")?;
    let units = outcome["units"].as_array().ok_or("missing outcome units")?;
    let mut rows = Vec::with_capacity(units.len());
    for unit in units {
        let index = unit["index"].as_i64().ok_or("missing unit index")?;
        let squad_uid = index
            .checked_mul(2)
            .and_then(|n| n.checked_add(i64::from(side)))
            .ok_or("squad uid overflow")?;
        let alive = unit["alive"].as_f64().ok_or("missing unit alive")?;
        let max_hp = unit["max_hp"].as_f64().ok_or("missing unit max_hp")?;
        let hp = unit["hp"].as_f64().ok_or("missing unit hp")?;
        let ratio = if max_hp > 0.0 {
            Some(hp / max_hp)
        } else {
            None
        };
        rows.push(json!({
            "match_id": match_id,
            "round": round,
            "evaluator": evaluator,
            "squad_uid": squad_uid,
            "survived": alive > 0.0,
            "remaining_hp_ratio": ratio,
            "damage_dealt": unit["damage"].clone(),
            "kills": unit["kills"].clone(),
        }));
    }
    Ok((core_damage, rows))
}

fn simulate_board(
    match_id: &str,
    round: u32,
    evaluator: &str,
    layout_bytes: &[u8],
) -> std::result::Result<(V, Vec<V>), String> {
    let layout: tb_combat::Deployment =
        serde_json::from_slice(layout_bytes).map_err(|e| e.to_string())?;
    let labels = tb_combat::research_labels(&layout)
        .map_err(|e| format!("{match_id} round {round}: {e}"))?;
    let (blue_damage, blue_units) = unit_rows(0, match_id, round, evaluator, &labels)?;
    let (red_damage, red_units) = unit_rows(1, match_id, round, evaluator, &labels)?;
    let hp_delta = red_damage - blue_damage;
    let winner = if hp_delta > 0 {
        0
    } else if hp_delta < 0 {
        1
    } else {
        -1
    };
    let outcome = json!({
        "match_id": match_id,
        "round": round,
        "evaluator": evaluator,
        "winner": winner,
        "hp_delta": hp_delta,
    });
    let mut units = blue_units;
    units.extend(red_units);
    Ok((outcome, units))
}

fn table_rows(dir: &Path, table: &str) -> Result<u64> {
    let mut total = 0u64;
    for path in corpus::table_files(dir, table)? {
        let builder = parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder::try_new(
            fs::File::open(&path)?,
        )?;
        total += u64::try_from(builder.metadata().file_metadata().num_rows())?;
    }
    Ok(total)
}

fn failure_rows(dir: &Path) -> Result<u64> {
    let path = dir.join(FAILURES_FILE);
    if !path.exists() {
        return Ok(0);
    }
    let reader = std::io::BufReader::new(fs::File::open(path)?);
    let mut count = 0u64;
    for line in std::io::BufRead::lines(reader) {
        if !line?.trim().is_empty() {
            count += 1;
        }
    }
    Ok(count)
}

fn outcome_complete(dir: &Path, expected_boards: u64) -> Result<bool> {
    if corpus::table_files(dir, "round_outcomes")?.is_empty()
        || corpus::table_files(dir, "unit_outcomes")?.is_empty()
    {
        return Ok(false);
    }
    Ok(table_rows(dir, "round_outcomes")? + failure_rows(dir)? == expected_boards)
}

fn write_failures(dir: &Path, failures: &[V]) -> Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FAILURES_FILE);
    if failures.is_empty() {
        if path.exists() {
            fs::remove_file(&path)?;
        }
        return Ok(());
    }
    let tmp = dir.join(format!(".{FAILURES_FILE}.tmp"));
    {
        let mut file = fs::File::create(&tmp)?;
        for failure in failures {
            serde_json::to_writer(&mut file, failure)?;
            file.write_all(b"\n")?;
        }
        file.sync_all()?;
    }
    fs::rename(&tmp, &path)?;
    Ok(())
}

fn relabel(options: &Options) -> Result<()> {
    let build_dir = rounds_root(&options.root, &options.source, &options.build);
    let mut rounds = available_rounds(&build_dir)?;
    if let Some(wanted) = &options.rounds {
        rounds.retain(|round| wanted.contains(round));
    }
    if rounds.is_empty() {
        return Err(format!("no round folders under {}", build_dir.display()).into());
    }
    let layouts = load_layouts(&build_dir, &rounds)?;
    if options.limit.is_none() && layouts.is_empty() {
        return Err("no round layouts found".into());
    }
    let total_boards = options
        .limit
        .map_or(layouts.len(), |limit| limit.min(layouts.len()));
    let outcome_dir = |round: i32| {
        build_dir.join(format!(
            "round={round:02}/outcomes/evaluator={}",
            options.evaluator
        ))
    };
    let mut pending = Vec::new();
    for round in &rounds {
        let dir = outcome_dir(*round);
        let expected = layouts
            .keys()
            .filter(|(_, board_round)| *board_round == *round)
            .count() as u64;
        if !options.overwrite && outcome_complete(&dir, expected)? {
            println!("round {round:02}: complete, skipping {}", dir.display());
            continue;
        }
        pending.push(*round);
    }
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(options.threads)
        .build()?;
    let started = Instant::now();
    let mut processed = 0usize;
    for round in pending {
        if options.limit.is_some_and(|limit| processed >= limit) {
            break;
        }
        let round_u32 = u32::try_from(round)?;
        let mut boards = Vec::new();
        for ((match_id, board_round), layout) in &layouts {
            if *board_round != round {
                continue;
            }
            if options
                .limit
                .is_some_and(|limit| processed + boards.len() >= limit)
            {
                break;
            }
            boards.push((match_id.clone(), layout.clone()));
        }
        if boards.is_empty() {
            continue;
        }
        let round_started = Instant::now();
        let results: Vec<BoardResult> = pool.install(|| {
            boards
                .par_iter()
                .map(|(match_id, layout)| {
                    let result = simulate_board(match_id, round_u32, &options.evaluator, layout);
                    (match_id.clone(), result)
                })
                .collect()
        });
        let mut outcomes = Vec::with_capacity(results.len());
        let mut units = Vec::new();
        let mut failures = Vec::new();
        for (match_id, result) in results {
            match result {
                Ok((outcome, mut rows)) => {
                    outcomes.push(outcome);
                    units.append(&mut rows);
                }
                Err(error) => {
                    eprintln!("round {round:02}: skipping {match_id}: {error}");
                    failures.push(json!({
                        "match_id": match_id,
                        "round": round,
                        "evaluator": options.evaluator,
                        "error": error,
                    }));
                }
            }
        }
        let dir = outcome_dir(round);
        corpus::write_table_dir(
            &dir,
            TABLES
                .iter()
                .position(|(name, _)| *name == "round_outcomes")
                .ok_or("round_outcomes table missing")?,
            &outcomes,
            true,
        )?;
        corpus::write_table_dir(
            &dir,
            TABLES
                .iter()
                .position(|(name, _)| *name == "unit_outcomes")
                .ok_or("unit_outcomes table missing")?,
            &units,
            true,
        )?;
        write_failures(&dir, &failures)?;
        let count = boards.len();
        processed += count;
        let elapsed = round_started.elapsed().as_secs_f64().max(1e-9);
        let total_elapsed = started.elapsed().as_secs_f64().max(1e-9);
        let rate = count as f64 / elapsed;
        let average = processed as f64 / total_elapsed;
        let remaining = total_boards.saturating_sub(processed);
        let eta = if average > 0.0 {
            remaining as f64 / average
        } else {
            0.0
        };
        let failed_note = if failures.is_empty() {
            String::new()
        } else {
            format!(", {} failed", failures.len())
        };
        println!(
            "round {round:02}: {count} boards in {elapsed:.2}s ({rate:.1} boards/s){failed_note}, total {processed}/{total_boards}, ETA {eta:.0}s"
        );
        let _ = std::io::stderr().flush();
    }
    corpus::finalize(&options.root)?;
    Ok(())
}

pub fn run(args: &[String]) -> Result<()> {
    let options = parse_args(args)?;
    relabel(&options)
}

#[test]
fn relabel_writes_simulator_outcomes_and_resumes() -> Result<()> {
    use serde_json::json;
    let root = tempfile::tempdir()?;
    let build_dir = root.path().join("source=tournament/build=2340");
    let matches = build_dir.join("matches");
    std::fs::create_dir_all(&matches)?;
    let layout_value: Json =
        serde_json::from_str(include_str!("../../../../fixtures/fight-2409.json"))?;
    let line = json!({"layout": layout_value});
    let encoded = hex::encode(serde_json::to_vec(&line)?);
    let match_id = "00".repeat(32);
    let rows = vec![json!({
        "match_id": match_id,
        "round": 1,
        "key": "tournament_round",
        "value": encoded,
        "source": "tournament",
        "game_build": 2340,
    })];
    corpus::write_table_dir(&matches, 2, &rows, true)?;
    let round_dir = build_dir.join("round=01");
    corpus::write_table_dir(&round_dir, 3, &[], true)?;
    let options = Options {
        root: root.path().to_path_buf(),
        source: SOURCE_DEFAULT.to_owned(),
        build: BUILD_DEFAULT.to_owned(),
        evaluator: default_evaluator(),
        rounds: Some(BTreeSet::from([1])),
        limit: None,
        threads: 2,
        overwrite: false,
    };
    relabel(&options)?;
    let out = build_dir.join("round=01/outcomes/evaluator=mechcore_2409");
    let outcomes = corpus::read_table_rows(&out, "round_outcomes")?;
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0]["hp_delta"], -338);
    assert_eq!(outcomes[0]["winner"], 1);
    let units = corpus::read_table_rows(&out, "unit_outcomes")?;
    assert!(!units.is_empty());
    assert!(units.iter().all(|u| u["survived"].is_boolean()));
    assert!(root.path().join("manifest.json").exists());
    assert!(root.path().join("splits.parquet").exists());
    // Resume skips the complete round without rewriting or failing.
    relabel(&options)?;
    assert_eq!(corpus::read_table_rows(&out, "round_outcomes")?.len(), 1);
    Ok(())
}

#[test]
fn relabel_records_failed_boards_and_resumes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let build_dir = root.path().join("source=tournament/build=2340");
    let matches = build_dir.join("matches");
    std::fs::create_dir_all(&matches)?;
    let layout_value: Json =
        serde_json::from_str(include_str!("../../../../fixtures/fight-2409.json"))?;
    let good = hex::encode(serde_json::to_vec(&json!({"layout": layout_value}))?);
    let bad = hex::encode(serde_json::to_vec(&json!({"layout": {"kind": "layout"}}))?);
    let rows = vec![
        json!({
            "match_id": "00".repeat(32),
            "round": 1,
            "key": "tournament_round",
            "value": good,
            "source": "tournament",
            "game_build": 2340,
        }),
        json!({
            "match_id": "11".repeat(32),
            "round": 1,
            "key": "tournament_round",
            "value": bad,
            "source": "tournament",
            "game_build": 2340,
        }),
    ];
    corpus::write_table_dir(&matches, 2, &rows, true)?;
    let round_dir = build_dir.join("round=01");
    corpus::write_table_dir(&round_dir, 3, &[], true)?;
    let options = Options {
        root: root.path().to_path_buf(),
        source: SOURCE_DEFAULT.to_owned(),
        build: BUILD_DEFAULT.to_owned(),
        evaluator: default_evaluator(),
        rounds: Some(BTreeSet::from([1])),
        limit: None,
        threads: 2,
        overwrite: false,
    };
    relabel(&options)?;
    let out = build_dir.join("round=01/outcomes/evaluator=mechcore_2409");
    assert_eq!(corpus::read_table_rows(&out, "round_outcomes")?.len(), 1);
    let failures = fs::read_to_string(out.join(FAILURES_FILE))?;
    assert_eq!(failures.lines().count(), 1);
    assert!(failures.contains(&"11".repeat(32)));
    // The round counts the recorded failure as complete and resumes cleanly.
    relabel(&options)?;
    assert_eq!(corpus::read_table_rows(&out, "round_outcomes")?.len(), 1);
    Ok(())
}
