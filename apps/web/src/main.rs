//! Tactibellum Companion App (Desktop via Tauri + Web parity).

mod desktop;
mod library;
mod tauri_bridge;

use std::collections::BTreeMap;
use std::sync::Arc;

use leptos::prelude::*;
use leptos::task::spawn_local;
use tb_analysis::live_calc::ReplayMatchupIndex;
use tb_domain::live::{LivePhase, apply_match_ratings};
use tb_domain::{MatchSnapshot, PatchData};
use tb_grbr::{MAX_REPLAY_BYTES, ReplayError};
use tb_ui::analytics::AnalyticsView;
use tb_ui::coach::{CoachCallbacks, CoachRequest};
use tb_ui::counter::{CounterCalculator, CounterView};
use tb_ui::dashboard::{DashboardLibraryState, DashboardView};
use tb_ui::icons::{Icon, IconKind};
use tb_ui::live::{LiveView, reactor_hp_peaks};
use tb_ui::player_names::PlayerNames;
use tb_ui::simulator::{DetailedFightRequest, SimulatorView};
use tb_ui::units::UnitsPanel;
use tb_ui::viewmodel::{
    DashboardKpisVM, HangarLoadout, MatchSummaryVM, compute_dashboard_kpis,
    infer_local_player_name, parse_players_from_filename, resolve_own_player_index,
};
use tb_ui::{ReplayWorkspace, RightDrawerMode};

const STORAGE_ERROR: &str =
    "Browser replay storage unavailable. Imported replays still work in this session.";
const LAST_REPLAY: &str = "tb.last-replay";
const DEMO_KEY: &str = "__demo__";
const DEMO_NAME: &str = "ranked-2379.grbr";
const DEMO_BYTES: &[u8] = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveView {
    Dashboard,
    Match,
    Live,
    Counter,
    Simulator,
    Analytics,
    Armory,
}

fn parse_bytes(bytes: &[u8], name: &str) -> Result<MatchSnapshot, String> {
    tb_grbr::parse_replay(bytes, name, Some(PatchData::bundled())).map_err(|e| e.to_string())
}

fn sanitize_error(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if raw == STORAGE_ERROR {
        return raw.to_owned();
    }
    if lower.contains("database") || lower.contains("sqlite") {
        return if lower.contains("locked") || lower.contains("busy") {
            "The local database is busy. Wait a moment and try Rescan."
        } else if lower.contains("disk is full") {
            "Free up disk space for the local database and try Rescan."
        } else {
            "Could not access the local database. Check file permissions and try Rescan."
        }
        .to_owned();
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        desktop::LIBRARY_TIMEOUT_MESSAGE.to_owned()
    } else if lower.contains("permission denied") || lower.contains("access is denied") {
        "Permission denied while accessing the replay folder. Check folder permissions or Settings."
            .to_owned()
    } else if lower.contains("too large") || lower.contains("exceeds") {
        "Replay file exceeds the supported size limit.".to_owned()
    } else if lower.contains(".grbr") || lower.contains("parse") || lower.contains("xml") {
        "Could not read this replay. Make sure it is a valid Mechabellum replay.".to_owned()
    } else if lower.contains("discover") || lower.contains("install") || lower.contains("steam") {
        "Could not locate the Mechabellum install folder. Check Settings and try Rescan.".to_owned()
    } else if lower.contains("list_replays")
        || lower.contains("read_dir")
        || lower.contains("scan")
        || lower.contains("directory")
    {
        "Could not scan the local replay folder. Check Settings and try Rescan.".to_owned()
    } else if lower.contains("not found") || lower.contains("no such file") {
        "The selected replay is no longer available on disk.".to_owned()
    } else {
        "An unexpected error occurred while loading replay data.".to_owned()
    }
}

