//! Opt-in upload projection: strips local payloads and identifiers from TMF rows.

use serde_json::{Value as V, json};

use crate::{error::Result, schema::Tables};

/// Table names that upload writers must omit entirely.
pub const UPLOAD_OMITTED_TABLES: [&str; 1] = ["raw_extensions"];

const SENSITIVE_KEYS: [&str; 14] = [
    "player_id",
    "playerId",
    "player_name",
    "playerName",
    "battle_id",
    "battleId",
    "file_name",
    "fileName",
    "steam_id",
    "steamId",
    "user_id",
    "userId",
    "host_id",
    "hostId",
];

fn sensitive(key: &str) -> bool {
    SENSITIVE_KEYS.contains(&key)
}

fn scrub(value: &mut V) {
    match value {
        V::Object(map) => {
            map.retain(|key, _| !sensitive(key));
            for item in map.values_mut() {
                scrub(item);
            }
        }
        V::Array(items) => {
            for item in items {
                scrub(item);
            }
        }
        _ => {}
    }
}

fn scrub_json_text(value: &V) -> Result<Option<V>> {
    let Some(text) = value.as_str() else {
        return Ok(None);
    };
    let Ok(mut parsed) = serde_json::from_str::<V>(text) else {
        return Ok(None);
    };
    let before = parsed.clone();
    scrub(&mut parsed);
    if parsed == before {
        Ok(None)
    } else {
        Ok(Some(json!(serde_json::to_string(&parsed)?)))
    }
}

fn scrub_raw_command(value: &V) -> Result<Option<V>> {
    let Some(text) = value.as_str() else {
        return Ok(None);
    };
    let Ok(bytes) = hex::decode(text) else {
        return Ok(None);
    };
    let Ok(mut parsed) = serde_json::from_slice::<V>(&bytes) else {
        return Ok(None);
    };
    let before = parsed.clone();
    scrub(&mut parsed);
    if parsed == before {
        Ok(None)
    } else {
        Ok(Some(json!(hex::encode(serde_json::to_vec(&parsed)?))))
    }
}

fn scrub_row(row: &mut V) -> Result<()> {
    let Some(object) = row.as_object_mut() else {
        return Ok(());
    };
    for key in [
        "payload",
        "self_state",
        "visible_enemy_units",
        "tech_loadout",
    ] {
        if let Some(replacement) = object.get(key).map(scrub_json_text).transpose()?.flatten() {
            object.insert(key.to_owned(), replacement);
        }
    }
    if let Some(value) = object.get("payload_json")
        && let Some(replacement) = scrub_raw_command(value)?
    {
        object.insert("payload_json".to_owned(), replacement);
    }
    Ok(())
}

/// Build the upload-safe TMF tables for one match.
///
/// `raw_extensions` is always emptied, `match_id`/`parent_match_id` are replaced
/// by the supplied canonical dedupe hash, and nested JSON payloads lose known
/// player, battle, local-file and account identifiers. The original tables are
/// left untouched.
pub fn project_upload(tables: &Tables, dedupe_hash: [u8; 32]) -> Result<Tables> {
    let canonical = hex::encode(dedupe_hash);
    let mut out = tables.clone();
    out[2].clear();
    for (index, rows) in out.iter_mut().enumerate() {
        for row in rows {
            row["match_id"] = json!(canonical);
            if index == 0 {
                row["parent_match_id"] = V::Null;
            }
            scrub_row(row)?;
        }
    }
    Ok(out)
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
        let payload = projected[10][0]["payload"].as_str().expect("payload");
        assert!(!payload.contains("player_id"));
        assert!(!payload.contains("player_name"));
        assert!(!payload.contains("Kyle"));
        assert!(payload.contains("crawler"));
        Ok(())
    }
}
