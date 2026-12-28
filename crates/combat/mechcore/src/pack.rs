//! The bundled `qbisi/mechpacks` rule pack and the one engine built from it.
//!
//! The pinned engine reads `.mpack` archives from disk only, so this module assembles the
//! archive in memory the way the engine's own loader does. The compiled fingerprint must equal
//! the one published with the release. See `docs/internals/03_mechcore.md`.

use std::io::{Cursor, Read};
use std::sync::OnceLock;

use mechcore_document::pack::PACK_DATA_SHARDS;
use mechcore_engine::MechEngine;
use serde_json::{Map, Value};
use zip::ZipArchive;

const ARCHIVE: &[u8] = include_bytes!("../packs/mechabellum-2.2.0.0.2409.mpack");
/// Rule fingerprint (`blake3`) from the release notes of `mechabellum-v2.2.0.0.2409`.
const FINGERPRINT: &str = "dc8310e4c1bad7947a693c417c21c9a723382a4c2cb7e733074cf106f15f154d";

/// The process-wide engine. Panics if the bundled archive is not the published pack.
pub(crate) fn engine() -> &'static MechEngine {
    static ENGINE: OnceLock<MechEngine> = OnceLock::new();
    ENGINE.get_or_init(|| load(ARCHIVE).expect("the bundled rule pack is the published release"))
}

fn load(archive: &[u8]) -> Result<MechEngine, String> {
    let mut archive = ZipArchive::new(Cursor::new(archive)).map_err(|e| e.to_string())?;
    let manifest = text(&mut archive, "pack.json")?;
    let aliases = text(&mut archive, "compat/aliases.json")?;
    let mut catalog = Map::new();
    for shard in PACK_DATA_SHARDS {
        for (key, value) in object(&mut archive, &format!("data/{shard}"))? {
            if catalog.insert(key.clone(), value).is_some() {
                return Err(format!("{shard}: duplicate catalog key {key:?}"));
            }
        }
    }
    merge_retired(&mut catalog, object(&mut archive, "compat/retired.json")?)?;

    let catalog = Value::Object(catalog).to_string();
    let engine = MechEngine::from_pack_json(Some(&manifest), &catalog, Some(&aliases))
        .map_err(|error| error.reason().to_string())?;
    let fingerprint = engine.pack_info().fingerprint;
    if fingerprint != FINGERPRINT {
        return Err(format!("unexpected rule fingerprint {fingerprint}"));
    }
    Ok(engine)
}

fn text(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<String, String> {
    let mut text = String::new();
    archive
        .by_name(name)
        .map_err(|error| format!("{name}: {error}"))?
        .read_to_string(&mut text)
        .map_err(|error| format!("{name}: {error}"))?;
    Ok(text)
}

fn object(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Result<Map<String, Value>, String> {
    serde_json::from_str(&text(archive, name)?).map_err(|error| format!("{name}: {error}"))
}

/// Adds the cards that left the pool, marked as retired. Older replays still name them.
fn merge_retired(
    catalog: &mut Map<String, Value>,
    retired: Map<String, Value>,
) -> Result<(), String> {
    for (section, entries) in retired {
        match (catalog.get_mut(&section), entries) {
            (Some(Value::Array(active)), Value::Array(rows)) => {
                for mut row in rows {
                    if active.iter().any(|entry| entry["id"] == row["id"]) {
                        return Err(format!("retired {section} {} is active", row["id"]));
                    }
                    row["retired"] = true.into();
                    active.push(row);
                }
                active.sort_by_key(|row| row["id"].as_i64());
            }
            (Some(Value::Object(active)), Value::Object(entries)) => {
                for (name, mut entry) in entries {
                    entry["retired"] = true.into();
                    if active.insert(name.clone(), entry).is_some() {
                        return Err(format!("retired {section} {name:?} is active"));
                    }
                }
            }
            _ => return Err(format!("retired {section} matches no catalog section")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn bundled_archive_is_the_published_release() {
        let sums = include_str!("../packs/SHA256SUMS");
        let digest = hex::encode(Sha256::digest(ARCHIVE));
        assert_eq!(sums.split_whitespace().next(), Some(digest.as_str()));

        let info = engine().pack_info();
        assert_eq!(info.id, "mechabellum");
        assert_eq!(info.version, "2.2.0.0.2409");
        assert_eq!(info.fingerprint, FINGERPRINT);
    }

    #[test]
    fn damaged_archives_are_refused() {
        assert!(load(&ARCHIVE[..ARCHIVE.len() / 2]).is_err());
    }
}
