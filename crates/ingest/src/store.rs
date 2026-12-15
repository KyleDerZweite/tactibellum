//! Unified local SQLite persistence (`~/.local/share/tactibellum/tactibellum.db`).
//!
//! Stores parsed replay snapshots (keyed by path + size + mtime) and persistent
//! key-value app state (live session, match ratings, hangar loadout, dashboard
//! KPIs, and locally fitted surrogate model weights).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use tb_domain::MatchSnapshot;

use crate::IngestError;
use crate::replays::load_replay;

/// Explicit SQLite busy timeout applied before WAL and schema initialization.
pub const BUSY_TIMEOUT_MS: u64 = 5_000;

/// SQLite `user_version` tracking the parsed replay cache format.
///
/// Bump this whenever replay parsing changes in a way that would make
/// previously cached `replays` rows stale. Opening a database with an older
/// `user_version` clears cached `replays` rows once while leaving `kv_state`
/// and on-disk replay files intact.
pub const REPLAY_CACHE_VERSION: i32 = 1;

/// Failures while opening, configuring, or querying the local SQLite store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("local database path could not be determined")]
    MissingPath,
    #[error("failed to create local database directory {path}: {source}")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to open local database {path}: {source}")]
    Open {
        path: PathBuf,
        #[source]
        source: rusqlite::Error,
    },
    #[error("failed to configure local database ({step}): {source}")]
    Configure {
        step: &'static str,
        #[source]
        source: rusqlite::Error,
    },
    #[error("failed to initialize local database schema: {source}")]
    Schema {
        #[source]
        source: rusqlite::Error,
    },
    #[error("local database query failed ({operation}): {source}")]
    Query {
        operation: &'static str,
        #[source]
        source: rusqlite::Error,
    },
}

impl StoreError {
    /// Actionable, sanitized error message safe to send over IPC without
    /// exposing local filesystem paths or internal SQLite details.
    pub fn sanitized_message(&self) -> String {
        match self {
            Self::MissingPath => {
                "Local database location is unavailable. Set HOME or XDG_DATA_HOME and retry."
                    .to_owned()
            }
            Self::CreateDir { source, .. } => match source.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    "Permission denied creating the local database directory. Check folder permissions and retry."
                        .to_owned()
                }
                _ => {
                    "Could not create the local database directory. Check disk space and permissions, then retry."
                        .to_owned()
                }
            },
            Self::Open { source, .. }
            | Self::Configure { source, .. }
            | Self::Schema { source }
            | Self::Query { source, .. } => sanitized_sqlite_message(source).to_owned(),
        }
    }
}

