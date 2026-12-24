//! Convert `.grbr` replays into TMF tables and pack/restore single-match archives.

use arrow_array::RecordBatchReader;
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};
use tb_domain::PatchData;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{
    error::{Error, Result},
    projection::UPLOAD_OMITTED_TABLES,
    schema::{TABLES, Tables, hash, meta, outcome},
    writer,
};

/// Key of the simulated layout that belongs to a round of an older local replay.
pub(crate) const PROJECTED_ROUND: &str = "projected_round";

/// Convert one replay into a complete set of TMF tables.
pub fn replay(bytes: &[u8], tables: &mut Tables) -> Result<u64> {
    convert(bytes, tables, true)
}

/// Build an upload without materializing the original file or command bodies in TMF.
pub fn upload_replay(bytes: &[u8], dedupe_hash: [u8; 32]) -> Result<(u64, crate::UploadTables)> {
    let mut tables = Tables::default();
    let build = convert(bytes, &mut tables, false)?;
    Ok((build, crate::project_upload(&tables, dedupe_hash)?))
}

fn convert(bytes: &[u8], tables: &mut Tables, private: bool) -> Result<u64> {
    let raw = tb_grbr::parse_raw_replay(bytes, "private.grbr")?;
    let build = raw.build().ok_or("missing build")?;
    let snapshot = tb_grbr::reconstruct(&raw, Some(PatchData::bundled()));
    let id = hash(bytes);
    let mut m = meta(&id, build, "local");
    m["match_seed"] = serde_json::json!(tb_combat::recorded_seed(bytes));
    m["mode"] = serde_json::json!(snapshot.meta.mode);
    m["total_rounds"] = serde_json::json!(snapshot.rounds.len());
    for (i, p) in snapshot.meta.players.iter().take(2).enumerate() {
        let side = ["blue", "red"][i];
        m[format!("{side}_mmr")] = serde_json::json!(p.mmr);
        m[format!("{side}_specialist_id")] =
            serde_json::json!(snapshot.rounds.iter().find_map(|r| {
                r.players
                    .get(&p.id)?
                    .specialist_id
                    .as_ref()?
                    .parse::<i32>()
                    .ok()
            }));
        if snapshot.meta.players.len() == 2
            && snapshot.meta.result.winner_player_ids == [p.id.clone()]
        {
            m["winner"] = serde_json::json!(i);
        }
    }
    tables[0].push(m);
    if private {
        tables[2].push(
            serde_json::json!({"match_id":id,"key":"grbr_original","value":hex::encode(bytes)}),
        );
    }
    for p in raw.players {
        for r in p.rounds {
            for (seq, a) in r.actions.iter().enumerate() {
                tables[1].push(serde_json::json!({
                "match_id":id,
                "round":r.round_number,
                "side":p.index,
                "seq_idx":seq,
                "cmd_type":a.source_type,
                "payload_json":if private {Some(hex::encode(serde_json::to_vec(a)?))} else {None}
                }));
            }
        }
    }
    let native = build == tb_combat::simulator_build();
    if native && snapshot.meta.mode == tb_domain::MatchMode::OneVsOne {
        let game = tb_combat::planning::recorded(bytes);
        if let Err(e) = &game {
            eprintln!("Unprojected decisions {e}");
        }
        if let Ok(game) = game {
            crate::decisions::opening(tables, &id, &game);
            for turn in &game.turns {
                crate::decisions::append(tables, &id, &game, turn, None)?;
            }
        }
        match tb_combat::replay(bytes) {
            Ok(rounds) => {
                for (round, layout) in rounds {
                    let rows = layout
                        .map_err(Into::into)
                        .and_then(|l| crate::pilot::recorded(&id, &l, tables));
                    match rows {
                        Ok(mut rows) => {
                            if let Some(r) =
                                snapshot.rounds.iter().find(|r| r.round_number == round)
                            {
                                for (side, player) in
                                    snapshot.meta.players.iter().take(2).enumerate()
                                {
                                    if let Some(state) = r.players.get(&player.id) {
                                        crate::effects::supplement(
                                            tables, &id, round, side, state,
                                        )?;
                                    }
                                }
                                for row in &mut rows {
                                    let uid = row["squad_uid"].as_u64().ok_or("squad uid")?;
                                    let player = &snapshot.meta.players[(uid % 2) as usize];
                                    if let Some(u) = r.players.get(&player.id).and_then(|s| {
                                        s.units.iter().find(|u| {
                                            u.instance_id == (uid / 2).to_string()
                                                && u.unit_id.parse::<i32>().ok()
                                                    == row["unit_id"].as_i64().map(|n| n as i32)
                                        })
                                    }) {
                                        row["sell_supply"] = serde_json::json!(u.sell_supply);
                                    }
                                }
                            }
                            tables[3].extend(rows)
                        }
                        Err(_) => eprintln!("No projected board for round {round}"),
                    }
                }
            }
            Err(_) => eprintln!("No projection for replay"),
        }
    }
    // Older builds have no engine of their own. The private corpus projects their boards under
    // the current rules, like tournament boards. Uploads keep only the recorded geometry.
    if !native && snapshot.meta.mode == tb_domain::MatchMode::OneVsOne {
        let seed = tb_combat::recorded_seed(bytes);
        for round in &snapshot.rounds {
            if private && project_round(tables, &id, &snapshot, round, seed)? {
                continue;
            }
            for (side, player) in snapshot.meta.players.iter().take(2).enumerate() {
                let Some(state) = round.players.get(&player.id) else {
                    continue;
                };
                for squad in &state.units {
                    let uid = squad
                        .instance_id
                        .parse::<i32>()?
                        .checked_mul(2)
                        .and_then(|n| n.checked_add(side as i32))
                        .ok_or("squad id overflow")?;
                    tables[3].push(serde_json::json!({
                        "match_id":id, "round":round.round_number, "phase":"pre_combat",
                        "side":side,"squad_uid":uid,"unit_id":squad.unit_id.parse::<i32>()?,
                        "level":squad.level,"position_known":squad.position_known,
                        "x":squad.position_known.then_some(squad.x),"y":squad.position_known.then_some(squad.y),
                        "orientation":squad.orientation.map(|angle|angle as i32),
                        "rotated":squad.orientation.map(|angle|angle==90.0),
                        "item_ids":squad.item_ids,"sell_supply":squad.sell_supply,
                        "officer_id":state.specialist_id.as_deref().and_then(|id| id.parse::<i32>().ok()),
                    }));
                }
            }
        }
    }
    for r in snapshot.rounds {
        if let Some(o) = r.outcome
            && let [blue, red] = o.players.as_slice()
            && let (Some(b), Some(a)) = (blue.damage_dealt, red.damage_dealt)
        {
            tables[4].push(outcome(&id, r.round_number, "grbr_ground_truth", b - a));
        }
    }
    writer::annotate(tables, "local", build);
    Ok(build)
}

