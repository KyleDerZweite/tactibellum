//! Private TMF archives and build-partitioned research datasets.
mod audit;
mod corpus;
mod decisions;
mod effects;
#[path = "../common/features.rs"]
mod features;
mod history;
mod inspect;
mod pilot;
mod relabel;
use arrow_array::{
    Array, ArrayRef, BinaryArray, BooleanArray, FixedSizeBinaryArray, Float32Array, Int8Array,
    Int16Array, Int32Array, ListArray, RecordBatch, RecordBatchReader, StringArray, UInt8Array,
    UInt32Array, UInt64Array, builder,
};
use arrow_schema::{Field, Schema};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use serde_json::{Value as V, json};
use std::{
    fs,
    io::{self, BufRead, Read, Write},
    path::Path,
    sync::Arc,
};
use tb_domain::PatchData;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub(crate) const TABLES: [(&str, &str); 11] = [
    (
        "match_meta",
        "parent_match_id:h variant_id:u source_build:s event:s format_version:s schema_hash:h source:s game_build:i catalog_hash:h match_seed:u mode:s total_rounds:r winner:b blue_mmr:i red_mmr:i blue_specialist_id:i red_specialist_id:i",
    ),
    (
        "raw_commands",
        "round:r seq_idx:i side:b timestamp_ms:i cmd_type:s payload_json:x source:s game_build:i",
    ),
    (
        "raw_extensions",
        "round:r key:s value:x source:s game_build:i",
    ),
    (
        "board_units",
        "round:r phase:s squad_uid:i side:b unit_id:i level:b xp:i x:f y:f orientation:b rotated:t position_known:t tech_mask:u item_ids:l sell_supply:i officer_id:i special_flag_mask:u eff_total_hp:f eff_unit_hp:f model_count:r eff_dps:f eff_splash_radius:f eff_range:f eff_speed:f supply_value:i footprint_w:f footprint_h:f is_air:t can_hit_air:t can_hit_ground:t source:s game_build:i",
    ),
    (
        "round_outcomes",
        "round:r evaluator:s winner:b hp_delta:i blue_remaining_value:i red_remaining_value:i towers_destroyed_mask:a tick_count:i mcfr_result_hash:h source:s game_build:i",
    ),
    (
        "unit_outcomes",
        "round:r evaluator:s squad_uid:i survived:t remaining_hp_ratio:f damage_dealt:f kills:r source:s game_build:i",
    ),
    (
        "board_effects",
        "round:r phase:s effect_uid:i side:b kind:s effect_source:s effect_id:i x:f y:f radius:f footprint_w:f footprint_h:f hp_or_energy:f payload:s source:s game_build:i",
    ),
    (
        "board_context",
        "round:r phase:s side:b tower_upgrades:s tower_actions:s global_spells:l source:s game_build:i",
    ),
    (
        "round_offers",
        "round:r side:b offer_kind:s slot_idx:b offer_id:i specialist_id:i supply_cost:i chosen:t source:s game_build:i",
    ),
    (
        "round_states",
        "round:r perspective:b phase:s self_hp:i enemy_hp:i self_supply:i enemy_supply_est:i self_deployments_left:b self_tower_levels:l enemy_tower_levels:l self_unlocked_units_mask:u active_card_ids:l tower_debuff_mask:d inventory:l tech_loadout:s self_state:s visible_enemy_units:s source:s game_build:i",
    ),
    (
        "atomic_steps",
        "round:r side:b step_idx:r action_type:s target_unit_or_tech_id:i target_squad_uid:i x:f y:f rotated:t anchor_id:i snap_distance_m:f payload:s source:s game_build:i",
    ),
];
type Tables = [Vec<V>; 11];
fn batch(index: usize, rows: &[V]) -> Result<RecordBatch> {
    let mut fields = Vec::new();
    let mut cols: Vec<ArrayRef> = Vec::new();
    for spec in std::iter::once("match_id:h").chain(TABLES[index].1.split_whitespace()) {
        let (name, kind) = spec
            .split_once(':')
            .expect("table column spec has a type suffix");
        let values = rows.iter().map(|r| &r[name]);
        macro_rules! ints {
            ($a:ty) => {
                Arc::new(<$a>::from(
                    values
                        .map(|v| v.as_i64().map(TryInto::try_into).transpose())
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                ))
            };
        }
        let col: ArrayRef = match kind {
            "l" => {
                let mut builder = builder::ListBuilder::new(builder::Int32Builder::new());
                for v in values {
                    if let Some(items) = v.as_array() {
                        for item in items {
                            builder.values().append_value(i32::try_from(
                                item.as_i64().ok_or("invalid list value")?,
                            )?);
                        }
                    }
                    builder.append(v.is_array());
                }
                Arc::new(builder.finish())
            }
            "d" => ints!(UInt32Array),
            "i" => ints!(Int32Array),
            "r" => ints!(Int16Array),
            "b" => ints!(Int8Array),
            "a" => ints!(UInt8Array),
            "u" => Arc::new(UInt64Array::from_iter(values.map(V::as_u64))),
            "f" => Arc::new(Float32Array::from_iter(
                values.map(|v| v.as_f64().map(|n| n as f32)),
            )),
            "s" => Arc::new(StringArray::from_iter(values.map(V::as_str))),
            "t" => Arc::new(BooleanArray::from_iter(values.map(V::as_bool))),
            "h" | "x" => {
                let data = values
                    .map(|v| v.as_str().map(hex::decode).transpose())
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                if kind == "h" {
                    Arc::new(FixedSizeBinaryArray::try_from_sparse_iter_with_size(
                        data.into_iter(),
                        32,
                    )?)
                } else {
                    Arc::new(BinaryArray::from_iter(data.iter().map(Option::as_deref)))
                }
            }
            _ => unreachable!(),
        };
        fields.push(Field::new(
            name,
            col.data_type().clone(),
            name != "match_id",
        ));
        cols.push(col);
    }
    Ok(RecordBatch::try_new(Arc::new(Schema::new(fields)), cols)?)
}
fn write(dir: &Path, tables: &Tables) -> Result<()> {
    fs::create_dir_all(dir)?;
    for (index, rows) in tables.iter().enumerate() {
        corpus::write_table_dir(dir, index, rows, true)?;
    }
    Ok(())
}

