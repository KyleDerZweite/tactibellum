//! Canonical TMF 0.4 corpus directories: atomic partitioned Parquet, splits and manifest.
use super::{TABLES, Tables, V, batch, catalog_hash, fs, json, schema_hash};
use arrow_array::{Array, FixedSizeBinaryArray, Int32Array, RecordBatch, StringArray};
use arrow_schema::{DataType, Field, Schema};
use parquet::{
    arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder},
    basic::{Compression, ZstdLevel},
    file::properties::WriterProperties,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::TempDir;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub(super) const FORMAT_VERSION: &str = "0.4";
const CHUNK_ROWS: usize = 50_000;
const MATCH_TABLES: [usize; 3] = [0, 1, 2];
const ROUND_TABLES: [usize; 6] = [3, 6, 7, 8, 9, 10];
const OUTCOME_TABLES: [usize; 2] = [4, 5];

pub(super) fn table_index(name: &str) -> Option<usize> {
    TABLES.iter().position(|(table, _)| *table == name)
}

pub(super) fn annotate(tables: &mut Tables, source: &str, build: u64) {
    for (index, rows) in tables.iter_mut().enumerate() {
        for row in rows {
            if index == 0 {
                row["format_version"] = json!(FORMAT_VERSION);
            }
            row["source"] = json!(source);
            row["game_build"] = json!(build);
        }
    }
}

fn properties() -> WriterProperties {
    WriterProperties::builder()
        .set_compression(Compression::ZSTD(ZstdLevel::default()))
        .build()
}

pub(super) fn write_parquet_atomic(
    path: &Path,
    table: usize,
    rows: &[V],
    overwrite: bool,
) -> Result<()> {
    if path.exists() && !overwrite {
        return Err(format!("refusing to overwrite {}", path.display()).into());
    }
    let parent = path.parent().ok_or("missing parquet parent")?;
    fs::create_dir_all(parent)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("filename")?;
    let tmp = parent.join(format!(".{name}.tmp"));
    if tmp.exists() {
        fs::remove_file(&tmp)?;
    }
    let batch = batch(table, rows)?;
    let file = fs::File::create(&tmp)?;
    let mut writer = ArrowWriter::try_new(file, batch.schema(), Some(properties()))?;
    writer.write(&batch)?;
    writer.close()?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn stale_table_files(dir: &Path, table: &str) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    if !dir.exists() {
        return Ok(out);
    }
    let part = format!("{table}_part_");
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name == format!("{table}.parquet") || name.starts_with(&part) {
            out.push(entry.path());
        }
    }
    out.sort();
    Ok(out)
}

pub(super) fn table_files(dir: &Path, table: &str) -> Result<Vec<PathBuf>> {
    let part = format!("{table}_part_");
    let exact = format!("{table}.parquet");
    let mut out = Vec::new();
    if !dir.exists() {
        return Ok(out);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name == exact || (name.starts_with(&part) && name.ends_with(".parquet")) {
            out.push(entry.path());
        }
    }
    out.sort();
    Ok(out)
}

pub(super) fn write_table_dir(dir: &Path, table: usize, rows: &[V], overwrite: bool) -> Result<()> {
    let name = TABLES[table].0;
    fs::create_dir_all(dir)?;
    let existing = stale_table_files(dir, name)?;
    if !existing.is_empty() && !overwrite {
        return Err(format!("refusing to overwrite {} in {}", name, dir.display()).into());
    }
    if overwrite {
        for path in existing {
            fs::remove_file(path)?;
        }
    }
    if rows.len() <= CHUNK_ROWS {
        write_parquet_atomic(&dir.join(format!("{name}.parquet")), table, rows, overwrite)?;
    } else {
        for (part, chunk) in rows.chunks(CHUNK_ROWS).enumerate() {
            let filename = format!("{name}_part_{part:04}.parquet");
            write_parquet_atomic(&dir.join(filename), table, chunk, overwrite)?;
        }
    }
    Ok(())
}

pub(super) struct Staging {
    root: PathBuf,
    staging: TempDir,
    overwrite: bool,
    match_parts: BTreeSet<(String, i64)>,
    round_parts: BTreeSet<(String, i64, i32)>,
    outcome_parts: BTreeSet<(String, i64, i32, String)>,
    writers: BTreeMap<PathBuf, BufWriter<fs::File>>,
}

