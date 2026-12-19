//! TMF 0.4 table schema, Arrow row conversion and content hashes.

use arrow_array::{
    Array, ArrayRef, BinaryArray, BooleanArray, FixedSizeBinaryArray, Float32Array, Int8Array,
    Int16Array, Int32Array, ListArray, RecordBatch, StringArray, UInt8Array, UInt32Array,
    UInt64Array, builder,
};
use arrow_schema::{Field, Schema};
use serde_json::{Value as V, json};
use std::{path::Path, sync::Arc};
use tb_domain::PatchData;

use crate::error::Result;

pub(crate) const FORMAT_VERSION: &str = "0.4";

pub const TABLES: [(&str, &str); 11] = [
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

pub type Tables = [Vec<V>; 11];

pub(crate) fn batch(index: usize, rows: &[V]) -> Result<RecordBatch> {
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
                .ok_or("invalid boolean column")?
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

pub fn rows_from_batch(index: usize, batch: &RecordBatch) -> Result<Vec<V>> {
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

pub fn hash(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

pub fn schema_hash() -> String {
    hash(&serde_json::to_vec(&TABLES).expect("table schema serializes"))
}

pub fn catalog_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| {
        hash(&serde_json::to_vec(&PatchData::bundled()).expect("catalog serializes"))
    })
}

pub(crate) fn meta(id: &str, build: u64, source: &str) -> V {
    json!({
    "match_id":id,
    "game_build":build,
    "format_version":FORMAT_VERSION,
    "source":source,
    "schema_hash":schema_hash(),
    "catalog_hash":catalog_hash(),
    "winner":-1
    })
}

pub(crate) fn outcome(id: &str, round: u32, evaluator: &str, delta: i64) -> V {
    json!({"match_id":id,"round":round,"evaluator":evaluator,"hp_delta":delta,"winner":if delta>0{0}else if delta<0{1}else{-1}})
}

/// Write all tables into `dir` using the canonical per-table layout.
pub(crate) fn write_all(dir: &Path, tables: &Tables) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for (index, rows) in tables.iter().enumerate() {
        crate::corpus::write_table_dir(dir, index, rows, true)?;
    }
    Ok(())
}