fn now_unix_secs() -> u64 {
    (js_sys::Date::now() / 1000.0) as u64
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let is_desktop = tauri_bridge::is_tauri();
    let runtime = desktop::DesktopRuntime::new();
    if is_desktop {
        runtime.boot();
    }

    // Navigation & global drawers/modals
    let active_view = RwSignal::new(ActiveView::Dashboard);
    let analytics_opened = RwSignal::new(false);
    let analytics_visible = Signal::derive(move || active_view.get() == ActiveView::Analytics);
    let right_drawer_open = RwSignal::new(true);
    let right_drawer_mode = RwSignal::new(RightDrawerMode::Activity);
    let inspected_unit_id = RwSignal::new(None::<String>);
    let watcher_popover_open = RwSignal::new(false);
    let settings_open = RwSignal::new(false);
    let dev_tools_open = RwSignal::new(false);
    let settings_button = NodeRef::<leptos::html::Button>::new();
    let close_settings_button = NodeRef::<leptos::html::Button>::new();
    let close_settings = move || {
        settings_open.set(false);
        let trigger = settings_button.get_untracked();
        request_animation_frame(move || {
            if let Some(trigger) = trigger {
                let _ = trigger.focus();
            }
        });
    };
    Effect::new(move |_| {
        if settings_open.get()
            && let Some(button) = close_settings_button.get()
        {
            request_animation_frame(move || {
                let _ = button.focus();
            });
        }
    });

    // User preferences
    let steam_override = RwSignal::new(String::new());
    let auto_watch = RwSignal::new(true);
    let default_flipped = RwSignal::new(false);
    let preferred_player = RwSignal::new(String::new());
    let streamer_mode = RwSignal::new(
        local_storage()
            .and_then(|storage| storage.get_item(STREAMER_MODE_KEY).ok().flatten())
            .as_deref()
            == Some("true"),
    );
    let player_names = PlayerNames::new(streamer_mode.read_only().into());

    // Loaded snapshots cache (key -> (modified_unix, Arc<MatchSnapshot>)) + active match
    let snapshots = RwSignal::new(BTreeMap::<String, (Option<u64>, Arc<MatchSnapshot>)>::new());
    let loaded_snapshots = Memo::new(move |_| {
        snapshots.with(|map| map.values().map(|(_, s)| Arc::clone(s)).collect::<Vec<_>>())
    });
    let active_key = RwSignal::new(None::<String>);
    let load_error = RwSignal::new(None::<String>);
    let load_seq = RwSignal::new(0u64);

    let library_ready = RwSignal::new(false);
    if !is_desktop {
        spawn_local(async move {
            let previous = local_storage().and_then(|s| s.get_item(LAST_REPLAY).ok().flatten());
            match library::load().await {
                Ok(files) => {
                    let mut restored = BTreeMap::new();
                    for file in files {
                        if let Ok((key, snap)) = library::read(&file).await {
                            restored.insert(
                                key,
                                (Some((file.last_modified() / 1000.) as u64), Arc::new(snap)),
                            );
                        }
                    }
                    if active_key.get_untracked().is_none()
                        && let Some(key) = previous.filter(|k| restored.contains_key(k))
                    {
                        active_key.set(Some(key));
                    }
                    snapshots.update(|map| map.append(&mut restored));
                }
                Err(_) => load_error.set(Some(STORAGE_ERROR.into())),
            }
            library_ready.set(true);
        });
        Effect::new(move |_| {
            if let Some(key) = active_key.get().filter(|k| k.starts_with("imported-"))
                && let Some(storage) = local_storage()
            {
                let _ = storage.set_item(LAST_REPLAY, &key);
            }
        });
    }

    let file_input = NodeRef::<leptos::html::Input>::new();

    // Hydrate discovered desktop replays in the background, pruning deleted files
    // and reloading any file whose modified_unix changed.
    let hydrated_generation = RwSignal::new(None);
    if is_desktop {
        Effect::new(move |_| {
            let generation = runtime.replay_list_generation.get();
            if generation == 0 {
                return;
            }
            let discovered: Vec<(String, Option<u64>)> = runtime.replays.with_untracked(|files| {
                files
                    .iter()
                    .map(|f| (f.path.clone(), f.modified_unix))
                    .collect()
            });
            let live_paths: BTreeMap<&str, Option<u64>> =
                discovered.iter().map(|(p, ts)| (p.as_str(), *ts)).collect();
            snapshots.update(|map| {
                map.retain(|k, (cached_ts, _)| {
                    if k == DEMO_KEY || k.starts_with("imported-") {
                        return true;
                    }
                    live_paths
                        .get(k.as_str())
                        .is_some_and(|disk_ts| disk_ts == cached_ts)
                });
            });
            spawn_local(async move {
                let mut batch: Vec<(String, Option<u64>, Arc<MatchSnapshot>)> = Vec::new();
                let mut first_error: Option<String> = None;
                for (path, mtime) in discovered {
                    if runtime.replay_list_generation.get_untracked() != generation {
                        return;
                    }
                    let already_fresh = snapshots.with_untracked(|m| {
                        m.get(&path)
                            .is_some_and(|(cached_ts, _)| *cached_ts == mtime)
                    });
                    if already_fresh {
                        continue;
                    }
                    match desktop::DesktopRuntime::load_replay_path(&path).await {
                        Ok(snap) => {
                            if runtime.replay_list_generation.get_untracked() != generation {
                                return;
                            }
                            batch.push((path, mtime, Arc::new(snap)));
                            if batch.len() >= 16 {
                                let to_insert = std::mem::take(&mut batch);
                                snapshots.update(|m| {
                                    for (p, ts, s) in to_insert {
                                        m.insert(p, (ts, s));
                                    }
                                });
                            }
                        }
                        Err(msg) => {
                            if runtime.replay_list_generation.get_untracked() != generation {
                                return;
                            }
                            if first_error.is_none() {
                                first_error = Some(msg);
                            }
                        }
                    }
                }
                if !batch.is_empty() && runtime.replay_list_generation.get_untracked() == generation
                {
                    snapshots.update(|m| {
                        for (p, ts, s) in batch {
                            m.insert(p, (ts, s));
                        }
                    });
                }
                if runtime.replay_list_generation.get_untracked() == generation {
                    if let Some(msg) = first_error {
                        load_error.set(Some(msg));
                    }
                    hydrated_generation.set(Some(generation));
                }
            });
        });
    }

    // Auto-detect local player name from majority of replays when Settings field is blank.
    let effective_player = Memo::new(move |_| {
        let manual = preferred_player.get();
        if !manual.trim().is_empty() {
            return manual;
        }
        snapshots.with(|map| {
            let from_snapshots = map.iter().filter_map(|(key, (_, snap))| {
                let [first, second, ..] = snap.meta.players.as_slice() else {
                    return None;
                };
                (key != DEMO_KEY).then_some((first.name.as_str(), second.name.as_str()))
            });
            let from_filenames = if is_desktop {
                runtime.replays.with(|files| {
                    files
                        .iter()
                        .filter(|file| !map.contains_key(&file.path))
                        .map(|file| parse_players_from_filename(&file.file_name))
                        .collect::<Vec<_>>()
                })
            } else {
                Vec::new()
            };
            let from_filenames = from_filenames
                .iter()
                .map(|(first, second)| (first.as_str(), second.as_str()));
            infer_local_player_name(from_snapshots.chain(from_filenames)).unwrap_or_default()
        })
    });

    // Unified list of MatchSummaryVMs combining desktop replay entries and loaded snapshots.
    let matches = Memo::new(move |_| {
        let now = now_unix_secs();
        let pref = effective_player.get();
        snapshots.with(|loaded| {
            runtime.ratings.with(|ratings| {
                let mut out = Vec::with_capacity(loaded.len());
                let mut seen = std::collections::BTreeSet::new();

                if is_desktop {
                    runtime.replays.with(|files| {
                        for f in files {
                            seen.insert(f.path.clone());
                            if let Some((_, snap)) = loaded.get(&f.path) {
                                if ratings.is_empty() {
                                    out.push(MatchSummaryVM::from_snapshot(
                                        f.path.clone(),
                                        snap,
                                        f.modified_unix,
                                        now,
                                        &pref,
                                    ));
                                } else {
                                    let mut rated = snap.as_ref().clone();
                                    apply_match_ratings(&mut rated, ratings);
                                    out.push(MatchSummaryVM::from_snapshot(
                                        f.path.clone(),
                                        &rated,
                                        f.modified_unix,
                                        now,
                                        &pref,
                                    ));
                                }
                            } else {
                                out.push(MatchSummaryVM::from_file_entry(
                                    f.path.clone(),
                                    &f.file_name,
                                    f.modified_unix,
                                    now,
                                    &pref,
                                ));
                            }
                        }
                    });
                }

                for (key, (mtime, snap)) in loaded.iter().rev() {
                    if !seen.contains(key) {
                        if ratings.is_empty() {
                            out.push(MatchSummaryVM::from_snapshot(
                                key.clone(),
                                snap,
                                *mtime,
                                now,
                                &pref,
                            ));
                        } else {
                            let mut rated = snap.as_ref().clone();
                            apply_match_ratings(&mut rated, ratings);
                            out.push(MatchSummaryVM::from_snapshot(
                                key.clone(),
                                &rated,
                                *mtime,
                                now,
                                &pref,
                            ));
                        }
                    }
                }
                for summary in &mut out {
                    summary.player_name = player_names.display(&summary.player_name);
                    summary.opponent_name = player_names.display(&summary.opponent_name);
                }
                out
            })
        })
    });

    let cached_kpis =
        local_storage().and_then(|storage| storage.get_item(DASHBOARD_KPIS_KEY).ok().flatten());
    let dashboard_kpis = RwSignal::new(
        decode_dashboard_kpis(cached_kpis.as_deref())
            .unwrap_or_else(|| compute_dashboard_kpis(&[])),
    );
    Effect::new(move |_| {
        if is_desktop && hydrated_generation.get() != Some(runtime.replay_list_generation.get()) {
            return;
        }
        let fresh = matches.with(|list| {
            // Keep cached KPIs until the browser library is available.
            (is_desktop || library_ready.get() || !list.is_empty())
                .then(|| compute_dashboard_kpis(list))
        });
        if let Some(fresh) = fresh
            && dashboard_kpis.with_untracked(|current| *current != fresh)
        {
            if let Ok(json) = serde_json::to_string(&fresh) {
                if let Some(storage) = local_storage() {
                    let _ = storage.set_item(DASHBOARD_KPIS_KEY, &json);
                }
                if is_desktop {
                    spawn_local(async move {
                        let _ = desktop::DesktopRuntime::kv_set("dashboard_kpis", &json).await;
                    });
                }
            }
            dashboard_kpis.set(fresh);
        }
    });

    let active_snapshot = Memo::new(move |_| {
        let key = active_key.get()?;
        let mut snapshot = snapshots.with(|map| map.get(&key).map(|(_, s)| s.as_ref().clone()))?;
        runtime
            .ratings
            .with(|ratings| apply_match_ratings(&mut snapshot, ratings));
        Some(snapshot)
    });

    let breadcrumb_opponent = Memo::new(move |_| {
        let snap = active_snapshot.get()?;
        let pref = effective_player.get();
        let own_idx = resolve_own_player_index(&snap, &pref);
        let opp = tb_ui::viewmodel::format_opponent_label(&snap, own_idx, |name| {
            player_names.display(name)
        });
        Some(opp)
    });

    let open_match_impl = move |key: String, navigate: bool| {
        load_error.set(None);
        load_seq.update(|s| *s += 1);
        let seq = load_seq.get_untracked();
        if snapshots.with_untracked(|m| m.contains_key(&key)) {
            active_key.set(Some(key));
            if navigate {
                active_view.set(ActiveView::Match);
            }
            return;
        }
        if !is_desktop {
            return;
        }
        let mtime = runtime.replays.with_untracked(|files| {
            files
                .iter()
                .find(|f| f.path == key)
                .and_then(|f| f.modified_unix)
        });
        spawn_local(async move {
            let res = desktop::DesktopRuntime::load_replay_path(&key).await;
            if load_seq.get_untracked() != seq {
                return;
            }
            match res {
                Ok(snap) => {
                    snapshots.update(|m| {
                        m.insert(key.clone(), (mtime, Arc::new(snap)));
                    });
                    active_key.set(Some(key));
                    if navigate {
                        active_view.set(ActiveView::Match);
                    }
                }
                Err(msg) => load_error.set(Some(msg)),
            }
        });
    };
    let open_match = Callback::new(move |key: String| open_match_impl(key, true));
    // Pick a hydrated duel once the library is ready. Never override an explicit selection.
    Effect::new(move |_| {
        if active_view.get() != ActiveView::Simulator {
            return;
        }
        if is_desktop {
            if hydrated_generation.get() != Some(runtime.replay_list_generation.get()) {
                return;
            }
        } else if !library_ready.get() {
            return;
        }
        let selected = active_key.get();
        let fallback = snapshots.with(|map| {
            if selected.as_ref().is_some_and(|key| map.contains_key(key)) {
                return selected.clone();
            }
            map.iter()
                .filter(|(_, (_, snap))| snap.meta.players.len() == 2 && !snap.rounds.is_empty())
                .max_by_key(|(_, (mtime, _))| *mtime)
                .map(|(key, _)| key.clone())
        });
        if fallback != selected {
            active_key.set(fallback);
        }
    });
    let load_for_simulator = Callback::new(move |key: String| open_match_impl(key, false));
    let run_detailed_fight = is_desktop.then(|| {
        Callback::new(move |req: DetailedFightRequest| {
            let path = active_key.get_untracked().filter(|key| {
                runtime
                    .replays
                    .with_untracked(|files| files.iter().any(|f| f.path == *key))
            });
            spawn_local(async move {
                let result = desktop::DesktopRuntime::detailed_fight(
                    path,
                    &req.round,
                    &req.blue_id,
                    &req.red_id,
                    req.map_id,
                )
                .await;
                let _ = req.on_complete.try_run(result);
            });
        })
    });
    let run_live_detailed_fight = is_desktop.then(|| {
        Callback::new(move |req: DetailedFightRequest| {
            spawn_local(async move {
                let result = desktop::DesktopRuntime::detailed_fight(
                    None,
                    &req.round,
                    &req.blue_id,
                    &req.red_id,
                    req.map_id,
                )
                .await;
                let _ = req.on_complete.try_run(result);
            });
        })
    });
    let coach_callbacks = is_desktop.then(|| CoachCallbacks {
        on_coach: Callback::new(move |req: CoachRequest| {
            spawn_local(async move {
                let result = desktop::DesktopRuntime::coach(&req.decision).await;
                let _ = req.on_complete.try_run(result);
            });
        }),
        on_cancel: Callback::new(move |()| {
            spawn_local(async move {
                let _ = desktop::DesktopRuntime::cancel_coach().await;
            });
        }),
    });

    let load_demo = Callback::new(move |()| {
        load_error.set(None);
        load_seq.update(|s| *s += 1);
        match parse_bytes(DEMO_BYTES, DEMO_NAME) {
            Ok(snap) => {
                snapshots.update(|m| {
                    m.insert(DEMO_KEY.to_owned(), (None, Arc::new(snap)));
                });
                active_key.set(Some(DEMO_KEY.to_owned()));
                active_view.set(ActiveView::Match);
            }
            Err(msg) => load_error.set(Some(msg)),
        }
    });

    let trigger_import = Callback::new(move |()| {
        watcher_popover_open.set(false);
        if let Some(input) = file_input.get() {
            input.click();
        }
    });

    let on_file_change = move |ev: leptos::ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&ev);
        let Some(file) = input.files().and_then(|files| files.get(0)) else {
            return;
        };
        input.set_value("");
        load_error.set(None);
        if file.size() > MAX_REPLAY_BYTES as f64 {
            load_error.set(Some(ReplayError::TooLarge.to_string()));
            return;
        }
        load_seq.update(|s| *s += 1);
        let seq = load_seq.get_untracked();
        let in_simulator = active_view.get_untracked() == ActiveView::Simulator;
        spawn_local(async move {
            let res = library::read(&file).await;
            if load_seq.get_untracked() != seq {
                return;
            }
            match res {
                Ok((key, snap)) => {
                    snapshots.update(|m| {
                        m.insert(
                            key.clone(),
                            (Some((file.last_modified() / 1000.) as u64), Arc::new(snap)),
                        );
                    });
                    active_key.set(Some(key.clone()));
                    if !in_simulator {
                        active_view.set(ActiveView::Match);
                    }
                    if !is_desktop && library::save(&key, &file).await.is_err() {
                        load_error.set(Some(STORAGE_ERROR.into()));
                    }
                }
                Err(msg) => load_error.set(Some(msg)),
            }
        });
    };

    let on_inspect_unit_global = Callback::new(move |unit_id: String| {
        inspected_unit_id.set(Some(unit_id));
        if active_view.get_untracked() == ActiveView::Match {
            right_drawer_mode.set(RightDrawerMode::Units);
            right_drawer_open.set(true);
        } else {
            load_seq.update(|s| *s += 1);
            active_view.set(ActiveView::Armory);
        }
    });

    let live_pulse = Memo::new(move |_| {
        is_desktop
            && runtime.watching.get()
            && runtime.live_session.with(|session| {
                matches!(
                    session.phase,
                    LivePhase::Starting | LivePhase::Deploying | LivePhase::Fighting
                )
            })
    });
    let last_match_equipped = Signal::derive(move || {
        let from_live = runtime.live_session.with(|session| {
            let Some(local) = session.players.iter().find(|player| player.is_local) else {
                return BTreeMap::new();
            };
            local
                .equipped_techs
                .iter()
                .map(|(uid, tids)| {
                    (
                        uid.to_string(),
                        tids.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    )
                })
                .collect::<BTreeMap<String, Vec<String>>>()
        });
        if !from_live.is_empty() {
            return from_live;
        }
        // Fallback when no live Player.log loadout is active: infer recently used techs
        // per unit from the player's loaded replays (most recent first, up to 4 per unit).
        let pref = effective_player.get();
        snapshots.with(|map| {
            let mut entries: Vec<(Option<u64>, &MatchSnapshot)> = map
                .values()
                .map(|(ts, snap)| (*ts, snap.as_ref()))
                .collect();
            entries.sort_by_key(|a| std::cmp::Reverse(a.0));
            let mut inferred: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (_, snap) in entries {
                let own_idx = resolve_own_player_index(snap, &pref);
                let Some(own_player) = snap.meta.players.get(own_idx) else {
                    continue;
                };
                for round in snap.rounds.iter().rev() {
                    if let Some(state) = round.players.get(&own_player.id) {
                        for unit in &state.units {
                            let list = inferred.entry(unit.unit_id.clone()).or_default();
                            for tid in &unit.tech_ids {
                                if list.len() < 4 && !list.contains(tid) {
                                    list.push(tid.clone());
                                }
                            }
                        }
                    }
                }
            }
            inferred
        })
    });
    let empty_techs = Signal::derive(Vec::<String>::new);
    let loadout = RwSignal::new(load_hangar_loadout());
    if is_desktop {
        // Hydrate persisted SQLite state on Desktop so data survives dev/release rebuilds.
        spawn_local(async move {
            if let Ok(Some(json)) = desktop::DesktopRuntime::kv_get("hangar_loadout").await
                && let Ok(saved) = serde_json::from_str::<HangarLoadout>(&json)
                && !saved.is_empty()
            {
                loadout.set(saved);
            }
            if let Ok(Some(json)) = desktop::DesktopRuntime::kv_get("dashboard_kpis").await
                && let Some(saved) = decode_dashboard_kpis(Some(&json))
            {
                dashboard_kpis.set(saved);
            }
        });
    }
    let replay_matchups = Memo::new(move |_| {
        snapshots
            .with(|map| ReplayMatchupIndex::from_snapshots(map.values().map(|(_, s)| s.as_ref())))
    });
    let calculator = CounterCalculator::new(
        runtime.live_session.into(),
        live_pulse.into(),
        loadout.read_only(),
        replay_matchups,
    );
    let live_calculator = CounterCalculator::new_live(
        runtime.live_session.into(),
        runtime.watching.into(),
        loadout.read_only(),
        replay_matchups,
    );
    let peak_hp = reactor_hp_peaks(runtime.live_session.into());
    Effect::new(move |_| {
        loadout.with(|current| {
            save_hangar_loadout(current);
            if is_desktop && let Ok(json) = serde_json::to_string(current) {
                spawn_local(async move {
                    let _ = desktop::DesktopRuntime::kv_set("hangar_loadout", &json).await;
                });
            }
        });
    });

    let dashboard_library_state = Signal::derive(move || {
        if !is_desktop {
            return DashboardLibraryState::Ready;
        }
        match runtime.library_status.get() {
            desktop::LibraryStatus::Loading => DashboardLibraryState::Loading,
            desktop::LibraryStatus::Ready => DashboardLibraryState::Ready,
            desktop::LibraryStatus::Error(msg) => {
                DashboardLibraryState::Error(sanitize_error(&msg))
            }
        }
    });
    let on_dashboard_rescan = is_desktop.then(|| {
        Callback::new(move |()| {
            load_error.set(None);
            runtime.rescan(steam_override.get_untracked(), auto_watch.get_untracked());
        })
    });

    view! {
        <div class="app-shell">
            <input
                type="file"
                accept=".grbr,.xml"
                hidden=true
                node_ref=file_input
                on:change=on_file_change
            />

            // Slim 50px Top-Bar (3 zones: Left Nav + Breadcrumb, Center Whitespace, Right Utilities)
            <header class="topbar" inert=move || settings_open.get()>
                <div class="topbar-left">
                    <button
                        type="button"
                        class="brand-btn"
                        aria-label="Tactibellum Dashboard"
                        on:click=move |_| {
                            load_seq.update(|s| *s += 1);
                            active_view.set(ActiveView::Dashboard);
                        }
                    >
                        <svg class="brand-mark" width="22" height="22" viewBox="0 0 22 22" fill="currentColor" aria-hidden="true">
                            <path d="M2 7 7 2h7l-4 4H8L6 8v2l-4 4z M20 15l-5 5H8l4-4h2l2-2v-2l4-4z M11 7l4 4-4 4-4-4z" />
                        </svg>
                        <span class="brand-name">"TACTIBELLUM"</span>
                    </button>

                    <nav class="primary-nav" aria-label="Primary">
                        <button
                            type="button"
                            class="nav-tab"
                            aria-current=move || (active_view.get() == ActiveView::Dashboard).then_some("page")
                            on:click=move |_| {
                                load_seq.update(|s| *s += 1);
                                active_view.set(ActiveView::Dashboard);
                            }
                        >"Dashboard"</button>
                        <button
                            type="button"
                            class="nav-tab"
                            aria-current=move || (active_view.get() == ActiveView::Live).then_some("page")
                            on:click=move |_| {
                                load_seq.update(|s| *s += 1);
                                active_view.set(ActiveView::Live);
                            }
                        >
                            <span>"Live"</span>
                            {move || live_pulse.get().then(|| view! { <span class="live-dot" aria-hidden="true"></span> })}
                        </button>
                        {[
                            (ActiveView::Counter, "Counter"),
                            (ActiveView::Simulator, "Simulator"),
                            (ActiveView::Analytics, "Analytics"),
                            (ActiveView::Armory, "Armory"),
                        ]
                            .into_iter()
                            .map(|(target, label)| view! {
                                <button
                                    type="button"
                                    class="nav-tab"
                                    aria-current=move || (active_view.get() == target).then_some("page")
                                    on:click=move |_| {
                                        load_seq.update(|s| *s += 1);
                                        if target == ActiveView::Armory {
                                            inspected_unit_id.set(None);
                                        }
                                        active_view.set(target);
                                        if target == ActiveView::Analytics {
                                            analytics_opened.set(true);
                                        }
                                    }
                                >{label}</button>
                            }).collect_view()}
                        {move || active_key.get().map(|key| view! {
                            <button type="button" class="nav-tab"
                                aria-current=move || (active_view.get() == ActiveView::Match).then_some("page")
                                on:click=move |_| open_match.run(key.clone())>"Replay"</button>
                        })}
                    </nav>

                    {move || (active_view.get() == ActiveView::Match).then(|| {
                        let opp = breadcrumb_opponent.get().unwrap_or_else(|| "Match".to_owned());
                        view! {
                            <div class="topbar-breadcrumb" aria-label="Current match">
                                <span class="crumb-sep" aria-hidden="true">"/"</span>
                                <span class="crumb-label">{format!("vs. {opp}")}</span>
                            </div>
                        }
                    })}
                </div>

                <div class="topbar-center" aria-hidden="true" data-tauri-drag-region=is_desktop.then_some("")></div>

                <div class="topbar-right">
                    {if is_desktop {
                        view! {
                            <div class="popover-anchor">
                                <button
                                    type="button"
                                    class="watcher-pill"
                                    aria-expanded=move || watcher_popover_open.get().to_string()
                                    on:click=move |_| watcher_popover_open.update(|v| *v = !*v)
                                >
                                    <span
                                        class=move || if runtime.watching.get() { "status-dot is-ok" } else { "status-dot" }
                                        aria-hidden="true"
                                    ></span>
                                    <span>{move || if runtime.watching.get() { "Watcher Active" } else { "Watcher Paused" }}</span>
                                </button>
                                {move || watcher_popover_open.get().then(|| view! {
                                    <div class="watcher-popover" role="menu">
                                        <button
                                            type="button"
                                            class="popover-item"
                                            disabled=move || runtime.listeners_pending.get()
                                            on:click=move |_| {
                                                watcher_popover_open.set(false);
                                                runtime.rescan(
                                                    steam_override.get_untracked(),
                                                    auto_watch.get_untracked(),
                                                );
                                            }
                                        >"Rescan Replays"</button>
                                        <button
                                            type="button"
                                            class="popover-item"
                                            on:click=move |_| trigger_import.run(())
                                        >"Import Replay File"</button>
                                        <button
                                            type="button"
                                            class="popover-item"
                                            on:click=move |_| {
                                                watcher_popover_open.set(false);
                                                runtime.toggle_watching();
                                            }
                                        >{move || if runtime.watching.get() { "Pause Watcher" } else { "Resume Watcher" }}</button>
                                    </div>
                                })}
                            </div>
                        }.into_any()
                    } else {
                        view! {
                            <button
                                type="button"
                                class="utility-btn"
                                on:click=move |_| trigger_import.run(())
                            >"Import"</button>
                        }.into_any()
                    }}

                    {move || runtime.update_status.with(|status| {
                        status.as_ref().is_some_and(|status| matches!(status.state, desktop::UpdateState::Ready(_)))
                    }).then(|| view! {
                        <button
                            type="button"
                            class="utility-btn"
                            title="Update ready. Restart to use it"
                            on:click=move |_| runtime.restart_app()
                        >"Restart"</button>
                    })}
                    <button
                        type="button"
                        class="icon-btn"
                        title="Settings"
                        aria-label="Open Settings"
                        aria-expanded=move || settings_open.get().to_string()
                        node_ref=settings_button
                        on:click=move |_| {
                            settings_open.set(true);
                        }
                    ><Icon kind=IconKind::Settings /></button>
                    {is_desktop.then(|| view! {
                        <div class="window-controls" role="group" aria-label="Window controls">
                            <button type="button" aria-label="Minimize" title="Minimize"
                                on:click=move |_| spawn_local(async move {
                                    if let Err(message) = tauri_bridge::minimize_window().await {
                                        runtime.error.set(Some(message));
                                    }
                                })
                            ><Icon kind=IconKind::Minimize /></button>
                            <button type="button" aria-label="Maximize or restore" title="Maximize or restore"
                                on:click=move |_| spawn_local(async move {
                                    if let Err(message) = tauri_bridge::toggle_maximize_window().await {
                                        runtime.error.set(Some(message));
                                    }
                                })
                            ><Icon kind=IconKind::Maximize /></button>
                            <button type="button" class="window-close" aria-label="Close window" title="Close window"
                                on:click=move |_| spawn_local(async move {
                                    if let Err(message) = tauri_bridge::close_window().await {
                                        runtime.error.set(Some(message));
                                    }
                                })
                            ><Icon kind=IconKind::Close /></button>
                        </div>
                    })}
                </div>
            </header>

            // Persistent error banner if any error occurred
            {move || {
                let err = load_error
                    .get()
                    .or_else(|| if is_desktop { runtime.error.get() } else { None })
                    .or_else(|| if is_desktop { runtime.listen_error.get() } else { None });
                err.map(|msg| view! {
                    <div class="alert-bar" role="alert" inert=move || settings_open.get()>
                        <span>{sanitize_error(&msg)}</span>
                        <button
                            type="button"
                            class="alert-dismiss"
                            aria-label="Dismiss error"
                            on:click=move |_| {
                                load_error.set(None);
                                if is_desktop {
                                    runtime.error.set(None);
                                }
                            }
                        ><Icon kind=IconKind::Close /></button>
                    </div>
                })
            }}

            // Main Stage
            <main class="app-stage" inert=move || settings_open.get()>
                <Show when=move || analytics_opened.get()>
                    <AnalyticsView
                        matches=matches.into()
                        snapshots=loaded_snapshots.into()
                        visible=analytics_visible
                        on_inspect_unit=on_inspect_unit_global
                    />
                </Show>
                {move || match active_view.get() {
                    ActiveView::Dashboard => view! {
                        <DashboardView
                            matches=matches.into()
                            kpis=dashboard_kpis.read_only().into()
                            on_open_match=open_match
                            on_inspect_unit=on_inspect_unit_global
                            on_load_demo=load_demo
                            on_import_file=trigger_import
                            library_state=dashboard_library_state
                            on_rescan=on_dashboard_rescan
                        />
                    }.into_any(),
                    ActiveView::Match => match active_snapshot.get() {
                        Some(snap) => view! {
                            <ReplayWorkspace
                                snapshot=snap
                                matches=matches.into()
                                active_match_key=active_key.read_only().into()
                                preferred_player=effective_player.into()
                                player_names=player_names
                                default_flipped=default_flipped.read_only().into()
                                right_drawer_open=right_drawer_open
                                right_drawer_mode=right_drawer_mode
                                inspected_unit_id=inspected_unit_id
                                loadout=loadout
                                on_open_match=open_match
                            />
                        }.into_any(),
                        None => view! {
                            <div class="empty-state">
                                <p class="empty-title">"No match selected."</p>
                                <button
                                    type="button"
                                    class="btn-primary"
                                    on:click=move |_| active_view.set(ActiveView::Dashboard)
                                >"Back to Dashboard"</button>
                            </div>
                        }.into_any(),
                    },
                    ActiveView::Analytics => ().into_any(),
                    ActiveView::Armory => view! {
                        <section class="armory-stage" aria-labelledby="armory-heading">
                            <div class="armory-content">
                                <h1 id="armory-heading" class="section-heading">"Armory"</h1>
                                <UnitsPanel
                                    selected_unit_id=inspected_unit_id
                                    active_tech_ids=empty_techs
                                    loadout=loadout
                                    last_match_equipped=last_match_equipped
                                    snapshots=loaded_snapshots.into()
                                    preferred_player=effective_player.into()
                                />
                            </div>
                        </section>
                    }.into_any(),
                    ActiveView::Live => {
                        let on_record_prediction = is_desktop.then(|| {
                            Callback::new(|record: tb_domain::live::LivePredictionRecord| {
                                leptos::task::spawn_local(async move {
                                    #[derive(serde::Serialize)]
                                    struct Args {
                                        record: tb_domain::live::LivePredictionRecord,
                                    }
                                    let _ = tauri_bridge::invoke::<(), _>(
                                        "record_live_prediction",
                                        &Args { record },
                                    )
                                    .await;
                                });
                            })
                        });
                        view! {
                            <LiveView
                                session=runtime.live_session.into()
                                player_names=player_names
                                peak_hp=peak_hp
                                watching=runtime.watching.into()
                                is_desktop=is_desktop
                                calculator=live_calculator
                                on_coach=coach_callbacks
                                on_detailed_fight=run_live_detailed_fight
                                on_record_prediction=on_record_prediction
                            />
                        }
                        .into_any()
                    }
                    ActiveView::Counter => view! {
                        <CounterView calculator=calculator />
                    }.into_any(),
                    ActiveView::Simulator => view! {
                        <SimulatorView
                            snapshot=active_snapshot.into()
                            matches=matches.into()
                            active_key=active_key.read_only().into()
                            on_open_match=load_for_simulator
                            on_import=trigger_import
                            desktop=is_desktop
                            on_detailed_fight=run_detailed_fight
                            on_coach=coach_callbacks
                        />
                    }.into_any(),
                }}

            </main>

            // Settings Modal
            {move || settings_open.get().then(|| view! {
                <div class="modal-backdrop" on:click=move |_| close_settings()>
                    <div
                        class="settings-modal"
                        role="dialog"
                        aria-modal="true"
                        aria-labelledby="settings-title"
                        on:click=move |ev| ev.stop_propagation()
                        on:keydown=move |ev| {
                            if ev.key() == "Escape" {
                                close_settings();
                            }
                        }
                    >
                        <header class="modal-header">
                            <h2 id="settings-title" class="section-heading">"Settings"</h2>
                            <button
                                type="button"
                                class="icon-btn"
                                aria-label="Close Settings"
                                node_ref=close_settings_button
                                on:click=move |_| close_settings()
                            ><Icon kind=IconKind::Close /></button>
                        </header>
                        <div class="modal-body">
                            {is_desktop.then(|| view! {
                                <div class="setting-updates">
                                    <h3 class="section-heading">"App updates"</h3>
                                    <p class="setting-field">
                                        {move || runtime.update_status.with(|status| status.as_ref().map(|status| format!("Current version {}", status.version)))}
                                    </p>
                                    <p class="setting-field" role="status">
                                        {move || runtime.update_status.with(|status| status.as_ref().map(|status| status.state.message()))}
                                    </p>
                                    {move || runtime.update_status.with(|status| {
                                        status.as_ref().is_some_and(|status| matches!(status.state, desktop::UpdateState::Ready(_)))
                                    }).then(|| view! {
                                        <button type="button" class="btn-primary" on:click=move |_| runtime.restart_app()>
                                            "Restart now"
                                        </button>
                                    })}
                                    {move || runtime.update_status.with(|status| {
                                        status.as_ref().is_some_and(|status| status.state.can_retry())
                                    }).then(|| view! {
                                        <button type="button" class="btn-primary" on:click=move |_| runtime.retry_update()>
                                            "Check for updates"
                                        </button>
                                    })}
                                </div>
                            })}
                            <label class="setting-check">
                                <input
                                    type="checkbox"
                                    prop:checked=move || streamer_mode.get()
                                    on:change=move |ev| {
                                        let enabled = event_target_checked(&ev);
                                        streamer_mode.set(enabled);
                                        if let Some(storage) = local_storage() {
                                            let _ = storage.set_item(STREAMER_MODE_KEY, if enabled { "true" } else { "false" });
                                        }
                                    }
                                />
                                <span>"Streamer Mode"</span>
                            </label>

                            {move || (!streamer_mode.get()).then(|| view! {
                                <div class="setting-field">
                                    <label for="pref-player-name">"Your Player Name (for South orientation & Win/Loss)"</label>
                                    <input
                                        id="pref-player-name"
                                        type="text"
                                        placeholder="Auto-detect first player"
                                        prop:value=move || preferred_player.get()
                                        on:input=move |ev| preferred_player.set(event_target_value(&ev))
                                    />
                                </div>
                            })}

                            <label class="setting-check">
                                <input
                                    type="checkbox"
                                    prop:checked=move || default_flipped.get()
                                    on:change=move |ev| default_flipped.set(event_target_checked(&ev))
                                />
                                <span>"Invert default board orientation"</span>
                            </label>

                            {is_desktop.then(|| view! {
                                <div class="setting-group">
                                    <label class="setting-check">
                                        <input
                                            type="checkbox"
                                            prop:checked=move || auto_watch.get()
                                            on:change=move |ev| auto_watch.set(event_target_checked(&ev))
                                        />
                                        <span>"Auto-watch local Steam replay folder"</span>
                                    </label>
                                    <div class="setting-field">
                                        <label for="steam-path-override">"Game Data Folder (optional override)"</label>
                                        <input
                                            id="steam-path-override"
                                            type="text"
                                            placeholder="Detected automatically"
                                            prop:value=move || steam_override.get()
                                            on:input=move |ev| steam_override.set(event_target_value(&ev))
                                        />
                                    </div>
                                    <button
                                        type="button"
                                        class="btn-primary"
                                        disabled=move || runtime.listeners_pending.get()
                                        on:click=move |_| {
                                            runtime.rescan(
                                                steam_override.get_untracked(),
                                                auto_watch.get_untracked(),
                                            );
                                            close_settings();
                                        }
                                    >"Save & Rescan"</button>
                                </div>
                            })}

                            <div class="setting-dev">
                                <button
                                    type="button"
                                    class="accordion-toggle"
                                    aria-expanded=move || dev_tools_open.get().to_string()
                                    on:click=move |_| dev_tools_open.update(|v| *v = !*v)
                                >
                                    <span class="section-heading">"Diagnostics"</span>
                                    <span class="mono">{move || if dev_tools_open.get() { "−" } else { "+" }}</span>
                                </button>
                                {move || dev_tools_open.get().then(|| view! {
                                    <div class="dev-body mono">
                                        <p>{format!("Runtime: {}", if is_desktop { "Desktop (Tauri)" } else { "Browser (WASM)" })}</p>
                                        <p>{format!("Catalog: {}", PatchData::bundled().version)}</p>
                                        {is_desktop.then(|| view! {
                                            <p>{move || runtime.install.get().map_or_else(
                                                || "Install: Not detected".to_owned(),
                                                |i| format!("Install: {} ({})", i.source, i.data_dir),
                                            )}</p>
                                        })}
                                    </div>
                                })}
                            </div>
                        </div>
                    </div>
                </div>
            })}
        </div>
    }
}