fn values_from_array(array: &ArrayRef, kind: &str, row: usize) -> Result<V> {
    if array.is_null(row) {
        return Ok(V::Null);
    }
    let value = match kind {
        "l" => {
            let list = array
                .as_any()
                .downcast_ref::<ListArray>()
                .ok_or("invalid list column")?;
            let items = list
                .value(row)
                .as_any()
                .downcast_ref::<Int32Array>()
                .ok_or("invalid list items")?
                .values()
                .to_vec();
            json!(items)
        }
        "d" => json!(
            array
                .as_any()
                .downcast_ref::<UInt32Array>()
                .ok_or("invalid uint32 column")?
                .value(row)
        ),
        "i" => json!(
            array
                .as_any()
                .downcast_ref::<Int32Array>()
                .ok_or("invalid int32 column")?
                .value(row)
        ),
        "r" => json!(
            array
                .as_any()
                .downcast_ref::<Int16Array>()
                .ok_or("invalid int16 column")?
                .value(row)
        ),
        "b" => json!(
            array
                .as_any()
                .downcast_ref::<Int8Array>()
                .ok_or("invalid int8 column")?
                .value(row)
        ),
        "a" => json!(
            array
                .as_any()
                .downcast_ref::<UInt8Array>()
                .ok_or("invalid uint8 column")?
                .value(row)
        ),
        "u" => json!(
            array
                .as_any()
                .downcast_ref::<UInt64Array>()
                .ok_or("invalid uint64 column")?
                .value(row)
        ),
        "f" => json!(
            array
                .as_any()
                .downcast_ref::<Float32Array>()
                .ok_or("invalid float column")?
                .value(row)
        ),
        "s" => json!(
            array
                .as_any()
                .downcast_ref::<StringArray>()
                .ok_or("invalid string column")?
                .value(row)
        ),
        "t" => json!(
            array
                .as_any()
                .downcast_ref::<BooleanArray>()
                .ok_or("invalid bool column")?
                .value(row)
        ),
        "h" => json!(hex::encode(
            array
                .as_any()
                .downcast_ref::<FixedSizeBinaryArray>()
                .ok_or("invalid hash column")?
                .value(row)
        )),
        "x" => json!(hex::encode(
            array
                .as_any()
                .downcast_ref::<BinaryArray>()
                .ok_or("invalid binary column")?
                .value(row)
        )),
        _ => return Err("unknown column kind".into()),
    };
    Ok(value)
}

