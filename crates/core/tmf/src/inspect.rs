//! Summarize a canonical TMF 0.4 corpus directory or one slice of it.
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use serde_json::{Map, Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use crate::{
    corpus,
    error::Result,
    schema::{TABLES, rows_from_batch},
};

const MATCH_TABLES: [&str; 3] = ["match_meta", "raw_commands", "raw_extensions"];
const OUTCOME_TABLES: [&str; 2] = ["round_outcomes", "unit_outcomes"];

struct Filters {
    root: PathBuf,
    source: Option<String>,
    build: Option<String>,
    rounds: Option<BTreeSet<i32>>,
    evaluator: Option<String>,
    limit: usize,
    as_json: bool,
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

fn parse_round_component(name: &str) -> Option<i32> {
    name.strip_prefix("round=")?.parse().ok()
}

fn table_files_under(root: &Path, table: &str, filters: &Filters) -> Result<Vec<PathBuf>> {
    let match_table = MATCH_TABLES.contains(&table);
    let outcome_table = OUTCOME_TABLES.contains(&table);
    let mut out = Vec::new();
    let Ok(sources) = fs::read_dir(root) else {
        return Ok(out);
    };
    for source in sources {
        let source = source?;
        let source_name = source.file_name().to_string_lossy().to_string();
        let Some(source_value) = source_name.strip_prefix("source=") else {
            continue;
        };
        if !source.file_type()?.is_dir() {
            continue;
        }
        if let Some(want) = &filters.source
            && want != source_value
        {
            continue;
        }
        for build in fs::read_dir(source.path())? {
            let build = build?;
            let build_name = build.file_name().to_string_lossy().to_string();
            let Some(build_value) = build_name.strip_prefix("build=") else {
                continue;
            };
            if !build.file_type()?.is_dir() {
                continue;
            }
            if let Some(want) = &filters.build
                && want != build_value
            {
                continue;
            }
            if match_table {
                let dir = build.path().join("matches");
                out.extend(corpus::table_files(&dir, table)?);
                continue;
            }
            for round in fs::read_dir(build.path())? {
                let round = round?;
                let round_name = round.file_name().to_string_lossy().to_string();
                let Some(round_value) = parse_round_component(&round_name) else {
                    continue;
                };
                if !round.file_type()?.is_dir() {
                    continue;
                }
                if let Some(want) = &filters.rounds
                    && !want.contains(&round_value)
                {
                    continue;
                }
                if outcome_table {
                    let outcomes = round.path().join("outcomes");
                    let Ok(evals) = fs::read_dir(&outcomes) else {
                        continue;
                    };
                    for eval in evals {
                        let eval = eval?;
                        let eval_name = eval.file_name().to_string_lossy().to_string();
                        let Some(eval_value) = eval_name.strip_prefix("evaluator=") else {
                            continue;
                        };
                        if !eval.file_type()?.is_dir() {
                            continue;
                        }
                        if let Some(want) = &filters.evaluator
                            && want != eval_value
                        {
                            continue;
                        }
                        out.extend(corpus::table_files(&eval.path(), table)?);
                    }
                } else {
                    out.extend(corpus::table_files(&round.path(), table)?);
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

fn table_index(table: &str) -> Option<usize> {
    TABLES.iter().position(|(name, _)| *name == table)
}

fn parquet_rows(path: &Path) -> Result<u64> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(path)?)?;
    Ok(builder.metadata().file_metadata().num_rows().try_into()?)
}

fn sample_rows(paths: &[PathBuf], table: usize, remaining: usize) -> Result<Vec<V>> {
    let mut rows = Vec::new();
    for path in paths {
        if rows.len() >= remaining {
            break;
        }
        let reader = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(path)?)?.build()?;
        for batch in reader {
            let batch = batch?;
            let mut parsed = rows_from_batch(table, &batch)?;
            let take = remaining - rows.len();
            if parsed.len() > take {
                parsed.truncate(take);
            }
            rows.extend(parsed);
            if rows.len() >= remaining {
                break;
            }
        }
    }
    Ok(rows)
}

fn default_root() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set; pass --root")?;
    Ok(PathBuf::from(home).join(".local/share/tactibellum/corpus"))
}

fn parse_args(args: &[String]) -> Result<Filters> {
    let mut filters = Filters {
        root: default_root()?,
        source: None,
        build: None,
        rounds: None,
        evaluator: None,
        limit: 1,
        as_json: false,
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
            "--root" => filters.root = PathBuf::from(next("--root")?),
            "--source" => filters.source = Some(next("--source")?),
            "--build" => filters.build = Some(next("--build")?),
            "--round" => {
                let spec = next("--round")?;
                let rounds = filters.rounds.get_or_insert_with(BTreeSet::new);
                rounds.extend(parse_rounds(&spec)?);
            }
            "--rounds" => {
                let spec = next("--rounds")?;
                let rounds = filters.rounds.get_or_insert_with(BTreeSet::new);
                rounds.extend(parse_rounds(&spec)?);
            }
            "--evaluator" => filters.evaluator = Some(next("--evaluator")?),
            "--limit" => filters.limit = next("--limit")?.parse()?,
            "--json" => filters.as_json = true,
            other => return Err(format!("unknown inspect argument: {other}").into()),
        }
        i += 1;
    }
    Ok(filters)
}

pub fn run(args: &[String]) -> Result<()> {
    let filters = parse_args(args)?;
    let mut counts = BTreeMap::<String, u64>::new();
    let mut sample_paths: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for (table, _) in TABLES {
        let files = table_files_under(&filters.root, table, &filters)?;
        let mut rows = 0u64;
        for path in &files {
            rows += parquet_rows(path)?;
        }
        if !files.is_empty() {
            counts.insert(table.to_owned(), rows);
            sample_paths.insert(table.to_owned(), files);
        }
    }
    let mut samples = Vec::new();
    let mut remaining = filters.limit;
    for (table, _) in TABLES {
        if remaining == 0 {
            break;
        }
        let Some(paths) = sample_paths.get(table) else {
            continue;
        };
        let Some(index) = table_index(table) else {
            continue;
        };
        let rows = sample_rows(paths, index, remaining)?;
        remaining = remaining.saturating_sub(rows.len());
        for row in rows {
            samples.push(json!({"table": table, "row": row}));
        }
    }
    let mut filter_json = Map::new();
    if let Some(source) = &filters.source {
        filter_json.insert("source".into(), json!(source));
    }
    if let Some(build) = &filters.build {
        filter_json.insert("build".into(), json!(build));
    }
    if let Some(rounds) = &filters.rounds {
        filter_json.insert("rounds".into(), json!(rounds));
    }
    if let Some(evaluator) = &filters.evaluator {
        filter_json.insert("evaluator".into(), json!(evaluator));
    }
    if filters.as_json {
        println!(
            "{}",
            json!({
                "root": filters.root,
                "filters": filter_json,
                "tables": counts,
                "samples": samples,
            })
        );
    } else {
        println!("corpus: {}", filters.root.display());
        if !filter_json.is_empty() {
            let filters = V::Object(filter_json);
            println!("filters: {filters}");
        }
        for (table, rows) in &counts {
            println!("{table}: {rows}");
        }
        for sample in &samples {
            let table = sample["table"].as_str().unwrap_or_default();
            println!("sample {table}: {}", sample["row"]);
        }
    }
    Ok(())
}