const DASHBOARD_KPIS_KEY: &str = "tactibellum.dashboard_kpis.v1";

fn decode_dashboard_kpis(json: Option<&str>) -> Option<DashboardKpisVM> {
    json.and_then(|json| serde_json::from_str(json).ok())
}

const HANGAR_LOADOUT_KEY: &str = "tactibellum.hangar_loadout.v1";
const STREAMER_MODE_KEY: &str = "tactibellum.streamer_mode.v1";

fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

/// Read the saved Hangar Loadout; missing or unreadable storage yields an empty loadout.
fn load_hangar_loadout() -> HangarLoadout {
    local_storage()
        .and_then(|s| s.get_item(HANGAR_LOADOUT_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

/// Persist the Hangar Loadout; storage errors are ignored.
fn save_hangar_loadout(loadout: &HangarLoadout) {
    if let (Some(storage), Ok(json)) = (local_storage(), serde_json::to_string(loadout)) {
        let _ = storage.set_item(HANGAR_LOADOUT_KEY, &json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_kpi_cache_round_trips_and_rejects_invalid_entries() {
        let mut kpis = compute_dashboard_kpis(&[]);
        kpis.total_replays = 3;
        kpis.current_ranked_mmr = Some(1500);
        kpis.recent_form = vec![tb_ui::viewmodel::MatchOutcome::Win];

        let json = serde_json::to_string(&kpis).unwrap();
        assert_eq!(decode_dashboard_kpis(Some(&json)), Some(kpis));
        assert_eq!(decode_dashboard_kpis(Some("{broken")), None);
        assert_eq!(decode_dashboard_kpis(Some("{}")), None);
        assert_eq!(decode_dashboard_kpis(None), None);
    }

    #[test]
    fn sanitize_error_hides_private_paths_and_classifies_library_failures() {
        let cases = [
            (
                "Local database is temporarily locked: /home/alice/db",
                "database is busy",
            ),
            (
                "discover_installs failed for /home/alice/.steam/steam/steamapps",
                "install folder",
            ),
            (
                "list_replays: read_dir C:\\Users\\alice\\AppData\\LocalLow\\Replays failed",
                "scan the local replay folder",
            ),
            (
                "Permission denied: /home/alice/Mechabellum/Replays",
                "Permission denied",
            ),
            ("Timed out while scanning /home/alice/replays", "Timed out"),
            (
                "failed to parse /home/alice/match.grbr: invalid xml",
                "valid Mechabellum replay",
            ),
        ];

        for (raw, expected_fragment) in cases {
            let sanitized = sanitize_error(raw);
            assert!(
                sanitized.contains(expected_fragment),
                "expected `{expected_fragment}` in `{sanitized}`"
            );
            assert!(
                !sanitized.contains("alice")
                    && !sanitized.contains("/home/")
                    && !sanitized.contains("C:\\Users\\"),
                "private path leaked in `{sanitized}`"
            );
        }
    }
}
