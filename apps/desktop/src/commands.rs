//! Tauri IPC commands. Each command is a thin wrapper over `tb-ingest`; the
//! conversion to serializable DTOs is plain Rust so it can be unit tested.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::Receiver;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tb_domain::MatchSnapshot;
use tb_ingest::cache::ReplayCache;
use tb_ingest::{DiscoverySource, IngestEvent, IngestWatcher, MechabellumPaths, ReplayEntry};

pub const EVENT_REPLAY_CHANGED: &str = "ingest://replay-changed";
pub const EVENT_PLAYER_LOG_LINES: &str = "ingest://player-log-lines";
pub const EVENT_ERROR: &str = "ingest://error";

/// One discovered game install, as sent to the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiscoveredInstallDto {
    pub data_dir: String,
    pub player_log: String,
    pub player_log_exists: bool,
    pub replays_dir: Option<String>,
    pub replay_scan_root: String,
    pub source: String,
}

impl From<&MechabellumPaths> for DiscoveredInstallDto {
    fn from(paths: &MechabellumPaths) -> Self {
        Self {
            data_dir: display(&paths.data_dir),
            player_log: display(&paths.player_log),
            player_log_exists: paths.player_log_exists(),
            replays_dir: paths.replays_dir.as_deref().map(display),
            replay_scan_root: display(paths.replay_scan_root()),
            source: source_label(&paths.source),
        }
    }
}

/// One replay file on disk, as sent to the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReplayEntryDto {
    pub path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub modified_unix: Option<u64>,
}