impl Staging {
    pub(super) fn new(root: &Path, overwrite: bool) -> Result<Self> {
        fs::create_dir_all(root)?;
        let staging = tempfile::Builder::new()
            .prefix(".tmf-staging-")
            .tempdir_in(root)?;
        Ok(Self {
            root: root.to_path_buf(),
            staging,
            overwrite,
            match_parts: BTreeSet::new(),
            round_parts: BTreeSet::new(),
            outcome_parts: BTreeSet::new(),
            writers: BTreeMap::new(),
        })
    }

    fn partition(&mut self, table: usize, row: &V) -> Result<PathBuf> {
        let name = TABLES[table].0;
        let source = row["source"].as_str().ok_or("missing source")?;
        let build = row["game_build"].as_i64().ok_or("missing game_build")?;
        let path = if MATCH_TABLES.contains(&table) {
            self.match_parts.insert((source.to_owned(), build));
            PathBuf::from(format!(
                "source={source}/build={build}/matches/{name}.jsonl"
            ))
        } else if OUTCOME_TABLES.contains(&table) {
            let round = row["round"].as_i64().ok_or("missing round")?;
            let round = i32::try_from(round)?;
            let evaluator = row["evaluator"].as_str().ok_or("missing evaluator")?;
            self.round_parts.insert((source.to_owned(), build, round));
            self.outcome_parts
                .insert((source.to_owned(), build, round, evaluator.to_owned()));
            PathBuf::from(format!(
                "source={source}/build={build}/round={round:02}/outcomes/evaluator={evaluator}/{name}.jsonl"
            ))
        } else {
            let round = row["round"].as_i64().ok_or("missing round")?;
            let round = i32::try_from(round)?;
            self.round_parts.insert((source.to_owned(), build, round));
            PathBuf::from(format!(
                "source={source}/build={build}/round={round:02}/{name}.jsonl"
            ))
        };
        Ok(path)
    }