/// Adds the board of an older round under the simulator's rules and the layout that
/// `relabel` fights. Returns false if the round cannot be projected.
fn project_round(
    tables: &mut Tables,
    id: &str,
    snapshot: &tb_domain::MatchSnapshot,
    round: &tb_domain::RoundSnapshot,
    seed: Option<i32>,
) -> Result<bool> {
    let [blue, red] = snapshot.meta.players.as_slice() else {
        return Ok(false);
    };
    let map = snapshot
        .meta
        .map_id
        .as_deref()
        .and_then(|id| id.parse().ok());
    let Ok(layout) = tb_combat::recorded_round(round, &blue.id, &red.id, map, seed) else {
        return Ok(false);
    };
    // A layout the engine refuses must not leave partial rows behind.
    let mut projected = Tables::default();
    let Ok(rows) = crate::pilot::recorded(id, &layout, &mut projected) else {
        return Ok(false);
    };
    projected[3].extend(rows);
    projected[2].push(serde_json::json!({
        "match_id":id, "round":round.round_number, "key":PROJECTED_ROUND,
        "value":hex::encode(serde_json::to_vec(&serde_json::json!({"layout":layout}))?),
    }));
    for (table, rows) in tables.iter_mut().zip(projected.iter_mut()) {
        table.append(rows);
    }
    Ok(true)
}