fn sanitized_sqlite_message(error: &rusqlite::Error) -> &'static str {
    if let rusqlite::Error::SqliteFailure(ffi_err, _) = error {
        return match ffi_err.code {
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => {
                "Local database is temporarily locked by another process. Wait a moment and retry."
            }
            ErrorCode::ReadOnly => "Local database is read-only. Check file permissions and retry.",
            ErrorCode::DiskFull => {
                "Disk is full while accessing the local database. Free up space and retry."
            }
            ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase => {
                "Local database file appears corrupted. Back up or remove the database file and retry."
            }
            ErrorCode::CannotOpen | ErrorCode::PermissionDenied => {
                "Could not open the local database. Check folder and file permissions, then retry."
            }
            _ => "Local database operation failed. Check disk permissions and retry.",
        };
    }
    "Local database operation failed. Check disk permissions and retry."
}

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

    /// Open the SQLite database at `path`, creating parent directories, setting
    /// `busy_timeout`, enabling WAL mode, and initializing the schema.
    ///
    /// Returns an error rather than silently falling back to an in-memory database.
    pub fn open(path: Option<PathBuf>) -> Result<Self, StoreError> {
        let path = path.ok_or(StoreError::MissingPath)?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|source| StoreError::CreateDir {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let conn = Connection::open(&path).map_err(|source| StoreError::Open { path, source })?;
        Self::configure(conn, true)
    }

    /// Open an explicit in-memory SQLite store (for tests).
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory().map_err(|source| StoreError::Open {
            path: PathBuf::from(":memory:"),
            source,
        })?;
        Self::configure(conn, false)
    }

    fn configure(mut conn: Connection, enable_wal: bool) -> Result<Self, StoreError> {
        // Set busy_timeout first so subsequent WAL pragma and schema DDL wait
        // for transient locks instead of failing immediately.
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
            .map_err(|source| StoreError::Configure {
                step: "busy_timeout",
                source,
            })?;
        if enable_wal {
            conn.pragma_update(None, "journal_mode", "WAL")
                .map_err(|source| StoreError::Configure {
                    step: "journal_mode",
                    source,
                })?;
            conn.pragma_update(None, "synchronous", "NORMAL")
                .map_err(|source| StoreError::Configure {
                    step: "synchronous",
                    source,
                })?;
        }
        conn.execute_batch(SCHEMA)
            .map_err(|source| StoreError::Schema { source })?;
        let current_version: i32 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(|source| StoreError::Schema { source })?;
        if current_version < REPLAY_CACHE_VERSION {
            let tx = conn
                .transaction()
                .map_err(|source| StoreError::Schema { source })?;
            tx.execute("DELETE FROM replays", [])
                .map_err(|source| StoreError::Schema { source })?;
            tx.pragma_update(None, "user_version", REPLAY_CACHE_VERSION)
                .map_err(|source| StoreError::Schema { source })?;
            tx.commit()
                .map_err(|source| StoreError::Schema { source })?;
        }
        Ok(Self { conn })
    }

    /// Read a JSON value from the persistent key-value store.
    pub fn get_kv(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.conn
            .query_row(
                "SELECT value_json FROM kv_state WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|source| StoreError::Query {
                operation: "get_kv",
                source,
            })
    }

    /// Write a JSON value to the persistent key-value store.
    pub fn set_kv(&self, key: &str, value_json: &str) -> Result<(), StoreError> {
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
            .map_err(|source| StoreError::Query {
                operation: "set_kv",
                source,
            })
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
            let store = AppStore::open(Some(db.clone())).unwrap();
            assert_eq!(store.get_kv("hangar_loadout").unwrap(), None);
            store
                .set_kv("hangar_loadout", r#"{"11":["1211"]}"#)
                .unwrap();
            assert_eq!(
                store.get_kv("hangar_loadout").unwrap().as_deref(),
                Some(r#"{"11":["1211"]}"#)
            );
        }
        let reopened = AppStore::open(Some(db)).unwrap();
        assert_eq!(
            reopened.get_kv("hangar_loadout").unwrap().as_deref(),
            Some(r#"{"11":["1211"]}"#)
        );
    }

    #[test]
    fn open_sets_busy_timeout_and_wal_mode() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("tactibellum.db");
        let store = AppStore::open(Some(db)).unwrap();

        let timeout: i64 = store
            .conn
            .pragma_query_value(None, "busy_timeout", |row| row.get(0))
            .unwrap();
        assert_eq!(timeout, BUSY_TIMEOUT_MS as i64);

        let journal_mode: String = store
            .conn
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
    }

    #[test]
    fn open_in_memory_supports_explicit_memory_tests() {
        let store = AppStore::open_in_memory().unwrap();
        let timeout: i64 = store
            .conn
            .pragma_query_value(None, "busy_timeout", |row| row.get(0))
            .unwrap();
        assert_eq!(timeout, BUSY_TIMEOUT_MS as i64);

        store.set_kv("test_key", r#"{"ok":true}"#).unwrap();
        assert_eq!(
            store.get_kv("test_key").unwrap().as_deref(),
            Some(r#"{"ok":true}"#)
        );
    }

    #[test]
    fn open_none_returns_error_without_silent_memory_fallback() {
        let err = AppStore::open(None).unwrap_err();
        assert!(matches!(err, StoreError::MissingPath));
        assert!(err.sanitized_message().contains("retry"));
    }

    #[test]
    fn open_invalid_path_returns_sanitized_error_without_leaking_path() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("not_a_dir");
        fs::write(&blocker, b"file").unwrap();
        let impossible_db = blocker.join("nested/tactibellum.db");

        let err = AppStore::open(Some(impossible_db)).unwrap_err();
        let sanitized = err.sanitized_message();
        assert!(!sanitized.contains(&dir.path().display().to_string()));
        assert!(!sanitized.contains("not_a_dir"));
        assert!(sanitized.contains("retry"));
    }

    #[test]
    fn upgrade_invalidates_stale_replay_cache_preserves_kv_and_reopens_without_eviction() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("tactibellum.db");

        // Simulate a pre-upgrade database (user_version = 0) with stale replay
        // snapshots and existing kv_state.
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(SCHEMA).unwrap();
            let version: i32 = conn
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap();
            assert_eq!(version, 0);
            conn.execute(
                "INSERT INTO replays (path, size_bytes, modified_unix, snapshot_json)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    "/tmp/stale.grbr",
                    123_i64,
                    1_700_000_000_i64,
                    r#"{"stale":true}"#
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO kv_state (key, value_json, updated_at)
                 VALUES (?1, ?2, ?3)",
                params!["hangar_loadout", r#"{"11":["1211"]}"#, 1_700_000_000_i64],
            )
            .unwrap();
        }

        // First open after upgrade clears cached replays, bumps user_version,
        // and preserves kv_state.
        {
            let store = AppStore::open(Some(db.clone())).unwrap();
            let version: i32 = store
                .conn
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap();
            assert_eq!(version, REPLAY_CACHE_VERSION);

            let replay_count: i64 = store
                .conn
                .query_row("SELECT COUNT(*) FROM replays", [], |row| row.get(0))
                .unwrap();
            assert_eq!(replay_count, 0);

            assert_eq!(
                store.get_kv("hangar_loadout").unwrap().as_deref(),
                Some(r#"{"11":["1211"]}"#)
            );

            // Cache a fresh replay snapshot under the upgraded version.
            store
                .conn
                .execute(
                    "INSERT INTO replays (path, size_bytes, modified_unix, snapshot_json)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        "/tmp/fresh.grbr",
                        456_i64,
                        1_700_000_100_i64,
                        r#"{"fresh":true}"#
                    ],
                )
                .unwrap();
        }

        // Subsequent opens at the current version must not evict cached replays.
        {
            let reopened = AppStore::open(Some(db)).unwrap();
            let version: i32 = reopened
                .conn
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap();
            assert_eq!(version, REPLAY_CACHE_VERSION);

            let replay_count: i64 = reopened
                .conn
                .query_row("SELECT COUNT(*) FROM replays", [], |row| row.get(0))
                .unwrap();
            assert_eq!(replay_count, 1);

            assert_eq!(
                reopened.get_kv("hangar_loadout").unwrap().as_deref(),
                Some(r#"{"11":["1211"]}"#)
            );
        }
    }
}