    pub(super) fn add(&mut self, tables: &Tables) -> Result<()> {
        for (index, rows) in tables.iter().enumerate() {
            for row in rows {
                let relative = self.partition(index, row)?;
                let path = self.staging.path().join(relative);
                if !self.writers.contains_key(&path) {
                    if let Some(parent) = path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let file = fs::File::create(&path)?;
                    self.writers.insert(path.clone(), BufWriter::new(file));
                }
                let writer = self
                    .writers
                    .get_mut(&path)
                    .ok_or("staging writer missing")?;
                serde_json::to_writer(&mut *writer, row)?;
                writer.write_all(b"\n")?;
            }
        }
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<()> {
        self.writers.clear();
        let staging_path = self.staging.path().to_path_buf();
        let root = self.root.clone();
        let overwrite = self.overwrite;
        let read_rows = |relative: &str| -> Result<Vec<V>> {
            let path = staging_path.join(relative);
            if !path.exists() {
                return Ok(Vec::new());
            }
            let reader = BufReader::new(fs::File::open(path)?);
            let mut rows = Vec::new();
            for line in reader.lines() {
                rows.push(serde_json::from_str(&line?)?);
            }
            Ok(rows)
        };
        for (source, build) in &self.match_parts {
            let dir = root.join(format!("source={source}/build={build}/matches"));
            for table in MATCH_TABLES {
                let name = TABLES[table].0;
                let rel = format!("source={source}/build={build}/matches/{name}.jsonl");
                let rows = read_rows(&rel)?;
                write_table_dir(&dir, table, &rows, overwrite)?;
            }
        }
        for (source, build, round) in &self.round_parts {
            let dir = root.join(format!("source={source}/build={build}/round={round:02}"));
            for table in ROUND_TABLES {
                let name = TABLES[table].0;
                let rel = format!("source={source}/build={build}/round={round:02}/{name}.jsonl");
                let rows = read_rows(&rel)?;
                write_table_dir(&dir, table, &rows, overwrite)?;
            }
        }
        for (source, build, round, evaluator) in &self.outcome_parts {
            let dir = root.join(format!(
                "source={source}/build={build}/round={round:02}/outcomes/evaluator={evaluator}"
            ));
            for table in OUTCOME_TABLES {
                let name = TABLES[table].0;
                let rel = format!(
                    "source={source}/build={build}/round={round:02}/outcomes/evaluator={evaluator}/{name}.jsonl"
                );
                let rows = read_rows(&rel)?;
                write_table_dir(&dir, table, &rows, overwrite)?;
            }
        }
        drop(self.staging);
        finalize(&root)
    }
}

fn meta_files(dir: &Path, table: &str) -> Result<Vec<PathBuf>> {
    table_files(dir, table)
}

struct SplitEntry {
    id: Vec<u8>,
    source: String,
    build: i32,
}

fn collect_matches(root: &Path) -> Result<Vec<SplitEntry>> {
    let mut entries = Vec::new();
    for source_entry in fs::read_dir(root)? {
        let source_entry = source_entry?;
        let source_name = source_entry.file_name().to_string_lossy().to_string();
        if !source_name.starts_with("source=") {
            continue;
        }
        if !source_entry.file_type()?.is_dir() {
            continue;
        }
        for build_entry in fs::read_dir(source_entry.path())? {
            let build_entry = build_entry?;
            let build_name = build_entry.file_name().to_string_lossy().to_string();
            if !build_name.starts_with("build=") {
                continue;
            }
            if !build_entry.file_type()?.is_dir() {
                continue;
            }
            let matches = build_entry.path().join("matches");
            for path in meta_files(&matches, "match_meta")? {
                let reader =
                    ParquetRecordBatchReaderBuilder::try_new(fs::File::open(path)?)?.build()?;
                for batch in reader {
                    let batch = batch?;
                    let ids = batch
                        .column_by_name("match_id")
                        .and_then(|c| c.as_any().downcast_ref::<FixedSizeBinaryArray>())
                        .ok_or("missing match_id")?;
                    let source_col = batch
                        .column_by_name("source")
                        .and_then(|c| c.as_any().downcast_ref::<StringArray>())
                        .ok_or("missing source")?;
                    let build_col = batch
                        .column_by_name("game_build")
                        .and_then(|c| c.as_any().downcast_ref::<Int32Array>())
                        .ok_or("missing game_build")?;
                    for i in 0..batch.num_rows() {
                        entries.push(SplitEntry {
                            id: ids.value(i).to_vec(),
                            source: source_col.value(i).to_owned(),
                            build: build_col.value(i),
                        });
                    }
                }
            }
        }
    }
    entries.sort_by(|a, b| {
        (a.source.as_str(), a.build, a.id.as_slice()).cmp(&(
            b.source.as_str(),
            b.build,
            b.id.as_slice(),
        ))
    });
    entries.dedup_by(|a, b| a.id == b.id && a.source == b.source && a.build == b.build);
    Ok(entries)
}

fn write_splits(root: &Path, entries: &mut [SplitEntry]) -> Result<BTreeMap<String, u64>> {
    let mut groups: BTreeMap<(String, i32), Vec<usize>> = BTreeMap::new();
    for (i, entry) in entries.iter().enumerate() {
        groups
            .entry((entry.source.clone(), entry.build))
            .or_default()
            .push(i);
    }
    let mut assigned: Vec<(String, i32)> = vec![(String::new(), 0); entries.len()];
    for ((_, _), mut indices) in groups {
        indices.sort_by_key(|&i| {
            (
                *blake3::hash(&entries[i].id).as_bytes(),
                entries[i].id.clone(),
            )
        });
        let n = indices.len();
        let mut val = (n as f64 * 0.075).round() as usize;
        let mut test = (n as f64 * 0.075).round() as usize;
        if val + test > n {
            val = 0;
            test = 0;
        }
        let train = n - val - test;
        for (position, &i) in indices.iter().enumerate() {
            let split = if position < train {
                "train"
            } else if position < train + val {
                "val"
            } else {
                "test"
            };
            assigned[i] = (split.to_owned(), i32::try_from(position % 5)?);
        }
    }
    let mut counts = BTreeMap::new();
    for (split, _) in &assigned {
        *counts.entry(split.clone()).or_insert(0) += 1;
    }
    let mut ids: Vec<Vec<u8>> = Vec::with_capacity(entries.len());
    let mut sources: Vec<String> = Vec::with_capacity(entries.len());
    let mut builds: Vec<i32> = Vec::with_capacity(entries.len());
    let mut splits: Vec<String> = Vec::with_capacity(entries.len());
    let mut folds: Vec<i32> = Vec::with_capacity(entries.len());
    for (entry, (split, fold)) in entries.iter().zip(assigned) {
        ids.push(entry.id.clone());
        sources.push(entry.source.clone());
        builds.push(entry.build);
        splits.push(split);
        folds.push(fold);
    }
    let schema = Arc::new(Schema::new(vec![
        Field::new("match_id", DataType::FixedSizeBinary(32), false),
        Field::new("source", DataType::Utf8, false),
        Field::new("game_build", DataType::Int32, false),
        Field::new("split", DataType::Utf8, false),
        Field::new("cv_fold", DataType::Int32, false),
    ]));
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(FixedSizeBinaryArray::try_from_sparse_iter_with_size(
                ids.into_iter().map(Some),
                32,
            )?),
            Arc::new(StringArray::from(sources)),
            Arc::new(Int32Array::from(builds)),
            Arc::new(StringArray::from(splits)),
            Arc::new(Int32Array::from(folds)),
        ],
    )?;
    let path = root.join("splits.parquet");
    let tmp = root.join(".splits.parquet.tmp");
    if tmp.exists() {
        fs::remove_file(&tmp)?;
    }
    let file = fs::File::create(&tmp)?;
    let mut writer = ArrowWriter::try_new(file, schema, Some(properties()))?;
    writer.write(&batch)?;
    writer.close()?;
    fs::rename(&tmp, &path)?;
    Ok(counts)
}

