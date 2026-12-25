//! Unified local SQLite persistence (`~/.local/share/tactibellum/tactibellum.db`).
//!
//! Stores parsed replay snapshots (keyed by path + size + mtime) and persistent
//! key-value app state (live session, match ratings, hangar loadout, dashboard
//! KPIs and live prediction records).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use tb_domain::live::LivePredictionRecord;
use tb_domain::{MatchSnapshot, msg};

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
                msg!("Local database location is unavailable. Set HOME, XDG_DATA_HOME, or LOCALAPPDATA and retry.")
                    .to_owned()
            }
            Self::CreateDir { source, .. } => match source.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    msg!("Permission denied creating the local database directory. Check folder permissions and retry.")
                        .to_owned()
                }
                _ => {
                    msg!("Could not create the local database directory. Check disk space and permissions, then retry.")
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
                msg!(
                    "Local database is temporarily locked by another process. Wait a moment and retry."
                )
            }
            ErrorCode::ReadOnly => {
                msg!("Local database is read-only. Check file permissions and retry.")
            }
            ErrorCode::DiskFull => {
                msg!("Disk is full while accessing the local database. Free up space and retry.")
            }
            ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase => {
                msg!(
                    "Local database file appears corrupted. Back up or remove the database file and retry."
                )
            }
            ErrorCode::CannotOpen | ErrorCode::PermissionDenied => {
                msg!(
                    "Could not open the local database. Check folder and file permissions, then retry."
                )
            }
            _ => msg!("Local database operation failed. Check disk permissions and retry."),
        };
    }
    msg!("Local database operation failed. Check disk permissions and retry.")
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
CREATE TABLE IF NOT EXISTS live_predictions (
    battle_id TEXT NOT NULL,
    round INTEGER NOT NULL,
    is_spectating INTEGER NOT NULL DEFAULT 0,
    player0_id TEXT NOT NULL,
    player0_name TEXT NOT NULL,
    player1_id TEXT NOT NULL,
    player1_name TEXT NOT NULL,
    player0_win_prob REAL NOT NULL,
    predicted_winner_id TEXT NOT NULL,
    actual_winner_id TEXT,
    matched_replay_path TEXT,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (battle_id, round)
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
    /// Default data path: `$XDG_DATA_HOME/tactibellum/tactibellum.db`,
    /// `$HOME/.local/share/tactibellum/tactibellum.db`, or
    /// `%LOCALAPPDATA%\tactibellum\tactibellum.db` on Windows.
    pub fn default_path() -> Option<PathBuf> {
        crate::platform::data_root().map(|root| root.join("tactibellum.db"))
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
            let _ = self.match_predictions_with_replay(path, &snapshot);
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
        let _ = self.match_predictions_with_replay(path, &snapshot);
        Ok(snapshot)
    }

    /// Upsert a live/spectate win-probability prediction for `(battle_id, round)`.
    pub fn record_live_prediction(&self, record: &LivePredictionRecord) -> Result<(), StoreError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.conn.execute(
            "INSERT INTO live_predictions (
                battle_id, round, is_spectating,
                player0_id, player0_name, player1_id, player1_name,
                player0_win_prob, predicted_winner_id,
                actual_winner_id, matched_replay_path, updated_at
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(battle_id, round) DO UPDATE SET
                is_spectating = excluded.is_spectating,
                player0_id = excluded.player0_id,
                player0_name = excluded.player0_name,
                player1_id = excluded.player1_id,
                player1_name = excluded.player1_name,
                player0_win_prob = excluded.player0_win_prob,
                predicted_winner_id = excluded.predicted_winner_id,
                actual_winner_id = COALESCE(live_predictions.actual_winner_id, excluded.actual_winner_id),
                matched_replay_path = COALESCE(live_predictions.matched_replay_path, excluded.matched_replay_path),
                updated_at = excluded.updated_at",
            params![
                record.battle_id,
                record.round as i64,
                i64::from(record.is_spectating),
                record.player0_id,
                record.player0_name,
                record.player1_id,
                record.player1_name,
                record.player0_win_prob,
                record.predicted_winner_id,
                record.actual_winner_id,
                record.matched_replay_path,
                now,
            ],
        )
        .map_err(|source| StoreError::Query {
            operation: "record_live_prediction",
            source,
        })?;
        Ok(())
    }

    /// Retroactively match stored live predictions against a loaded replay's actual winner.
    pub fn match_predictions_with_replay(
        &self,
        path: &Path,
        snapshot: &MatchSnapshot,
    ) -> Result<usize, StoreError> {
        let Some(battle_id) = snapshot.meta.battle_id.as_deref() else {
            return Ok(0);
        };
        let Some(winner_id) = snapshot
            .meta
            .result
            .winner_player_ids
            .first()
            .map(String::as_str)
        else {
            return Ok(0);
        };
        let path_str = path.to_string_lossy();
        let updated = self
            .conn
            .execute(
                "UPDATE live_predictions
             SET actual_winner_id = ?1, matched_replay_path = ?2
             WHERE battle_id = ?3 AND actual_winner_id IS NULL",
                params![winner_id, path_str.as_ref(), battle_id],
            )
            .map_err(|source| StoreError::Query {
                operation: "match_predictions_with_replay",
                source,
            })?;
        Ok(updated)
    }

    /// List recorded live predictions, optionally filtered by `battle_id`.
    pub fn list_live_predictions(
        &self,
        battle_id: Option<&str>,
    ) -> Result<Vec<LivePredictionRecord>, StoreError> {
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<LivePredictionRecord> {
            Ok(LivePredictionRecord {
                battle_id: row.get(0)?,
                round: row.get::<_, i64>(1)? as u32,
                is_spectating: row.get::<_, i64>(2)? != 0,
                player0_id: row.get(3)?,
                player0_name: row.get(4)?,
                player1_id: row.get(5)?,
                player1_name: row.get(6)?,
                player0_win_prob: row.get(7)?,
                predicted_winner_id: row.get(8)?,
                actual_winner_id: row.get(9)?,
                matched_replay_path: row.get(10)?,
            })
        };
        if let Some(battle_id) = battle_id {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT battle_id, round, is_spectating,
                        player0_id, player0_name, player1_id, player1_name,
                        player0_win_prob, predicted_winner_id,
                        actual_winner_id, matched_replay_path
                 FROM live_predictions
                 WHERE battle_id = ?1
                 ORDER BY round ASC",
                )
                .map_err(|source| StoreError::Query {
                    operation: "list_live_predictions",
                    source,
                })?;
            let rows = stmt
                .query_map(params![battle_id], map_row)
                .map_err(|source| StoreError::Query {
                    operation: "list_live_predictions",
                    source,
                })?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|source| StoreError::Query {
                    operation: "list_live_predictions",
                    source,
                })?;
            Ok(rows)
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT battle_id, round, is_spectating,
                        player0_id, player0_name, player1_id, player1_name,
                        player0_win_prob, predicted_winner_id,
                        actual_winner_id, matched_replay_path
                 FROM live_predictions
                 ORDER BY updated_at DESC, round ASC",
                )
                .map_err(|source| StoreError::Query {
                    operation: "list_live_predictions",
                    source,
                })?;
            let rows = stmt
                .query_map([], map_row)
                .map_err(|source| StoreError::Query {
                    operation: "list_live_predictions",
                    source,
                })?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|source| StoreError::Query {
                    operation: "list_live_predictions",
                    source,
                })?;
            Ok(rows)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_predictions_persist_and_match_replay_outcome() {
        let store = AppStore::open_in_memory().unwrap();
        let record = LivePredictionRecord {
            battle_id: "20261216--spectate1".to_owned(),
            round: 7,
            is_spectating: true,
            player0_id: "p0".to_owned(),
            player0_name: "Alpha".to_owned(),
            player1_id: "p1".to_owned(),
            player1_name: "Beta".to_owned(),
            player0_win_prob: 0.64,
            predicted_winner_id: "p0".to_owned(),
            actual_winner_id: None,
            matched_replay_path: None,
        };
        store.record_live_prediction(&record).unwrap();
        let listed = store
            .list_live_predictions(Some("20261216--spectate1"))
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].actual_winner_id, None);

        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/replays/ranked-2379.grbr");
        let mut snapshot = load_replay(&fixture).unwrap();
        snapshot.meta.battle_id = Some("20261216--spectate1".to_owned());
        let expected_winner = snapshot.meta.result.winner_player_ids.first().cloned();

        let matched = store
            .match_predictions_with_replay(&fixture, &snapshot)
            .unwrap();
        if expected_winner.is_some() {
            assert_eq!(matched, 1);
            let updated = store
                .list_live_predictions(Some("20261216--spectate1"))
                .unwrap();
            assert_eq!(updated[0].actual_winner_id, expected_winner);
            assert!(updated[0].matched_replay_path.is_some());
        }
    }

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
