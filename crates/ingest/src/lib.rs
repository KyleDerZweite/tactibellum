//! Native, read-only ingest of Mechabellum game data: Steam and Proton path
//! discovery, replay scanning and loading, and `Player.log` tailing.

pub mod cache;
pub mod discovery;
pub mod live_log;
pub mod platform;
pub mod replays;
pub mod store;
pub mod watcher;

pub use discovery::{
    DiscoverySource, MECHABELLUM_APP_ID, MechabellumPaths, PROTON_DATA_SUBPATH,
    STEAM_REPLAY_SUBPATH, WINDOWS_DATA_SUBPATH, WindowsLayout, discover, discover_from_env,
    discover_windows, parse_library_folders,
};
pub use replays::{ReplayEntry, load_replay, scan_replays};
pub use watcher::{IngestEvent, IngestWatcher, PlayerLogTailer};

use std::path::PathBuf;

/// Failures while reading game data from disk.
#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("replay {path} is {size} bytes, above the {max} byte limit")]
    TooLarge { path: PathBuf, size: u64, max: u64 },
    #[error("replay {path} could not be parsed: {source}")]
    Replay {
        path: PathBuf,
        #[source]
        source: tb_grbr::ReplayError,
    },
    #[error("file watcher error: {0}")]
    Watch(#[from] notify::Error),
}

impl IngestError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
