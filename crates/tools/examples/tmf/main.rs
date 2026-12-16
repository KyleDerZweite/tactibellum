//! Private TMF archives and build-partitioned research datasets.
#[path = "../common/features.rs"]
mod features;
mod pilot;
use arrow_array::*;
use arrow_schema::{Field, Schema};
use parquet::{
    arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder},
    basic::{Compression, ZstdLevel},
    file::properties::WriterProperties,
};
use serde_json::{Value as V, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, Read, Write},
    path::Path,
    sync::Arc,
};
use tb_domain::PatchData;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const TABLES: [(&str, &str); 6] = [
    (
        "match_meta",
        "parent_match_id:h variant_id:u source_build:s event:s format_version:s schema_hash:h source:s game_build:i catalog_hash:h match_seed:u mode:s total_rounds:r winner:b blue_mmr:i red_mmr:i blue_specialist_id:i red_specialist_id:i",
    ),
    (
        "raw_commands",
        "round:r seq_idx:i side:b timestamp_ms:i cmd_type:s payload_json:x",
    ),
    ("raw_extensions", "round:r key:s value:x"),
    (
        "board_units",
        "round:r phase:s squad_uid:i side:b unit_id:i level:b xp:i x:f y:f orientation:b rotated:t position_known:t tech_mask:u item_id:i officer_id:i special_flag_mask:u eff_total_hp:f eff_unit_hp:f model_count:r eff_dps:f eff_splash_radius:f eff_range:f eff_speed:f supply_value:i footprint_w:f footprint_h:f is_air:t can_hit_air:t can_hit_ground:t",
    ),
    (
        "round_outcomes",
        "round:r evaluator:s winner:b hp_delta:i blue_remaining_value:i red_remaining_value:i towers_destroyed_mask:a tick_count:i mcfr_result_hash:h",
    ),
    (
        "unit_outcomes",
        "round:r evaluator:s squad_uid:i survived:t remaining_hp_ratio:f damage_dealt:f kills:r",
    ),
];
type Tables = [Vec<V>; 6];
fn batch(index: usize, rows: &[V]) -> Result<RecordBatch> {
    let mut fields = Vec::new();
    let mut cols: Vec<ArrayRef> = Vec::new();
    for spec in std::iter::once("match_id:h").chain(TABLES[index].1.split_whitespace()) {
        let (name, kind) = spec.split_once(':').unwrap();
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
    for (i, (name, _)) in TABLES.iter().enumerate() {
        let b = batch(i, &tables[i])?;
        let props = WriterProperties::builder()
            .set_compression(Compression::ZSTD(ZstdLevel::default()))
            .build();
        let mut w = ArrowWriter::try_new(
            fs::File::create_new(dir.join(format!("{name}.parquet")))?,
            b.schema(),
            Some(props),
        )?;
        w.write(&b)?;
        w.close()?;
    }
    Ok(())
}
fn hash(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}
fn catalog_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| hash(&serde_json::to_vec(PatchData::bundled()).unwrap()))
}
fn meta(id: &str, build: u64, source: &str) -> V {
    json!({
    "match_id":id,
    "game_build":build,
    "format_version":"0.1",
    "source":source,
    "schema_hash":hash(&serde_json::to_vec(&TABLES).unwrap()),
    "catalog_hash":catalog_hash(),
    "winner":-1
    })
}
fn replay(bytes: &[u8], tables: &mut Tables) -> Result<u64> {
    let raw = tb_grbr::parse_raw_replay(bytes, "private.grbr")?;
    let build = raw.build().ok_or("missing build")?;
    let snapshot = tb_grbr::reconstruct(&raw, Some(PatchData::bundled()));
    let id = hash(bytes);
    let mut m = meta(&id, build, "grbr_real");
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
    if build == 2386 && snapshot.meta.mode == tb_domain::MatchMode::OneVsOne {
        match tb_combat::replay(bytes) {
            Ok(rounds) => {
                for (round, layout) in rounds {
                    let rows = layout
                        .map_err(Into::into)
                        .and_then(|l| pilot::recorded(&id, &l));
                    match rows {
                        Ok(rows) => tables[3].extend(rows),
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
    Ok(build)
}
fn outcome(id: &str, round: u32, evaluator: &str, delta: i64) -> V {
    json!({"match_id":id,"round":round,"evaluator":evaluator,"hp_delta":delta,"winner":if delta>0{0}else if delta<0{1}else{-1}})
}
fn pack(bytes: &[u8], path: &Path) -> Result<Tables> {
    let mut tables = Tables::default();
    replay(bytes, &mut tables)?;
    let tmp = tempfile::tempdir_in(path.parent().unwrap_or(Path::new(".")))?;
    write(tmp.path(), &tables)?;
    let mut zip = ZipWriter::new(fs::File::create_new(path)?);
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
    for batch in &mut reader {
        let b = batch?;
        for i in 0..b.num_rows() {
            if b.column(2)
                .as_any()
                .downcast_ref::<StringArray>()
                .ok_or("invalid key")?
                .value(i)
                == "grbr_original"
            {
                let bytes = b
                    .column(3)
                    .as_any()
                    .downcast_ref::<BinaryArray>()
                    .ok_or("invalid payload")?
                    .value(i);
                if blake3::hash(bytes).as_bytes()
                    != b.column(0)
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
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [op] if op=="features"=>{
            for line in io::stdin().lock().lines(){
                let bytes=fs::read(line?)?;
                let raw=tb_grbr::parse_raw_replay(&bytes,"private.grbr")?;
                if raw.build()!=Some(2386)||raw.players.len()!=2 {continue}
                let id=hash(&bytes);
                for (round,layout) in tb_combat::replay(&bytes)?{
                    if let Ok(layout)=layout{
                        let features=features::extract_features(&layout.snapshot()?,PatchData::bundled())?;
                        println!("{}",json!({"id":id,"round":round,"features":features}));
                    }
                }
            }
            Ok(())
        },
        [op, labels, out] if op == "pilot" => pilot::export(Path::new(labels), Path::new(out)),
        [op, input, out] if op == "pack" => pack(&fs::read(input)?, Path::new(out)).map(drop),
        [op, input, out] if op == "restore" => {
            Ok(fs::File::create_new(out)?.write_all(&restore(Path::new(input))?)?)
        }
        [op, out] if op == "replays" => {
            let mut groups = BTreeMap::<u64, (usize,Tables)>::new();
            let mut n = 0;
            for line in io::stdin().lock().lines() {
                let bytes = fs::read(line?)?;
                let path = Path::new(out).join(format!("{}.tmf", hash(&bytes)));
                fs::create_dir_all(out)?;
                let tables = pack(&bytes, &path)?;
                if restore(&path)? != bytes {
                    return Err("round trip failed".into());
                }
                let build = tables[0][0]["game_build"].as_u64().ok_or("missing build")?;
                let (shard,group)=groups.entry(build).or_default();
                for (dest, rows) in group.iter_mut().zip(tables) {
                    dest.extend(rows);
                }
                if group[0].len()==1000{
                    write(&Path::new(out).join(format!("build={build}/shard_{shard:04}")),group)?;
                    *shard+=1;
                    *group=Tables::default();
                }
                n += 1;
            }
            for (build,(shard,tables)) in groups {
                if tables[0].is_empty(){continue;}
                write(
                    &Path::new(out).join(format!("build={build}/shard_{shard:04}")),
                    &tables,
                )?;
            }
            println!("{n} byte-exact round trips");
            Ok(())
        }
        _ => Err("tmf pack INPUT ARCHIVE | restore ARCHIVE OUTPUT | replays DIR < paths | pilot LABELS DIR < boards".into()),
    }
}

#[test]
fn original_envelope_survives_parquet_and_zip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.tmf");
    let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
    pack(bytes, &path)?;
    assert_eq!(restore(&path)?, bytes);
    Ok(())
}
