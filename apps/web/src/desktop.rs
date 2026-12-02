//! Desktop app shell: finds the local game install through the Tauri shell,
//! lists its replays newest first and follows the live file watcher.

use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::{Deserialize, Serialize};
use tb_domain::MatchSnapshot;

use crate::tauri_bridge::{self as bridge, invoke};
use crate::{ReplayFileInput, ReplayLoad, replay_content};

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
                    .rfind(|line| !line.trim().is_empty())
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
pub(crate) fn DesktopShell(load: ReplayLoad) -> impl IntoView {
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
    let filter = RwSignal::new(String::new());
    let override_path = RwSignal::new(String::new());
    spawn_local(async move {
        // Rescan stays disabled until this finishes, so this discovery is the
        // first and every watcher starts with its listeners in place.
        panel.listen().await;
        panel.discover(String::new()).await;
    });

    let live = RwSignal::new(false);
    let is_narrow = || {
        leptos::web_sys::window()
            .and_then(|window| window.match_media("(width < 900px)").ok().flatten())
            .is_some_and(|query| query.matches())
    };
    let narrow = RwSignal::new(is_narrow());
    let resize = window_event_listener(leptos::ev::resize, move |_| narrow.set(is_narrow()));
    on_cleanup(move || resize.remove());

    let sidebar = RwSignal::new(!narrow.get_untracked());
    let settings = RwSignal::new(false);
    let library_toggle = NodeRef::<leptos::html::Button>::new();
    let settings_drawer = NodeRef::<leptos::html::Div>::new();
    let override_input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if settings.get()
            && let (Some(drawer), Some(input)) = (settings_drawer.get(), override_input.get())
        {
            drawer.scroll_into_view();
            let _ = input.focus();
        }
    });
    let close_library = move || {
        sidebar.set(false);
        settings.set(false);
        if narrow.get_untracked()
            && let Some(toggle) = library_toggle.get()
        {
            let _ = toggle.focus();
        }
    };
    let show_workspace = move |show_live| {
        live.set(show_live);
        if narrow.get_untracked() && sidebar.get_untracked() {
            close_library();
        }
    };
    let file_input = NodeRef::<leptos::html::Input>::new();
    let open = move |path: String| {
        show_workspace(false);
        let request = load.begin();
        spawn_local(async move {
            let result = invoke::<MatchSnapshot, _>("load_replay", &PathArgs { path: &path }).await;
            load.finish(request, Some(path), result);
        });
    };
    let match_title = Memo::new(move |_| {
        load.result.with(|loaded| {
            let Some((_, Ok(snapshot))) = loaded else {
                return "Tactibellum".to_owned();
            };
            let players = snapshot
                .meta
                .players
                .iter()
                .map(|player| player.name.as_str())
                .collect::<Vec<_>>()
                .join(" vs ");
            let winners = snapshot
                .meta
                .players
                .iter()
                .filter(|player| snapshot.meta.result.winner_player_ids.contains(&player.id))
                .map(|player| player.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            if winners.is_empty() {
                players
            } else {
                format!("{players} · Winner: {winners}")
            }
        })
    });
    let active_path = Memo::new(move |_| {
        load.result.with(|loaded| match loaded {
            Some((path, Ok(_))) => path.clone(),
            _ => None,
        })
    });
    let watch_status = move || {
        if panel.listeners_pending.get() {
            "Connecting watcher"
        } else if panel.watching.get() && panel.listeners_ready.get() {
            "Watching Steam replays"
        } else if panel.install.with(Option::is_none) {
            "Steam install unavailable"
        } else {
            "Watcher inactive"
        }
    };

    view! {
        <div class="desktop-shell" class:sidebar-open=move || sidebar.get()>
            <header class="desktop-topbar">
                <button type="button" node_ref=library_toggle aria-controls="replay-library" aria-expanded=move || sidebar.get().to_string()
                    on:click=move |_| {
                        if sidebar.get_untracked() {
                            close_library();
                        } else {
                            sidebar.set(true);
                        }
                    }
                >"Library"</button>
                <div class="desktop-modes" role="group" aria-label="Mode">
                    <button type="button" aria-pressed=move || (!live.get()).to_string()
                        on:click=move |_| show_workspace(false)>"Replays"</button>
                    <button type="button" aria-pressed=move || live.get().to_string()
                        on:click=move |_| show_workspace(true)>"Live"</button>
                </div>
                <h1 class="desktop-title" title=move || match_title.get()>{move || match_title.get()}</h1>
                <span class="watch-status" role="status">{watch_status}</span>
                <ReplayFileInput load node_ref=file_input hidden=true />
                <button type="button" on:click=move |_| {
                    if let Some(input) = file_input.get() {
                        show_workspace(false);
                        input.click();
                    }
                }>"Open file"</button>
                <button type="button" on:click=move |_| {
                    show_workspace(false);
                    load.sample();
                }>"Sample"</button>
                <button type="button" disabled=move || panel.listeners_pending.get()
                    on:click=move |_| panel.rescan(override_path.get_untracked())
                >"Rescan"</button>
                <button type="button" aria-controls="steam-settings" aria-expanded=move || settings.get().to_string()
                    on:click=move |_| {
                        if settings.get_untracked() {
                            settings.set(false);
                        } else {
                            sidebar.set(true);
                            settings.set(true);
                        }
                    }
                >"Steam settings"</button>
                {move || panel.listen_error.get().map(|message| view! { <p role="alert" class="error desktop-alert">{message}</p> })}
                {move || panel.error.get().map(|message| view! { <p role="alert" class="error desktop-alert">{message}</p> })}
            </header>
            <aside id="replay-library" class="desktop-sidebar" aria-labelledby="library-heading" hidden=move || !sidebar.get()>
                <div id="steam-settings" node_ref=settings_drawer hidden=move || !settings.get()>
                    <h2>"Steam settings"</h2>
                    <p class="ingest-status" aria-live="polite">
                        {move || match panel.install.get() {
                            Some(install) => format!("{}: {}", install.source, install.data_dir),
                            None => "No Mechabellum install found. Enter the game data folder below.".to_owned(),
                        }}
                    </p>
                    <form class="ingest-override" on:submit=move |ev| {
                        ev.prevent_default();
                        if !panel.listeners_pending.get_untracked() {
                            panel.rescan(override_path.get_untracked());
                        }
                    }>
                        <label for="ingest-override-path">"Game data folder (optional)"</label>
                        <input id="ingest-override-path" node_ref=override_input type="text" placeholder="Detected automatically" bind:value=override_path />
                        <button type="submit" disabled=move || panel.listeners_pending.get()>"Rescan"</button>
                    </form>
                </div>
                <h2 id="library-heading">"Local replays"</h2>
                <input class="replay-filter" type="search" aria-label="Filter replays by filename"
                    placeholder="Filter replays…" on:input=move |ev| filter.set(event_target_value(&ev))
                />
                {move || {
                    let query = filter.with(|query| query.trim().to_lowercase());
                    let replays: Vec<_> = panel.replays.with(|replays| {
                        replays.iter().filter(|replay| {
                            query.is_empty() || replay.file_name.to_lowercase().contains(&query)
                        }).cloned().collect()
                    });
                    if replays.is_empty() {
                        let message = if query.is_empty() { "No replays found yet." } else { "No matching replays" };
                        return view! { <p class="ingest-status" role="status">{message}</p> }.into_any();
                    }
                    view! {
                        <ul class="replay-list">
                            {replays.into_iter().map(|replay| {
                                let path = replay.path.clone();
                                let row_path = path.clone();
                                view! {
                                    <li>
                                        <button type="button" title=replay.path
                                            aria-current=move || active_path.with(|active| active.as_ref() == Some(&row_path)).to_string()
                                            on:click=move |_| open(path.clone())
                                        >
                                            <span>{replay.file_name}</span>
                                            <span class="replay-size">{size_label(replay.size_bytes)}</span>
                                        </button>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    }.into_any()
                }}
            </aside>
            <main class="desktop-stage" inert=move || narrow.get() && sidebar.get()>
                <div class="desktop-replay" hidden=move || live.get()>
                    {move || load.result.get().map_or_else(
                        || view! { <p class="desktop-empty">"Select a replay from the library, open a file, or load the sample replay."</p> }.into_any(),
                        |(_, result)| replay_content(result),
                    )}
                </div>
                <div class="desktop-live" hidden=move || !live.get()>
                    <h2>"Live watcher"</h2>
                    {move || panel.install.with(|install| install.as_ref().is_some_and(|install| !install.player_log_exists))
                        .then(|| view! { <p>"Player.log has not been created yet."</p> })}
                    <h3>{move || format!("Player.log · {} lines", panel.log_lines.get())}</h3>
                    <pre class="ingest-log-lines">{move || panel.last_line.get()}</pre>
                </div>
            </main>
        </div>
    }
}