pub fn pack(bytes: &[u8], path: &Path, overwrite: bool) -> Result<Tables> {
    if path.exists() && !overwrite {
        return Err(format!("refusing to overwrite {}", path.display()).into());
    }
    let mut tables = Tables::default();
    replay(bytes, &mut tables)?;
    let tmp = tempfile::tempdir_in(path.parent().unwrap_or(Path::new(".")))?;
    crate::schema::write_all(tmp.path(), &tables)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("archive filename")?;
    let tmp_path = path
        .parent()
        .unwrap_or(Path::new("."))
        .join(format!(".{name}.tmp"));
    if tmp_path.exists() {
        fs::remove_file(&tmp_path)?;
    }
    let mut zip = ZipWriter::new(fs::File::create(&tmp_path)?);
    for (name, _) in TABLES {
        let file = format!("{name}.parquet");
        zip.start_file(
            &file,
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .large_file(true),
        )?;
        zip.write_all(&fs::read(tmp.path().join(file))?)?;
    }
    zip.finish()?;
    fs::rename(&tmp_path, path)?;
    Ok(tables)
}

/// Encode upload-safe tables as an in-memory TMF archive.
///
/// Omitted tables (`raw_extensions`) are not written to the archive. The
/// caller still owns zstd compression.
pub fn encode_upload_archive(tables: &crate::UploadTables) -> Result<Vec<u8>> {
    let tmp = tempfile::tempdir()?;
    for (index, (name, _)) in TABLES.iter().enumerate() {
        if UPLOAD_OMITTED_TABLES.contains(name) {
            continue;
        }
        writer::write_table_dir(tmp.path(), index, &tables[index], true)?;
    }
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, _) in TABLES {
        if UPLOAD_OMITTED_TABLES.contains(&name) {
            continue;
        }
        let file = format!("{name}.parquet");
        zip.start_file(
            &file,
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .large_file(true),
        )?;
        zip.write_all(&fs::read(tmp.path().join(&file))?)?;
    }
    let cursor = zip.finish()?;
    Ok(cursor.into_inner())
}

