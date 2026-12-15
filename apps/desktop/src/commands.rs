//! Tauri IPC commands. Each command is a thin wrapper over `tb-ingest`; the
//! conversion to serializable DTOs is plain Rust so it can be unit tested.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::Receiver;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tb_analysis::{SurrogateEval, SurrogateModel};
use tb_domain::MatchSnapshot;
use tb_domain::live::{LiveSession, MatchRatings};
use tb_ingest::cache::{LiveSessionCache, RatingsCache};
use tb_ingest::live_log::LiveLogParser;
use tb_ingest::store::AppStore;
use tb_ingest::{DiscoverySource, IngestEvent, IngestWatcher, MechabellumPaths, ReplayEntry};

pub const EVENT_REPLAY_CHANGED: &str = "ingest://replay-changed";
pub const EVENT_LIVE_SESSION: &str = "ingest://live-session";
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
pub struct LiveSessionPayload<'a> {
    pub watch_id: u64,
    pub session: &'a LiveSession,
    pub ratings: MatchRatings,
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
    fn live(watch_id: u64, session: &LiveSession, ratings: MatchRatings) -> Self {
        Self {
            name: EVENT_LIVE_SESSION,
            payload: serde_json::json!(LiveSessionPayload {
                watch_id,
                session,
                ratings
            }),
        }
    }

    fn replay_changed(watch_id: u64, path: &Path) -> Self {
        Self {
            name: EVENT_REPLAY_CHANGED,
            payload: serde_json::json!(ReplayChangedPayload {
                watch_id,
                path: display(path)
            }),
        }
    }

    fn error(watch_id: u64, message: String) -> Self {
        Self {
            name: EVENT_ERROR,
            payload: serde_json::json!(ErrorPayload { watch_id, message }),
        }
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
    let previous_log = paths.player_log.with_file_name("Player-prev.log");
    std::thread::Builder::new()
        .name("ingest-events".to_owned())
        .spawn(move || forward(rx, watch_id, &previous_log, &mut emit))
        .map_err(|e| e.to_string())?;
    Ok(watcher)
}

