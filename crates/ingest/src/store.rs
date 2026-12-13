//! Unified local SQLite persistence (`~/.local/share/tactibellum/tactibellum.db`).
//!
//! Stores parsed replay snapshots (keyed by path + size + mtime) and persistent
//! key-value app state (live session, match ratings, hangar loadout, dashboard
//! KPIs, and locally fitted surrogate model weights).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use tb_domain::MatchSnapshot;

use crate::IngestError;
use crate::replays::load_replay;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS replays (
    path TEXT PRIMARY KEY,
    size_bytes INTEGER NOT NULL,
    modified_unix INTEGER,
    snapshot_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS kv_state (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
"#;

pub struct AppStore {
    conn: Connection,
}

impl fmt::Debug for AppStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppStore").finish_non_exhaustive()
    }
}

impl AppStore {
    /// Default Linux/XDG path: `$XDG_DATA_HOME/tactibellum/tactibellum.db`
    /// or `$HOME/.local/share/tactibellum/tactibellum.db`.
    pub fn default_path() -> Option<PathBuf> {
        let xdg = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        let root = xdg.or_else(|| {
            std::env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".local/share"))
        })?;
        Some(root.join("tactibellum/tactibellum.db"))
    }

    /// Open the SQLite database at `path`, creating parent directories and schema.
    /// Falls back to an in-memory database if `path` is `None` or cannot be opened.
    pub fn open(path: Option<PathBuf>) -> Self {
        let conn = path
            .and_then(|p| {
                if let Some(parent) = p.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                Connection::open(&p).ok()
            })
            .unwrap_or_else(|| {
                Connection::open_in_memory().expect("in-memory sqlite connection opens")
            });
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        let _ = conn.pragma_update(None, "synchronous", "NORMAL");
        let _ = conn.execute_batch(SCHEMA);
        Self { conn }
    }

    /// Read a JSON value from the persistent key-value store.
    pub fn get_kv(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value_json FROM kv_state WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Write a JSON value to the persistent key-value store.
    pub fn set_kv(&self, key: &str, value_json: &str) -> Result<(), String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        self.conn
            .execute(
                "INSERT INTO kv_state (key, value_json, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
                params![key, value_json, now],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Load a replay snapshot from SQLite cache if size & mtime match, otherwise
    /// parse from disk and upsert into SQLite.
    pub fn load_replay(&self, path: &Path) -> Result<MatchSnapshot, IngestError> {
        let meta = fs::metadata(path).map_err(|source| IngestError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let size_bytes = meta.len() as i64;
        let modified_unix = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);
        let key = path.to_string_lossy();

        if let Ok(Some((cached_size, cached_mtime, json))) = self
            .conn
            .query_row(
                "SELECT size_bytes, modified_unix, snapshot_json FROM replays WHERE path = ?1",
                params![key.as_ref()],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            && cached_size == size_bytes
            && cached_mtime == modified_unix
            && let Ok(snapshot) = serde_json::from_str::<MatchSnapshot>(&json)
        {
            return Ok(snapshot);
        }

        let snapshot = load_replay(path)?;
        if let Ok(json) = serde_json::to_string(&snapshot) {
            let _ = self.conn.execute(
                "INSERT INTO replays (path, size_bytes, modified_unix, snapshot_json)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(path) DO UPDATE SET
                   size_bytes = excluded.size_bytes,
                   modified_unix = excluded.modified_unix,
                   snapshot_json = excluded.snapshot_json",
                params![key.as_ref(), size_bytes, modified_unix, json],
            );
        }
        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kv_round_trips_and_persists_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("tactibellum.db");
        {
            let store = AppStore::open(Some(db.clone()));
            assert_eq!(store.get_kv("hangar_loadout"), None);
            store
                .set_kv("hangar_loadout", r#"{"11":["1211"]}"#)
                .unwrap();
            assert_eq!(
                store.get_kv("hangar_loadout").as_deref(),
                Some(r#"{"11":["1211"]}"#)
            );
        }
        let reopened = AppStore::open(Some(db));
        assert_eq!(
            reopened.get_kv("hangar_loadout").as_deref(),
            Some(r#"{"11":["1211"]}"#)
        );
    }
}
