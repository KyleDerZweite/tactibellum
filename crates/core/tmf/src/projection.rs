//! Opt-in upload projection: strips local payloads and identifiers from TMF rows.

use serde_json::{Value as V, json};

use crate::{error::Result, schema::Tables};

/// Table names that upload writers must omit entirely.
pub const UPLOAD_OMITTED_TABLES: [&str; 1] = ["raw_extensions"];

/// Only the projector can construct an archive input.
#[derive(Debug)]
pub struct UploadTables(pub(crate) Tables);

impl std::ops::Index<usize> for UploadTables {
    type Output = [V];
    fn index(&self, index: usize) -> &Self::Output {
        &self.0[index]
    }
}

impl UploadTables {
    pub fn iter(&self) -> std::slice::Iter<'_, Vec<V>> {
        self.0.iter()
    }
}

// Keep this independent of TABLES. Extending the archive schema grants no upload permission.
fn approved_column(table: &str, name: &str) -> bool {
    match table {
        "match_meta" => matches!(
            name,
            "source"
                | "game_build"
                | "match_seed"
                | "mode"
                | "total_rounds"
                | "winner"
                | "blue_mmr"
                | "red_mmr"
                | "blue_specialist_id"
                | "red_specialist_id"
        ),
        "raw_commands" => matches!(
            name,
            "round" | "seq_idx" | "side" | "cmd_type" | "source" | "game_build"
        ),
        "board_units" => matches!(
            name,
            "round"
                | "phase"
                | "squad_uid"
                | "side"
                | "unit_id"
                | "level"
                | "xp"
                | "x"
                | "y"
                | "orientation"
                | "rotated"
                | "position_known"
                | "tech_mask"
                | "item_ids"
                | "sell_supply"
                | "officer_id"
                | "special_flag_mask"
                | "eff_total_hp"
                | "eff_unit_hp"
                | "model_count"
                | "eff_dps"
                | "eff_splash_radius"
                | "eff_range"
                | "eff_speed"
                | "supply_value"
                | "footprint_w"
                | "footprint_h"
                | "is_air"
                | "can_hit_air"
                | "can_hit_ground"
                | "source"
                | "game_build"
        ),
        "round_outcomes" => matches!(
            name,
            "round"
                | "evaluator"
                | "winner"
                | "hp_delta"
                | "blue_remaining_value"
                | "red_remaining_value"
                | "towers_destroyed_mask"
                | "tick_count"
                | "source"
                | "game_build"
        ),
        "unit_outcomes" => matches!(
            name,
            "round"
                | "evaluator"
                | "squad_uid"
                | "survived"
                | "remaining_hp_ratio"
                | "damage_dealt"
                | "kills"
                | "source"
                | "game_build"
        ),
        "board_effects" => matches!(
            name,
            "round"
                | "phase"
                | "effect_uid"
                | "side"
                | "kind"
                | "effect_source"
                | "effect_id"
                | "x"
                | "y"
                | "radius"
                | "footprint_w"
                | "footprint_h"
                | "hp_or_energy"
                | "source"
                | "game_build"
        ),
        "board_context" => matches!(
            name,
            "round" | "phase" | "side" | "global_spells" | "source" | "game_build"
        ),
        "round_offers" => matches!(
            name,
            "round"
                | "side"
                | "offer_kind"
                | "slot_idx"
                | "offer_id"
                | "specialist_id"
                | "supply_cost"
                | "chosen"
                | "source"
                | "game_build"
        ),
        "round_states" => matches!(
            name,
            "round"
                | "perspective"
                | "phase"
                | "self_hp"
                | "enemy_hp"
                | "self_supply"
                | "enemy_supply_est"
                | "self_deployments_left"
                | "self_tower_levels"
                | "enemy_tower_levels"
                | "self_unlocked_units_mask"
                | "active_card_ids"
                | "tower_debuff_mask"
                | "inventory"
                | "source"
                | "game_build"
        ),
        "atomic_steps" => matches!(
            name,
            "round"
                | "side"
                | "step_idx"
                | "action_type"
                | "target_unit_or_tech_id"
                | "target_squad_uid"
                | "x"
                | "y"
                | "rotated"
                | "anchor_id"
                | "snap_distance_m"
                | "source"
                | "game_build"
        ),
        _ => false,
    }
}

// Never forward arbitrary strings or serialized XML/JSON, even inside known columns.
fn approved_text(key: &str, text: &str) -> bool {
    match key {
        "kind" => matches!(
            text,
            "construction" | "device" | "targeted_spell" | "standing_zone"
        ),
        "effect_source" => matches!(text, "mechcore" | "grbr"),
        "source" => text == "local",
        "mode" => matches!(text, "1v1" | "2v2" | "ffa" | "unknown"),
        "phase" => matches!(text, "pre_combat" | "pre_decision"),
        "evaluator" => text == "grbr_ground_truth",
        "offer_kind" => matches!(text, "starting_pack" | "unit_drop" | "reinforcement_card"),
        "action_type" => {
            serde_json::from_value::<tb_actions::atomic::AtomicKind>(json!(text)).is_ok()
        }
        "cmd_type" => matches!(
            text,
            "PAD_ActiveBlueprint"
                | "PAD_ActiveEnergyTowerSkill"
                | "PAD_BuyUnit"
                | "PAD_CancelReleaseCommanderSkill"
                | "PAD_ChooseAdvanceTeam"
                | "PAD_ChooseReinforceItem"
                | "PAD_FinishDeploy"
                | "PAD_MoveUnit"
                | "PAD_ReleaseCommanderSkill"
                | "PAD_ReleaseContraption"
                | "PAD_StrengthenTower"
                | "PAD_Undo"
                | "PAD_UnlockUnit"
                | "PAD_UpgradeTechnology"
                | "PAD_UpgradeUnit"
                | "PAD_UseEquipment"
        ),
        _ => false,
    }
}

