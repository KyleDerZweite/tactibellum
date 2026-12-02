//! Desktop ingest panel: finds the local game install through the Tauri shell,
//! lists its replays newest first and follows the live file watcher.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::{Deserialize, Serialize};
use tb_domain::MatchSnapshot;

use crate::Loaded;
use crate::tauri_bridge::{self as bridge, invoke};

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Install {
    data_dir: String,
    player_log_exists: bool,
    replays_dir: Option<String>,
    replay_scan_root: String,
    source: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct ReplayFile {
    path: String,
    file_name: String,
    size_bytes: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LogLines {
    watch_id: u64,
    lines: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IngestErrorMessage {
    watch_id: u64,
    message: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplayChanged {
    watch_id: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DiscoverArgs {
    override_path: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanArgs<'a> {
    scan_root: &'a str,
}

#[derive(Debug, Serialize)]
struct NoArgs {}

#[derive(Debug, Serialize)]
struct PathArgs<'a> {
    path: &'a str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WatchArgs<'a> {
    data_dir: &'a str,
    replays_dir: Option<&'a str>,
    watch_id: u64,
}

#[derive(Debug, Clone, Copy)]
struct Panel {
    install: RwSignal<Option<Install>>,
    replays: RwSignal<Vec<ReplayFile>>,
    watching: RwSignal<bool>,
    /// Id of the watcher started for the shown install; events from any other
    /// watcher are stale.
    active_watch_id: RwSignal<Option<u64>>,
    log_lines: RwSignal<usize>,
    last_line: RwSignal<Option<String>>,
    error: RwSignal<Option<String>>,
    /// Set when event listeners fail to register; kept across rescans.
    listen_error: RwSignal<Option<String>>,
    listeners_ready: RwSignal<bool>,
    /// True until listener registration finishes, so no watcher starts before
    /// its events can be received.
    listeners_pending: RwSignal<bool>,
    /// Bumped on every discovery so results from an older one are dropped.
    generation: RwSignal<u64>,
}

impl Panel {
    fn refresh_replays(self) {
        spawn_local(self.list_replays(self.generation.get_untracked()));
    }

    fn is_current(self, generation: u64) -> bool {
        self.generation.get_untracked() == generation
    }

    /// Watcher events count only when they come from the watcher started for
    /// the shown install.
    fn accepts_events(self, watch_id: u64) -> bool {
        self.watching.get_untracked()
            && self.install.with_untracked(Option::is_some)
            && self.active_watch_id.get_untracked() == Some(watch_id)
    }

    async fn list_replays(self, generation: u64) {
        let Some(root) = self.install.get_untracked().map(|i| i.replay_scan_root) else {
            return;
        };
        let result =
            invoke::<Vec<ReplayFile>, _>("list_replays", &ScanArgs { scan_root: &root }).await;
        if !self.is_current(generation) {
            return;
        }
        match result {
            Ok(list) => self.replays.set(list),
            Err(message) => self.error.set(Some(message)),
        }
    }

    fn rescan(self, override_path: String) {
        spawn_local(self.discover(override_path));
    }

    /// Finds the install, starts the watcher and only then lists replays, so a
    /// replay written in between is caught by either the scan or the watcher.
    async fn discover(self, override_path: String) {
        self.generation.update(|g| *g += 1);
        let generation = self.generation.get_untracked();
        self.error.set(None);
        let override_path = Some(override_path.trim().to_owned()).filter(|p| !p.is_empty());
        let installs =
            invoke::<Vec<Install>, _>("discover_installs", &DiscoverArgs { override_path }).await;
        if !self.is_current(generation) {
            return;
        }
        let install = match installs {
            Ok(installs) => installs.into_iter().next(),
            Err(message) => {
                self.error.set(Some(message));
                return;
            }
        };
        self.install.set(install.clone());
        self.replays.set(Vec::new());
        self.watching.set(false);
        self.active_watch_id.set(None);
        self.log_lines.set(0);
        self.last_line.set(None);
        let Some(install) = install else {
            if let Err(message) = invoke::<(), _>("stop_watching", &NoArgs {}).await
                && self.is_current(generation)
            {
                self.error.set(Some(message));
            }
            return;
        };
        // The generation doubles as the watch id. Accept its events before
        // the watcher starts, since it can emit before the command returns.
        let args = WatchArgs {
            data_dir: &install.data_dir,
            replays_dir: install.replays_dir.as_deref(),
            watch_id: generation,
        };
        self.active_watch_id.set(Some(generation));
        self.watching.set(true);
        let watch = invoke::<(), _>("start_watching", &args).await;
        if !self.is_current(generation) {
            return;
        }
        if let Err(message) = watch {
            self.watching.set(false);
            self.active_watch_id.set(None);
            self.error.set(Some(message));
        }
        self.list_replays(generation).await;
    }

    async fn listen(self) {
        let results = [
            bridge::listen(
                bridge::EVENT_REPLAY_CHANGED,
                move |payload: ReplayChanged| {
                    if self.accepts_events(payload.watch_id) {
                        self.refresh_replays()
                    }
                },
            )
            .await,
            bridge::listen(bridge::EVENT_PLAYER_LOG_LINES, move |payload: LogLines| {
                if !self.accepts_events(payload.watch_id) {
                    return;
                }
                self.install.update(|install| {
                    if let Some(install) = install {
                        install.player_log_exists = true;
                    }
                });
                self.log_lines.update(|count| *count += payload.lines.len());
                if let Some(line) = payload
                    .lines
                    .into_iter()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                {
                    self.last_line.set(Some(line));
                }
            })
            .await,
            bridge::listen(bridge::EVENT_ERROR, move |payload: IngestErrorMessage| {
                if self.accepts_events(payload.watch_id) {
                    self.error.set(Some(payload.message))
                }
            })
            .await,
        ];
        match results.into_iter().find(Result::is_err) {
            Some(Err(message)) => self.listen_error.set(Some(message)),
            _ => self.listeners_ready.set(true),
        }
        self.listeners_pending.set(false);
    }
}

fn size_label(bytes: u64) -> String {
    format!("{} KB", bytes.div_ceil(1024))
}

#[component]
pub fn DesktopIngest(set_loaded: WriteSignal<Option<Loaded>>) -> impl IntoView {
    let panel = Panel {
        install: RwSignal::new(None),
        replays: RwSignal::new(Vec::new()),
        watching: RwSignal::new(false),
        active_watch_id: RwSignal::new(None),
        log_lines: RwSignal::new(0),
        last_line: RwSignal::new(None),
        error: RwSignal::new(None),
        listen_error: RwSignal::new(None),
        listeners_ready: RwSignal::new(false),
        listeners_pending: RwSignal::new(true),
        generation: RwSignal::new(0),
    };
    let override_path = RwSignal::new(String::new());
    spawn_local(async move {
        // Rescan stays disabled until this finishes, so this discovery is the
        // first and every watcher starts with its listeners in place.
        panel.listen().await;
        panel.discover(String::new()).await;
    });

    let open = move |path: String| {
        spawn_local(async move {
            let result = invoke::<MatchSnapshot, _>("load_replay", &PathArgs { path: &path }).await;
            set_loaded.set(Some(result));
        });
    };

    view! {
        <div class="desktop-ingest">
            <p class="ingest-status" aria-live="polite">
                {move || match panel.install.get() {
                    Some(install) => format!("{}: {}", install.source, install.data_dir),
                    None => "No Mechabellum install found. Enter the game data folder below.".to_owned(),
                }}
            </p>
            <form
                class="ingest-override"
                on:submit=move |ev| {
                    ev.prevent_default();
                    if panel.listeners_pending.get_untracked() {
                        return;
                    }
                    panel.rescan(override_path.get_untracked());
                }
            >
                <label for="ingest-override-path">"Game data folder (optional)"</label>
                <div class="ingest-override-row">
                    <input
                        id="ingest-override-path"
                        type="text"
                        placeholder="Detected automatically"
                        bind:value=override_path
                    />
                    <button type="submit" disabled=move || panel.listeners_pending.get()>"Rescan"</button>
                </div>
            </form>
            <p class="ingest-status">
                {move || {
                    let watcher = if panel.watching.get() && panel.listeners_ready.get() { "Watching for new replays" } else { "Not watching" };
                    let log = match panel.install.get() {
                        Some(install) if !install.player_log_exists => " · Player.log not created yet".to_owned(),
                        _ => format!(" · {} Player.log lines", panel.log_lines.get()),
                    };
                    format!("{watcher}{log}")
                }}
            </p>
            {move || panel.last_line.get().map(|line| view! { <pre class="ingest-last-line">{line}</pre> })}
            {move || panel.listen_error.get().map(|message| view! { <p role="alert" class="error">{message}</p> })}
            {move || panel.error.get().map(|message| view! { <p role="alert" class="error">{message}</p> })}
            <h2 class="ingest-heading">"Local replays"</h2>
            {move || {
                let replays = panel.replays.get();
                if replays.is_empty() {
                    return view! { <p class="ingest-status">"No replays found yet."</p> }.into_any();
                }
                view! {
                    <ul class="replay-list">
                        {replays
                            .into_iter()
                            .map(|replay| {
                                let path = replay.path.clone();
                                view! {
                                    <li>
                                        <button type="button" title=replay.path.clone() on:click=move |_| open(path.clone())>
                                            <span>{replay.file_name}</span>
                                            <span class="replay-size">{size_label(replay.size_bytes)}</span>
                                        </button>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                }
                    .into_any()
            }}
        </div>
    }
}
