//! Shared Parquet encoding for the upload archive and offline tools.
use crate::{
    error::Result,
    schema::{FORMAT_VERSION, TABLES, Tables, batch},
};
use parquet::{
    arrow::ArrowWriter,
    basic::{Compression, ZstdLevel},
    file::properties::WriterProperties,
};
use serde_json::{Value as V, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
const CHUNK_ROWS: usize = 50_000;
pub(crate) fn annotate(tables: &mut Tables, source: &str, build: u64) {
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

pub(crate) fn properties() -> WriterProperties {
    WriterProperties::builder()
        .set_compression(Compression::ZSTD(ZstdLevel::default()))
        .build()
}

fn write_parquet_atomic(path: &Path, table: usize, rows: &[V], overwrite: bool) -> Result<()> {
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

pub(crate) fn write_table_dir(dir: &Path, table: usize, rows: &[V], overwrite: bool) -> Result<()> {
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