fn forward(
    rx: Receiver<IngestEvent>,
    watch_id: u64,
    previous_log: &Path,
    emit: &mut impl FnMut(FrontendEvent),
) {
    let cache = LiveSessionCache::open(LiveSessionCache::default_path());
    let mut ratings_cache = RatingsCache::open(RatingsCache::default_path());
    let mut parser = LiveLogParser::default();
    if let Ok(file) = File::open(previous_log) {
        let mut previous = LiveLogParser::default();
        let mut ratings = MatchRatings::new();
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            previous.push_line(&line, &mut ratings);
        }
        let _ = ratings_cache.merge(&ratings);
    }
    let cached = cache.load().filter(|session| session.battle_id.is_some());
    if cached.is_some() || !ratings_cache.ratings().is_empty() {
        emit(FrontendEvent::live(
            watch_id,
            cached.as_ref().unwrap_or(parser.session()),
            ratings_cache.ratings().clone(),
        ));
    }
    for event in rx {
        match event {
            IngestEvent::ReplayChanged(path) => {
                emit(FrontendEvent::replay_changed(watch_id, &path))
            }
            IngestEvent::PlayerLogRestarted => {
                parser = LiveLogParser::default();
                let _ = cache.save(parser.session());
                emit(FrontendEvent::live(
                    watch_id,
                    parser.session(),
                    MatchRatings::new(),
                ));
            }
            IngestEvent::PlayerLogLines(lines) => {
                let mut ratings = MatchRatings::new();
                let previous = parser.session().clone();
                for line in lines {
                    parser.push_line(&line, &mut ratings);
                }
                if previous != *parser.session() || !ratings.is_empty() {
                    let _ = ratings_cache.merge(&ratings);
                    if previous != *parser.session() {
                        let _ = cache.save(parser.session());
                    }
                    emit(FrontendEvent::live(watch_id, parser.session(), ratings));
                }
            }
            IngestEvent::Error(message) => emit(FrontendEvent::error(watch_id, message)),
        }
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
pub struct AppStoreState(Mutex<AppStore>);

impl Default for AppStoreState {
    fn default() -> Self {
        Self(Mutex::new(AppStore::open(AppStore::default_path())))
    }
}

#[tauri::command]
pub async fn kv_get(key: String, app: AppHandle) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppStoreState>();
        let store = state
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Ok(store.get_kv(&key))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn kv_set(key: String, value: String, app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppStoreState>();
        let store = state
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        store.set_kv(&key, &value)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn load_replay(path: String, app: AppHandle) -> Result<MatchSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppStoreState>();
        state
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .load_replay(Path::new(&path))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

// Use original actions and the recorded seed only when the selected file still
// matches the displayed checkpoint. Imported files may have no path on disk.
fn verified_replay(
    path: &Path,
    round: &tb_domain::RoundSnapshot,
    blue: &str,
    red: &str,
) -> Option<Vec<u8>> {
    use std::io::Read;
    if !path.extension()?.eq_ignore_ascii_case("grbr") || !path.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(tb_grbr::envelope::MAX_REPLAY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let snapshot = tb_grbr::parse_replay(&bytes, "", Some(tb_domain::PatchData::bundled())).ok()?;
    let [a, b] = snapshot.meta.players.as_slice() else {
        return None;
    };
    if a.id != blue || b.id != red || !snapshot.rounds.contains(round) {
        return None;
    }
    Some(bytes)
}

/// Run the detailed baseline away from the webview. A single native worker
/// bounds the cost of switching between rounds while a fight is in progress.
#[tauri::command]
pub async fn detailed_fight(
    path: Option<String>,
    round: tb_domain::RoundSnapshot,
    blue: String,
    red: String,
    map_id: Option<i32>,
) -> Result<([i32; 2], bool), String> {
    static GATE: Mutex<()> = Mutex::new(());
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = GATE
            .try_lock()
            .map_err(|_| "A detailed fight is already running. Try again shortly.")?;
        if blue == red
            || round.players.len() != 2
            || round
                .players
                .values()
                .any(|s| s.units.len() > tb_analysis::live_calc::SIM_SQUADS_PER_SIDE)
        {
            return Err("Choose a 1v1 round with up to 96 squads per side.".into());
        }
        if round
            .players
            .values()
            .flat_map(|p| &p.actions)
            .any(|a| a.kind == tb_domain::ActionKind::Concede)
        {
            return Err("This round ended in a concession.".into());
        }
        let bytes = path
            .as_deref()
            .and_then(|p| verified_replay(Path::new(p), &round, &blue, &red));
        let recorded = bytes
            .as_deref()
            .and_then(|data| tb_combat::replay(data).ok()?.remove(&round.round_number));
        if matches!(&recorded,Some(Err(reason)) if reason==tb_combat::INCOMPLETE) {
            return Err("The replay ended before both players finished deploying.".into());
        }
        let recorded = recorded.and_then(Result::ok);
        let original = recorded.is_some();
        let layout = match recorded {
            Some(layout) => layout,
            None => {
                if round.players.values().any(|p| p.units.is_empty()) {
                    return Err(
                        "Both armies are required. This replay is missing a deployment.".into(),
                    );
                }
                let mut layout = tb_combat::adapter::from_snapshot(&round, &blue, &red, map_id)?;
                layout.seed = bytes
                    .as_deref()
                    .and_then(tb_combat::recorded_seed)
                    .or(layout.seed);
                layout
            }
        };
        tb_combat::fight(layout, &std::sync::atomic::AtomicBool::new(false)).map(|d| (d, original))
    })
    .await
    .map_err(|_| "The detailed simulation worker stopped.".to_string())?
}

/// Fit the local surrogate outcome model on a native background thread using
/// the cached snapshots in SQLite, keeping the webview UI thread completely free.
#[tauri::command]
pub async fn fit_surrogate_model(
    paths: Vec<String>,
    app: AppHandle,
) -> Result<(SurrogateModel, SurrogateEval), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut snapshots = Vec::with_capacity(paths.len());
        {
            let state = app.state::<AppStoreState>();
            let store = state
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for path in &paths {
                if let Ok(snap) = store.load_replay(Path::new(path)) {
                    snapshots.push(snap);
                }
            }
        }
        let refs: Vec<&MatchSnapshot> = snapshots.iter().collect();
        Ok(SurrogateModel::fit(&refs))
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
        let event = FrontendEvent::replay_changed(3, Path::new("/r/b.grbr"));
        assert_eq!(event.name, EVENT_REPLAY_CHANGED);
        assert_eq!(
            event.payload,
            serde_json::json!({"watchId": 3, "path": "/r/b.grbr"})
        );

        let legacy =
            serde_json::json!({"phase": "idle", "round": null, "opponent": null, "mode": null});
        let session: LiveSession = serde_json::from_value(legacy).unwrap();
        assert_eq!(session, LiveSession::default());
        let event = FrontendEvent::live(3, &session, MatchRatings::new());
        assert_eq!(event.name, EVENT_LIVE_SESSION);
        assert_eq!(
            event.payload,
            serde_json::json!({
                "watchId": 3,
                "session": {
                    "battle_id": null,
                    "phase": "idle", "round": null, "opponent": null, "mode": null,
                    "players": [], "last_round_own_units": []
                },
                "ratings": {}
            })
        );

        let event = FrontendEvent::error(3, "bad".to_owned());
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
            forward(rx, 1, Path::new("missing.log"), &mut |_| {});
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