/// Project typed gameplay columns. Rebuild metadata locally and omit all free-form payloads.
pub fn project_upload(tables: &Tables, dedupe_hash: [u8; 32]) -> Result<UploadTables> {
    let canonical = hex::encode(dedupe_hash);
    let mut out = Tables::default();
    for (index, (table, spec)) in crate::TABLES.iter().enumerate() {
        if UPLOAD_OMITTED_TABLES.contains(table) {
            continue;
        }
        for row in &tables[index] {
            let mut projected = json!({"match_id": canonical});
            for column in spec.split_whitespace() {
                let (name, kind) = column.split_once(':').ok_or("invalid column")?;
                if !approved_column(table, name) {
                    continue;
                }
                let value = &row[name];
                let approved = match kind {
                    "s" => value.as_str().is_some_and(|s| approved_text(name, s)),
                    "l" => value
                        .as_array()
                        .is_some_and(|items| items.iter().all(V::is_i64)),
                    "t" => value.is_boolean(),
                    "i" | "r" | "b" | "a" | "d" | "u" | "f" => value.is_number(),
                    _ => false,
                };
                if approved {
                    projected[name] = value.clone();
                }
            }
            if index == 0 {
                projected["parent_match_id"] = V::Null;
                projected["format_version"] = json!(crate::schema::FORMAT_VERSION);
                projected["schema_hash"] = json!(crate::schema_hash());
                projected["catalog_hash"] = json!(crate::catalog_hash());
            }
            out[index].push(projected);
        }
    }
    Ok(UploadTables(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pack::pack, schema::TABLES};

    #[test]
    fn upload_projection_removes_raw_extensions_names_and_local_ids() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("match.tmf");
        let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
        let tables = pack(bytes, &path, false)?;
        let original_id = tables[0][0]["match_id"]
            .as_str()
            .expect("match id")
            .to_owned();
        assert!(!tables[2].is_empty());

        let dedupe = [0x42; 32];
        let projected = project_upload(&tables, dedupe)?;
        assert!(projected[2].is_empty());
        let expected_id = hex::encode(dedupe);
        let mut serialized = String::new();
        for (index, rows) in projected.iter().enumerate() {
            assert!(
                TABLES[index].0 == "raw_extensions"
                    || rows.iter().all(|r| r["match_id"] == expected_id),
                "match id rewritten in {}",
                TABLES[index].0
            );
            for row in rows {
                assert_ne!(row["match_id"], original_id);
                serialized.push_str(&row.to_string());
            }
        }
        assert!(projected[0][0]["parent_match_id"].is_null());
        for forbidden in [
            original_id.as_str(),
            "Player A",
            "Player B",
            "900101",
            "grbr_original",
        ] {
            assert!(!serialized.contains(forbidden), "leaked {forbidden}");
        }
        Ok(())
    }

    #[test]
    fn upload_projection_scrubs_nested_identifier_fields() -> Result<()> {
        let mut tables = Tables::default();
        let payload =
            json!({"player_id": "281474976711613379", "player_name": "Kyle", "name": "crawler"});
        tables[10].push(json!({
            "match_id": "aa".repeat(32),
            "round": 1,
            "side": 0,
            "step_idx": 0,
            "action_type": "unlock_unit",
            "payload": payload.to_string(),
        }));
        let projected = project_upload(&tables, [1; 32])?;
        assert!(projected[10][0]["payload"].is_null());
        assert_eq!(projected[10][0]["action_type"], "unlock_unit");
        Ok(())
    }

    #[test]
    fn unknown_and_encoded_fields_never_reach_archive() -> Result<()> {
        let mut tables = Tables::default();
        let marker = "PRIVATE_CANARY_9876";
        tables[1].push(
            json!({"cmd_type":marker,"payload_json":hex::encode(marker),"future":marker,"round":1}),
        );
        tables[9]
            .push(json!({"self_state":marker,"visible_enemy_units":marker,"tech_loadout":marker}));
        let projected = project_upload(&tables, [3; 32])?;
        assert_eq!(
            projected[1][0],
            json!({"match_id":hex::encode([3;32]),"round":1})
        );
        let bytes = crate::encode_upload_archive(&projected)?;
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
        for (index, name) in [(1, "raw_commands"), (9, "round_states")] {
            let mut file = tempfile::tempfile()?;
            std::io::copy(&mut archive.by_name(&format!("{name}.parquet"))?, &mut file)?;
            let reader =
                parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder::try_new(file)?
                    .build()?;
            for batch in reader {
                let rows = crate::rows_from_batch(index, &batch?)?;
                let decoded = serde_json::to_string(&rows)?;
                assert!(!decoded.contains(marker));
                assert!(!decoded.contains(&hex::encode(marker)));
            }
        }
        assert!(projected[9][0]["self_state"].is_null());
        Ok(())
    }
}
