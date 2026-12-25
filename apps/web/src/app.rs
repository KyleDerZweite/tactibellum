//! Application root: wires state, desktop runtime and surfaces together.

use std::collections::BTreeMap;
use std::sync::Arc;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use leptos::task::spawn_local;
use tb_analysis::live_calc::ReplayMatchupIndex;
use tb_domain::live::LivePhase;
use tb_grbr::{MAX_REPLAY_BYTES, ReplayError};
use tb_ui::analytics::AnalyticsView;
use tb_ui::board_export::{BoardExportCallbacks, BoardExportRequest};
use tb_ui::coach::{CoachCallbacks, CoachRequest};
use tb_ui::counter::{CounterCalculator, CounterView};
use tb_ui::dashboard::{DashboardLibraryState, DashboardView};
use tb_ui::live::{DetailedFightRequest, LiveView, reactor_hp_peaks};
use tb_ui::loadout_checklist::{KeepOnTopRequest, LoadoutChecklist};
use tb_ui::loadout_compare::GameLoadout;
use tb_ui::player_names::PlayerNames;
use tb_ui::telemetry_settings::ContributionPrompt;
use tb_ui::units::UnitsPanel;
use tb_ui::viewmodel::{HangarLoadout, compute_dashboard_kpis, format_matchup_title};
use tb_ui::{EmptyState, Icon, IconKind, ReplayWorkspace, RightDrawerMode, tr};

use crate::desktop::{DesktopRuntime, LibraryStatus};
use crate::errors::{STORAGE_ERROR, sanitize_error};
use crate::navigation::{ActiveView, Navigation, take_shared_loadout};
use crate::replay_store::{DEMO_KEY, ReplayStore};
use crate::settings::{Preferences, SettingsModal};
use crate::storage::{
    DASHBOARD_KPIS_KEY, decode_dashboard_kpis, load_hangar_loadout, local_storage,
    save_hangar_loadout,
};
use crate::topbar::Topbar;
use crate::{library, tauri_bridge};