fn parquet_rows(path: &Path) -> Result<u64> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(path)?)?;
    Ok(builder.metadata().file_metadata().num_rows().try_into()?)
}

fn table_from_filename(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".parquet")?;
    if let Some(index) = stem.find("_part_") {
        Some(&stem[..index])
    } else {
        Some(stem)
    }
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            walk_files(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "parquet") {
            out.push(path);
        }
    }
    Ok(())
}

#[derive(Default, serde::Serialize)]
struct BuildCounts {
    matches: u64,
    tables: BTreeMap<String, u64>,
    evaluators: BTreeMap<String, BTreeMap<String, u64>>,
}

fn count_rows(root: &Path) -> Result<BTreeMap<String, BTreeMap<String, BuildCounts>>> {
    let mut counts: BTreeMap<String, BTreeMap<String, BuildCounts>> = BTreeMap::new();
    for source_entry in fs::read_dir(root)? {
        let source_entry = source_entry?;
        let source_name = source_entry.file_name().to_string_lossy().to_string();
        let Some(source) = source_name.strip_prefix("source=") else {
            continue;
        };
        if !source_entry.file_type()?.is_dir() {
            continue;
        }
        for build_entry in fs::read_dir(source_entry.path())? {
            let build_entry = build_entry?;
            let build_name = build_entry.file_name().to_string_lossy().to_string();
            let Some(build) = build_name.strip_prefix("build=") else {
                continue;
            };
            if !build_entry.file_type()?.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            walk_files(&build_entry.path(), &mut files)?;
            let entry = counts
                .entry(source.to_owned())
                .or_default()
                .entry(build.to_owned())
                .or_default();
            for path in files {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(table_from_filename)
                    .ok_or("invalid parquet name")?;
                let rows = parquet_rows(&path)?;
                *entry.tables.entry(name.to_owned()).or_default() += rows;
                if name == "match_meta" {
                    entry.matches += rows;
                }
                let mut evaluator = None;
                for component in path.components() {
                    if let Some(value) = component
                        .as_os_str()
                        .to_str()
                        .and_then(|s| s.strip_prefix("evaluator="))
                    {
                        evaluator = Some(value.to_owned());
                    }
                }
                if let Some(evaluator) = evaluator {
                    *entry
                        .evaluators
                        .entry(evaluator)
                        .or_default()
                        .entry(name.to_owned())
                        .or_default() += rows;
                }
            }
        }
    }
    Ok(counts)
}

pub(super) fn finalize(root: &Path) -> Result<()> {
    let mut entries = collect_matches(root)?;
    let split_counts = write_splits(root, &mut entries)?;
    let counts = count_rows(root)?;
    let schema: Vec<V> = TABLES
        .iter()
        .map(|(name, columns)| json!({"name": name, "columns": columns}))
        .collect();
    let manifest = json!({
        "format_version": FORMAT_VERSION,
        "schema_hash": schema_hash(),
        "catalog_hash": catalog_hash(),
        "tables": schema,
        "splits": split_counts,
        "counts": counts,
    });
    let data = serde_json::to_vec_pretty(&manifest)?;
    let path = root.join("manifest.json");
    let tmp = root.join(".manifest.json.tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&data)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    }
    fs::rename(&tmp, &path)?;
    Ok(())
}

pub(super) fn read_table_rows(dir: &Path, table: &str) -> Result<Vec<V>> {
    let files = table_files(dir, table)?;
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let mut rows = Vec::new();
    let index = table_index(table).ok_or("unknown table")?;
    for path in files {
        let reader = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(path)?)?.build()?;
        for batch in reader {
            rows.extend(super::rows_from_batch(index, &batch?)?);
        }
    }
    Ok(rows)
}