impl From<&ReplayEntry> for ReplayEntryDto {
    fn from(entry: &ReplayEntry) -> Self {
        Self {
            path: display(&entry.path),
            file_name: entry.file_name.clone(),
            size_bytes: entry.size_bytes,
            modified_unix: entry.modified_unix,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayChangedPayload {
    pub watch_id: u64,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerLogLinesPayload {
    pub watch_id: u64,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorPayload {
    pub watch_id: u64,
    pub message: String,
}

/// A watcher event mapped to its Tauri event name and JSON payload.
#[derive(Debug, Clone, PartialEq)]
pub struct FrontendEvent {
    pub name: &'static str,
    pub payload: serde_json::Value,
}

impl FrontendEvent {
    /// Map `event` from the watcher identified by `watch_id`.
    pub fn new(watch_id: u64, event: IngestEvent) -> Self {
        let (name, payload) = match event {
            IngestEvent::ReplayChanged(path) => (
                EVENT_REPLAY_CHANGED,
                serde_json::json!(ReplayChangedPayload {
                    watch_id,
                    path: display(&path)
                }),
            ),
            IngestEvent::PlayerLogLines(lines) => (
                EVENT_PLAYER_LOG_LINES,
                serde_json::json!(PlayerLogLinesPayload { watch_id, lines }),
            ),
            IngestEvent::Error(message) => (
                EVENT_ERROR,
                serde_json::json!(ErrorPayload { watch_id, message }),
            ),
        };
        Self { name, payload }
    }
}

/// The active file watcher. Replacing it drops the old watcher, which closes
/// its channel and ends the thread that forwards its events. The frontend
/// picks a new id for each watcher that tags its events, so it can drop events
/// an old forwarding thread still emits after a replacement.
#[derive(Debug, Default)]
pub struct WatcherState(Mutex<Option<IngestWatcher>>);

impl WatcherState {
    /// Store `watcher` as the active one and drop any previous watcher.
    pub fn replace(&self, watcher: IngestWatcher) {
        let previous = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .replace(watcher);
        drop(previous);
    }

    /// Drop the active watcher, if any.
    pub fn clear(&self) {
        let previous = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        drop(previous);
    }

    pub fn is_active(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }
}

fn display(path: &Path) -> String {
    path.display().to_string()
}

fn source_label(source: &DiscoverySource) -> String {
    match source {
        DiscoverySource::Override => "Manual path".to_owned(),
        DiscoverySource::NativeSteam => "Steam".to_owned(),
        DiscoverySource::FlatpakSteam => "Flatpak Steam".to_owned(),
        DiscoverySource::LibraryFolder { root } => {
            format!("Steam library listed in {}", root.display())
        }
    }
}

/// Paths to watch for a data directory picked in the frontend.
pub fn watch_paths(data_dir: String, replays_dir: Option<String>) -> MechabellumPaths {
    let data_dir = PathBuf::from(data_dir);
    MechabellumPaths {
        player_log: data_dir.join("Player.log"),
        data_dir,
        replays_dir: replays_dir.map(PathBuf::from),
        source: DiscoverySource::Override,
    }
}

/// Start the watcher and forward its events until the channel closes.
pub fn start_forwarding(
    paths: &MechabellumPaths,
    watch_id: u64,
    mut emit: impl FnMut(FrontendEvent) + Send + 'static,
) -> Result<IngestWatcher, String> {
    let (watcher, rx) = IngestWatcher::start(paths).map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("ingest-events".to_owned())
        .spawn(move || forward(rx, watch_id, &mut emit))
        .map_err(|e| e.to_string())?;
    Ok(watcher)
}

fn forward(rx: Receiver<IngestEvent>, watch_id: u64, emit: &mut impl FnMut(FrontendEvent)) {
    for event in rx {
        emit(FrontendEvent::new(watch_id, event));
    }
}

#[tauri::command]
pub fn discover_installs(
    override_path: Option<String>,
) -> Result<Vec<DiscoveredInstallDto>, String> {
    let override_path = override_path.filter(|p| !p.trim().is_empty());
    Ok(
        tb_ingest::discover_from_env(override_path.as_deref().map(Path::new))
            .iter()
            .map(DiscoveredInstallDto::from)
            .collect(),
    )
}

#[tauri::command]
pub fn list_replays(scan_root: String) -> Result<Vec<ReplayEntryDto>, String> {
    tb_ingest::scan_replays(Path::new(&scan_root))
        .map(|entries| entries.iter().map(ReplayEntryDto::from).collect())
        .map_err(|e| e.to_string())
}

#[derive(Debug)]
pub struct ReplayCacheState(Mutex<ReplayCache>);

impl Default for ReplayCacheState {
    fn default() -> Self {
        Self(Mutex::new(ReplayCache::open(ReplayCache::default_path())))
    }
}

#[tauri::command]
pub async fn load_replay(path: String, app: AppHandle) -> Result<MatchSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<ReplayCacheState>()
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .load(Path::new(&path))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn start_watching(
    app: AppHandle,
    state: State<'_, WatcherState>,
    data_dir: String,
    replays_dir: Option<String>,
    watch_id: u64,
) -> Result<(), String> {
    // Stop the previous watcher first so a failed start never leaves it running.
    state.clear();
    let paths = watch_paths(data_dir, replays_dir);
    let watcher = start_forwarding(&paths, watch_id, move |event| {
        if let Err(error) = app.emit(event.name, event.payload) {
            eprintln!("could not emit {}: {error}", event.name);
        }
    })?;
    state.replace(watcher);
    Ok(())
}

#[tauri::command]
pub fn stop_watching(state: State<'_, WatcherState>) {
    state.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn install_dto_falls_back_to_data_dir_for_scanning() {
        let paths = watch_paths("/games/data".to_owned(), None);
        let dto = DiscoveredInstallDto::from(&paths);
        assert_eq!(dto.data_dir, "/games/data");
        assert_eq!(dto.player_log, "/games/data/Player.log");
        assert!(!dto.player_log_exists);
        assert_eq!(dto.replays_dir, None);
        assert_eq!(dto.replay_scan_root, "/games/data");
        assert_eq!(dto.source, "Manual path");
    }

    #[test]
    fn install_dto_prefers_replay_folder() {
        let mut paths = watch_paths("/d".to_owned(), Some("/r".to_owned()));
        paths.source = DiscoverySource::LibraryFolder {
            root: PathBuf::from("/steam"),
        };
        let dto = DiscoveredInstallDto::from(&paths);
        assert_eq!(dto.replay_scan_root, "/r");
        assert_eq!(dto.source, "Steam library listed in /steam");
    }

    #[test]
    fn replay_entry_dto_keeps_fields() {
        let entry = ReplayEntry {
            path: PathBuf::from("/r/a.grbr"),
            file_name: "a.grbr".to_owned(),
            size_bytes: 42,
            modified_unix: Some(7),
        };
        let json = serde_json::to_value(ReplayEntryDto::from(&entry)).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"path": "/r/a.grbr", "file_name": "a.grbr", "size_bytes": 42, "modified_unix": 7})
        );
    }

    #[test]
    fn ingest_events_map_to_named_payloads() {
        let event = FrontendEvent::new(3, IngestEvent::ReplayChanged(PathBuf::from("/r/b.grbr")));
        assert_eq!(event.name, EVENT_REPLAY_CHANGED);
        assert_eq!(
            event.payload,
            serde_json::json!({"watchId": 3, "path": "/r/b.grbr"})
        );

        let event = FrontendEvent::new(3, IngestEvent::PlayerLogLines(vec!["x".to_owned()]));
        assert_eq!(event.name, EVENT_PLAYER_LOG_LINES);
        assert_eq!(
            event.payload,
            serde_json::json!({"watchId": 3, "lines": ["x"]})
        );

        let event = FrontendEvent::new(3, IngestEvent::Error("bad".to_owned()));
        assert_eq!(event.name, EVENT_ERROR);
        assert_eq!(
            event.payload,
            serde_json::json!({"watchId": 3, "message": "bad"})
        );
    }

    #[test]
    fn replacing_the_watcher_stops_the_old_forwarder() {
        let dir = tempfile::tempdir().unwrap();
        let paths = watch_paths(dir.path().display().to_string(), None);
        let state = WatcherState::default();
        assert!(!state.is_active());

        let (first, rx) = IngestWatcher::start(&paths).unwrap();
        let (done_tx, done_rx) = channel();
        std::thread::spawn(move || {
            forward(rx, 1, &mut |_| {});
            done_tx.send(()).unwrap();
        });
        state.replace(first);
        assert!(state.is_active());
        assert!(done_rx.recv_timeout(Duration::from_millis(100)).is_err());

        state.replace(start_forwarding(&paths, 2, |_| {}).unwrap());
        assert!(state.is_active());
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the old forwarding thread ends once its watcher is dropped");

        state.clear();
        assert!(!state.is_active());
    }
}