pub(crate) fn rows_from_batch(index: usize, batch: &RecordBatch) -> Result<Vec<V>> {
    let specs: Vec<(&str, &str)> = std::iter::once(("match_id", "h"))
        .chain(
            TABLES[index]
                .1
                .split_whitespace()
                .map(|spec| spec.split_once(':').expect("column type suffix")),
        )
        .collect();
    let arrays: Vec<(&str, &str, &ArrayRef)> = specs
        .iter()
        .map(|(name, kind)| {
            batch
                .column_by_name(name)
                .map(|array| (*name, *kind, array))
                .ok_or("missing column in parquet batch")
        })
        .collect::<std::result::Result<_, _>>()?;
    let mut rows = Vec::with_capacity(batch.num_rows());
    for row in 0..batch.num_rows() {
        let mut object = serde_json::Map::new();
        for (name, kind, array) in &arrays {
            object.insert((*name).to_owned(), values_from_array(array, kind, row)?);
        }
        rows.push(V::Object(object));
    }
    Ok(rows)
}

fn hash(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}
pub(crate) fn schema_hash() -> String {
    hash(&serde_json::to_vec(&TABLES).expect("table schema serializes"))
}
pub(crate) fn catalog_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| {
        hash(&serde_json::to_vec(PatchData::bundled()).expect("catalog serializes"))
    })
}
fn meta(id: &str, build: u64, source: &str) -> V {
    json!({
    "match_id":id,
    "game_build":build,
    "format_version":"0.4",
    "source":source,
    "schema_hash":schema_hash(),
    "catalog_hash":catalog_hash(),
    "winner":-1
    })
}
fn replay(bytes: &[u8], tables: &mut Tables) -> Result<u64> {
    let raw = tb_grbr::parse_raw_replay(bytes, "private.grbr")?;
    let build = raw.build().ok_or("missing build")?;
    let snapshot = tb_grbr::reconstruct(&raw, Some(PatchData::bundled()));
    let id = hash(bytes);
    let mut m = meta(&id, build, "local");
    m["match_seed"] = json!(tb_combat::recorded_seed(bytes));
    m["mode"] = json!(snapshot.meta.mode);
    m["total_rounds"] = json!(snapshot.rounds.len());
    for (i, p) in snapshot.meta.players.iter().take(2).enumerate() {
        let side = ["blue", "red"][i];
        m[format!("{side}_mmr")] = json!(p.mmr);
        m[format!("{side}_specialist_id")] = json!(snapshot.rounds.iter().find_map(|r| {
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
            m["winner"] = json!(i);
        }
    }
    tables[0].push(m);
    tables[2].push(json!({"match_id":id,"key":"grbr_original","value":hex::encode(bytes)}));
    for p in raw.players {
        for r in p.rounds {
            for (seq, a) in r.actions.iter().enumerate() {
                tables[1].push(json!({
                "match_id":id,
                "round":r.round_number,
                "side":p.index,
                "seq_idx":seq,
                "cmd_type":a.source_type,
                "payload_json":hex::encode(serde_json::to_vec(a)?)
                }));
            }
        }
    }
    if matches!(build, 2379 | 2386) && snapshot.meta.mode == tb_domain::MatchMode::OneVsOne {
        let xml = tb_grbr::envelope::xml_text(bytes)?.replacen(
            "<Version>2379</Version>",
            "<Version>2386</Version>",
            1,
        );
        let game = tb_combat::planning::recorded(xml.as_bytes());
        if let Err(e) = &game {
            eprintln!("Unprojected decisions {e}");
        }
        if let Ok(game) = game {
            decisions::opening(tables, &id, &game);
            for turn in &game.turns {
                decisions::append(tables, &id, &game, turn, None)?;
            }
        }
        match history::project(bytes, build) {
            Ok(rounds) => {
                for (round, layout) in rounds {
                    let rows = layout
                        .map_err(Into::into)
                        .and_then(|l| pilot::recorded(&id, &l, tables));
                    match rows {
                        Ok(mut rows) => {
                            if let Some(r) =
                                snapshot.rounds.iter().find(|r| r.round_number == round)
                            {
                                for (side, player) in
                                    snapshot.meta.players.iter().take(2).enumerate()
                                {
                                    if let Some(state) = r.players.get(&player.id) {
                                        effects::supplement(tables, &id, round, side, state)?;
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
                                        row["sell_supply"] = json!(u.sell_supply);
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
    for r in snapshot.rounds {
        if let Some(o) = r.outcome
            && let [blue, red] = o.players.as_slice()
            && let (Some(b), Some(a)) = (blue.damage_dealt, red.damage_dealt)
        {
            tables[4].push(outcome(&id, r.round_number, "grbr_ground_truth", b - a));
        }
    }
    annotate_local(tables, build);
    Ok(build)
}
fn annotate_local(tables: &mut Tables, build: u64) {
    corpus::annotate(tables, "local", build);
}
fn outcome(id: &str, round: u32, evaluator: &str, delta: i64) -> V {
    json!({"match_id":id,"round":round,"evaluator":evaluator,"hp_delta":delta,"winner":if delta>0{0}else if delta<0{1}else{-1}})
}
fn pack(bytes: &[u8], path: &Path, overwrite: bool) -> Result<Tables> {
    if path.exists() && !overwrite {
        return Err(format!("refusing to overwrite {}", path.display()).into());
    }
    let mut tables = Tables::default();
    replay(bytes, &mut tables)?;
    let tmp = tempfile::tempdir_in(path.parent().unwrap_or(Path::new(".")))?;
    write(tmp.path(), &tables)?;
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
fn restore(path: &Path) -> Result<Vec<u8>> {
    let mut zip = ZipArchive::new(fs::File::open(path)?)?;
    let mut tmp = tempfile::tempfile_in(path.parent().unwrap_or(Path::new(".")))?;
    io::copy(
        &mut zip
            .by_name("raw_extensions.parquet")?
            .take(2 * tb_grbr::MAX_REPLAY_BYTES as u64),
        &mut tmp,
    )?;
    let mut reader = ParquetRecordBatchReaderBuilder::try_new(tmp)?.build()?;
    let schema = reader.schema().clone();
    let id_col = schema.index_of("match_id")?;
    let key_col = schema.index_of("key")?;
    let value_col = schema.index_of("value")?;
    for batch in &mut reader {
        let b = batch?;
        for i in 0..b.num_rows() {
            if b.column(key_col)
                .as_any()
                .downcast_ref::<StringArray>()
                .ok_or("invalid key")?
                .value(i)
                == "grbr_original"
            {
                let bytes = b
                    .column(value_col)
                    .as_any()
                    .downcast_ref::<BinaryArray>()
                    .ok_or("invalid payload")?
                    .value(i);
                if blake3::hash(bytes).as_bytes()
                    != b.column(id_col)
                        .as_any()
                        .downcast_ref::<FixedSizeBinaryArray>()
                        .ok_or("invalid id")?
                        .value(i)
                {
                    return Err("BLAKE3 mismatch".into());
                }
                return Ok(bytes.to_vec());
            }
        }
    }
    Err("missing original".into())
}
fn main() -> Result<()> {
    let raw_args = std::env::args().skip(1).collect::<Vec<_>>();
    let overwrite = raw_args.iter().any(|arg| arg == "--overwrite");
    let args: Vec<String> = raw_args
        .iter()
        .filter(|arg| arg.as_str() != "--overwrite")
        .cloned()
        .collect();
    match args.as_slice() {
        [op, out] if op == "tournaments" => {
            history::tournaments(Path::new(out), None, overwrite)
        }
        [op, out, archive] if op == "tournaments" => {
            history::tournaments(Path::new(out), Some(Path::new(archive)), overwrite)
        }
        [op] if op == "features" || op == "fidelity" => history::measure(op == "fidelity"),
        [op] if op == "audit" => audit::audit(),
        [op, labels, out] if op == "pilot" => {
            pilot::export(Path::new(labels), Path::new(out), overwrite)
        }
        [op, input, out] if op == "pack" => {
            pack(&fs::read(input)?, Path::new(out), overwrite).map(drop)
        }
        [op, input, out] if op == "restore" => {
            Ok(fs::File::create_new(out)?.write_all(&restore(Path::new(input))?)?)
        }
        [op, out] if op == "replays" => {
            let mut staging = corpus::Staging::new(Path::new(out), overwrite)?;
            let mut n = 0;
            for line in io::stdin().lock().lines() {
                let bytes = fs::read(line?)?;
                let mut tables = Tables::default();
                replay(&bytes, &mut tables)?;
                staging.add(&tables)?;
                n += 1;
            }
            staging.finish()?;
            println!("{n} replays");
            Ok(())
        }
        [op, rest @ ..] if op == "inspect" => inspect::run(rest),
        [op, rest @ ..] if op == "relabel" => relabel::run(rest),
        _ => Err("tmf pack INPUT ARCHIVE | restore ARCHIVE OUTPUT | replays DIR < paths | pilot LABELS DIR < boards | tournaments DIR [ARCHIVE] < rounds | inspect FLAGS | relabel FLAGS | features | fidelity | audit".into()),
    }
}

#[test]
fn original_envelope_survives_parquet_and_zip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.tmf");
    let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
    let tables = pack(bytes, &path, false)?;
    assert!(!tables[3].is_empty());
    assert!(tables[3].iter().all(|u| u["item_ids"].is_array()));
    assert!(
        tables[6]
            .iter()
            .any(|e| e["kind"] == "construction"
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