const DEMO_NAME: &str = "match-clean-2409.grbr";
const DEMO_BYTES: &[u8] = include_bytes!("../../../fixtures/replays/2409/match-clean-2409.grbr");

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn App() -> impl IntoView {
    let is_desktop = tauri_bridge::is_tauri();
    let runtime = DesktopRuntime::new();
    if is_desktop {
        runtime.boot();
    }

    // Navigation & global drawers/modals
    let store = ReplayStore::new();
    let ReplayStore {
        snapshots,
        active_key,
        load_error,
        load_seq,
        library_ready,
        hydrated_generation,
    } = store;
    let navigation = Navigation::new(load_seq);
    let Navigation {
        active_view,
        analytics_opened,
        inspected_unit_id,
        ..
    } = navigation;
    let analytics_visible = Signal::derive(move || active_view.get() == ActiveView::Analytics);
    // Below the drawer breakpoint in replay.css the drawer covers the board, so start closed.
    let drawer_overlays_board = web_sys::window()
        .and_then(|window| window.match_media("(max-width: 900px)").ok().flatten())
        .is_some_and(|query| query.matches());
    let right_drawer_open = RwSignal::new(!drawer_overlays_board);
    let right_drawer_mode = RwSignal::new(RightDrawerMode::Activity);
    let settings_open = RwSignal::new(false);
    let settings_button = NodeRef::<leptos::html::Button>::new();

    let preferences = Preferences::load();
    let player_names = PlayerNames::new(preferences.streamer_mode.read_only().into());

    let loaded_snapshots = Memo::new(move |_| {
        snapshots.with(|map| map.values().map(|(_, s)| Arc::clone(s)).collect::<Vec<_>>())
    });
    let file_input = NodeRef::<leptos::html::Input>::new();

    if is_desktop {
        store.hydrate_desktop_library(runtime);
    } else {
        store.restore_browser_library();
    }
    let effective_player =
        store.effective_player(runtime, is_desktop, preferences.preferred_player);
    let matches = store.match_summaries(runtime, is_desktop, effective_player, player_names);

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
                        let _ = DesktopRuntime::kv_set("dashboard_kpis", &json).await;
                    });
                }
            }
            dashboard_kpis.set(fresh);
        }
    });

    let active_snapshot = store.active_snapshot(runtime);

    let breadcrumb_match = Memo::new(move |_| {
        preferences.language.track();
        let snap = active_snapshot.get()?;
        let pref = effective_player.get();
        Some(format_matchup_title(&snap, &pref, |name| {
            player_names.display(name)
        }))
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
            let res = DesktopRuntime::load_replay_path(&key).await;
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
    let run_live_detailed_fight = is_desktop.then(|| {
        Callback::new(move |req: DetailedFightRequest| {
            spawn_local(async move {
                let result = DesktopRuntime::detailed_fight(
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
                let result = DesktopRuntime::coach(&req.decision).await;
                let _ = req.on_complete.try_run(result);
            });
        }),
        on_cancel: Callback::new(move |()| {
            spawn_local(async move {
                let _ = DesktopRuntime::cancel_coach().await;
            });
        }),
    });

    let export_callbacks = is_desktop.then(|| BoardExportCallbacks {
        on_export: Callback::new(move |req: BoardExportRequest| {
            let folder = req
                .to_game
                .then(|| runtime.install.get_untracked()?.replays_dir)
                .flatten();
            spawn_local(async move {
                let result = DesktopRuntime::export_board(&req.board, folder).await;
                let _ = req.on_complete.try_run(result);
            });
        }),
        has_game_folder: Signal::derive(move || {
            runtime
                .install
                .with(|install| install.as_ref().is_some_and(|i| i.replays_dir.is_some()))
        }),
    });

    let load_demo = Callback::new(move |()| {
        load_error.set(None);
        load_seq.update(|s| *s += 1);
        match library::parse(DEMO_BYTES, DEMO_NAME) {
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
                    active_view.set(ActiveView::Match);
                    if !is_desktop && library::save(&key, &file).await.is_err() {
                        load_error.set(Some(STORAGE_ERROR.into()));
                    }
                }
                Err(msg) => load_error.set(Some(msg)),
            }
        });
    };

    let on_inspect_unit_global = Callback::new(move |unit_id: String| {
        if active_view.get_untracked() == ActiveView::Match {
            inspected_unit_id.set(Some(unit_id));
            right_drawer_mode.set(RightDrawerMode::Units);
            right_drawer_open.set(true);
        } else {
            navigation.inspect_in_armory(unit_id);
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
    let last_match_equipped = Memo::new(move |_| {
        if is_desktop {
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
        }
        // Fallback when no live Player.log loadout is active.
        store.recently_used_techs(effective_player)
    });
    let empty_techs = Signal::derive(Vec::<String>::new);
    let loadout = RwSignal::new(load_hangar_loadout());
    if is_desktop {
        // Hydrate persisted SQLite state on Desktop so data survives dev/release rebuilds.
        spawn_local(async move {
            if let Ok(Some(json)) = DesktopRuntime::kv_get("hangar_loadout").await
                && let Ok(saved) = serde_json::from_str::<HangarLoadout>(&json)
                && !saved.is_empty()
            {
                loadout.set(saved);
            }
            if let Ok(Some(json)) = DesktopRuntime::kv_get("dashboard_kpis").await
                && let Some(saved) = decode_dashboard_kpis(Some(&json))
            {
                dashboard_kpis.set(saved);
            }
        });
    }
    let checklist = is_desktop.then(|| {
        LoadoutChecklist::new(
            loadout.read_only(),
            runtime.live_session.into(),
            runtime.watching.into(),
            Callback::new(move |req: KeepOnTopRequest| {
                spawn_local(async move {
                    let is_on = tauri_bridge::set_always_on_top(req.on).await;
                    let _ = req.on_complete.try_run(is_on.unwrap_or(false));
                });
            }),
        )
    });
    let shared_loadout = RwSignal::new(String::new());
    if !is_desktop {
        let open_shared_link = move || {
            if let Some(text) = take_shared_loadout() {
                shared_loadout.set(text);
                navigation.open(ActiveView::Armory);
            }
        };
        open_shared_link();
        // A link pasted into the address bar of the open app does not reload the page.
        window_event_listener(leptos::ev::hashchange, move |_| open_shared_link());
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
    let live_calculator = is_desktop.then(|| {
        CounterCalculator::new_live(
            runtime.live_session.into(),
            runtime.watching.into(),
            loadout.read_only(),
            replay_matchups,
        )
    });
    let game_hangar = Memo::new(move |_| runtime.live_session.with(|s| s.hangar.clone()));
    let game_loadout = is_desktop.then(|| GameLoadout {
        hangar: game_hangar.into(),
        watching: runtime.watching.into(),
    });
    let peak_hp = is_desktop.then(|| reactor_hp_peaks(runtime.live_session.into()));
    Effect::new(move |_| {
        loadout.with(|current| {
            save_hangar_loadout(current);
            if is_desktop && let Ok(json) = serde_json::to_string(current) {
                spawn_local(async move {
                    let _ = DesktopRuntime::kv_set("hangar_loadout", &json).await;
                });
            }
        });
    });

    let dashboard_library_state = Signal::derive(move || {
        if !is_desktop {
            return DashboardLibraryState::Ready;
        }
        match runtime.library_status.get() {
            LibraryStatus::Loading => DashboardLibraryState::Loading,
            LibraryStatus::Ready => DashboardLibraryState::Ready,
            LibraryStatus::Error(msg) => DashboardLibraryState::Error(sanitize_error(&msg)),
        }
    });
    let on_dashboard_rescan = is_desktop.then(|| {
        Callback::new(move |()| {
            load_error.set(None);
            runtime.rescan(
                preferences.steam_override.get_untracked(),
                preferences.auto_watch.get_untracked(),
            );
        })
    });

    // Built again when the language changes. The state above stays.
    move || {
        preferences.language.track();
        view! {
            <div class="app-shell">
                <input
                    type="file"
                    accept=".grbr,.xml"
                    hidden=true
                    node_ref=file_input
                    on:change=on_file_change
                />

                <Topbar
                    runtime=runtime
                    is_desktop=is_desktop
                    navigation=navigation
                    preferences=preferences
                    live_pulse=live_pulse
                    breadcrumb_match=breadcrumb_match
                    settings_open=settings_open
                    settings_button=settings_button
                    on_import=trigger_import
                />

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
                                aria-label=tr!("Dismiss error")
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

                {is_desktop.then(|| view! {
                    <ContributionPrompt
                        status=runtime.contribution.read_only().into()
                        on_answer=Callback::new(move |enabled| runtime.set_contribution_consent(enabled))
                        inert=Signal::derive(move || settings_open.get())
                    />
                })}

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
                                    on_coach=coach_callbacks
                                    on_export=export_callbacks
                                    snapshot=snap
                                    matches=matches.into()
                                    active_match_key=active_key.read_only().into()
                                    preferred_player=effective_player.into()
                                    player_names=player_names
                                    default_flipped=preferences.default_flipped.read_only().into()
                                    right_drawer_open=right_drawer_open
                                    right_drawer_mode=right_drawer_mode
                                    inspected_unit_id=inspected_unit_id
                                    loadout=loadout
                                    on_open_match=open_match
                                />
                            }.into_any(),
                            None => view! {
                                <EmptyState title=tr!("No match selected.")>
                                    <button
                                        type="button"
                                        class="btn-primary"
                                        on:click=move |_| active_view.set(ActiveView::Dashboard)
                                    >{tr!("Back to Dashboard")}</button>
                                </EmptyState>
                            }.into_any(),
                        },
                        ActiveView::Analytics => ().into_any(),
                        ActiveView::Armory => view! {
                            <section class="armory-stage" aria-labelledby="armory-heading">
                                <div class="armory-content">
                                    <h1 id="armory-heading" class="section-heading">{tr!("Armory")}</h1>
                                    <UnitsPanel
                                        selected_unit_id=inspected_unit_id
                                        active_tech_ids=empty_techs
                                        loadout=loadout
                                        last_match_equipped=last_match_equipped.into()
                                        snapshots=loaded_snapshots.into()
                                        preferred_player=effective_player.into()
                                        game=game_loadout
                                        checklist=checklist
                                        shared_loadout=shared_loadout
                                    />
                                </div>
                            </section>
                        }.into_any(),
                        ActiveView::Live => {
                            if let (Some(live_calculator), Some(peak_hp)) = (live_calculator, peak_hp) {
                                view! {
                                    <LiveView
                                        session=runtime.live_session.into()
                                        player_names=player_names
                                        peak_hp=peak_hp
                                        watching=runtime.watching.into()
                                        is_desktop=is_desktop
                                        calculator=live_calculator
                                        on_detailed_fight=run_live_detailed_fight
                                    />
                                }
                                .into_any()
                            } else {
                                ().into_any()
                            }
                        }
                        ActiveView::Counter => view! {
                            <CounterView calculator=calculator />
                        }.into_any(),
                    }}

                </main>

                <SettingsModal
                    runtime=runtime
                    is_desktop=is_desktop
                    preferences=preferences
                    open=settings_open
                    trigger=settings_button
                />
            </div>
        }
    }
}