pub fn restore(path: &Path) -> Result<Vec<u8>> {
    let mut zip = ZipArchive::new(fs::File::open(path)?)?;
    let mut tmp = tempfile::tempfile_in(path.parent().unwrap_or(Path::new(".")))?;
    io::copy(
        &mut zip
            .by_name("raw_extensions.parquet")?
            .take(2 * tb_grbr::MAX_REPLAY_BYTES as u64),
        &mut tmp,
    )?;
    let mut reader =
        parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder::try_new(tmp)?.build()?;
    let schema = reader.schema().clone();
    let id_col = schema.index_of("match_id")?;
    let key_col = schema.index_of("key")?;
    let value_col = schema.index_of("value")?;
    for batch in &mut reader {
        let b = batch?;
        for i in 0..b.num_rows() {
            if b.column(key_col)
                .as_any()
                .downcast_ref::<arrow_array::StringArray>()
                .ok_or("invalid key")?
                .value(i)
                == "grbr_original"
            {
                let bytes = b
                    .column(value_col)
                    .as_any()
                    .downcast_ref::<arrow_array::BinaryArray>()
                    .ok_or("invalid payload")?
                    .value(i);
                let id = b
                    .column(id_col)
                    .as_any()
                    .downcast_ref::<arrow_array::FixedSizeBinaryArray>()
                    .ok_or("invalid id")?
                    .value(i);
                if blake3::hash(bytes).as_bytes() != id {
                    return Err("BLAKE3 mismatch".into());
                }
                return Ok(bytes.to_vec());
            }
        }
    }
    Err(Error::Message("missing original".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{catalog_hash, schema_hash};

    #[test]
    fn original_envelope_survives_parquet_and_zip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.tmf");
        let bytes = include_bytes!("../../../../fixtures/replays/2409/match-clean-2409.grbr");
        let tables = pack(bytes, &path, false)?;
        assert!(!tables[3].is_empty());
        assert!(tables[3].iter().all(|u| u["item_ids"].is_array()));
        assert!(
            tables[6].iter().any(|e| e["kind"] == "construction"
                && e["hp_or_energy"].as_f64().is_some_and(|v| v > 0.))
        );
        assert!(
            tables[7]
                .iter()
                .all(|c| c["tower_actions"].is_string() && c["global_spells"].is_array())
        );
        assert_eq!(restore(&path)?, bytes);
        Ok(())
    }

    #[test]
    fn upload_keeps_recorded_geometry_without_inventing_engine_stats() -> Result<()> {
        for bytes in [
            include_bytes!("../../../../fixtures/replays/ranked-2340.grbr").as_slice(),
            include_bytes!("../../../../fixtures/replays/ranked-2367.grbr").as_slice(),
            include_bytes!("../../../../fixtures/replays/ranked-2379.grbr").as_slice(),
            include_bytes!("../../../../fixtures/replays/overconfidence-2386.grbr").as_slice(),
        ] {
            let (_, rows) = upload_replay(bytes, [7; 32])?;
            assert!(!rows[3].is_empty());
            assert!(rows[3].iter().all(|row| row["eff_dps"].is_null()));
            assert!(rows[1].iter().all(|row| row["payload_json"].is_null()));
            assert!(rows[2].is_empty());
            assert!(!encode_upload_archive(&rows)?.is_empty());
        }
        Ok(())
    }

    #[test]
    fn older_local_boards_carry_current_rules_and_a_layout() -> Result<()> {
        let bytes = include_bytes!("../../../../fixtures/replays/overconfidence-2386.grbr");
        let mut tables = Tables::default();
        assert_eq!(replay(bytes, &mut tables)?, 2386);
        let layouts: std::collections::BTreeSet<_> = tables[2]
            .iter()
            .filter(|row| row["key"] == PROJECTED_ROUND)
            .map(|row| row["round"].as_u64())
            .collect();
        assert!(!layouts.is_empty());
        for row in &tables[3] {
            let projected = layouts.contains(&row["round"].as_u64());
            assert_eq!(row["eff_total_hp"].is_number(), projected, "{row}");
        }
        Ok(())
    }

    #[test]
    fn upload_archive_omits_raw_extensions() -> Result<()> {
        let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
        let mut tables = Tables::default();
        replay(bytes, &mut tables)?;
        let projected = crate::project_upload(&tables, [0x42; 32])?;
        let archive = encode_upload_archive(&projected)?;
        let mut zip = ZipArchive::new(std::io::Cursor::new(archive))?;
        assert!(zip.by_name("raw_extensions.parquet").is_err());
        let names: Vec<String> = (0..zip.len())
            .map(|index| Ok(zip.by_index(index)?.name()?.into_owned()))
            .collect::<Result<_>>()?;
        assert_eq!(names.len(), TABLES.len() - UPLOAD_OMITTED_TABLES.len());
        assert!(names.iter().any(|name| name == "match_meta.parquet"));
        Ok(())
    }

    #[test]
    fn schema_hashes_are_deterministic() {
        assert_eq!(schema_hash(), schema_hash());
        assert_eq!(schema_hash().len(), 64);
        assert_eq!(catalog_hash().len(), 64);
    }
}
