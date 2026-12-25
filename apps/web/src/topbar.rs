//! Top bar: navigation, replay watcher, window controls and the settings button.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use leptos::task::spawn_local;
use tb_ui::{Icon, IconKind, tr};

use crate::desktop::{DesktopRuntime, UpdateState};
use crate::navigation::{ActiveView, Navigation};
use crate::settings::Preferences;
use crate::tauri_bridge;

#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn Topbar(
    runtime: DesktopRuntime,
    is_desktop: bool,
    navigation: Navigation,
    preferences: Preferences,
    live_pulse: Memo<bool>,
    breadcrumb_match: Memo<Option<String>>,
    settings_open: RwSignal<bool>,
    settings_button: NodeRef<leptos::html::Button>,
    on_import: Callback<()>,
) -> impl IntoView {
    let watcher_popover_open = RwSignal::new(false);
    let trigger_import = move || {
        watcher_popover_open.set(false);
        on_import.run(());
    };

    view! {
        <header class="topbar" inert=move || settings_open.get()>
            <div class="topbar-left">
                <button
                    type="button"
                    class="brand-btn"
                    aria-label=tr!("Tactibellum Dashboard")
                    on:click=move |_| navigation.open(ActiveView::Dashboard)
                >
                    <img class="brand-mark" src="art/icon.png" width="22" height="22" alt="" />
                    <span class="brand-name">"TACTIBELLUM"</span>
                </button>

                <nav class="primary-nav" aria-label=tr!("Primary")>
                    <button
                        type="button"
                        class="nav-tab"
                        aria-current=move || (navigation.active_view.get() == ActiveView::Dashboard).then_some("page")
                        on:click=move |_| navigation.open(ActiveView::Dashboard)
                    >{tr!("Dashboard")}</button>
                    {is_desktop.then(|| view! {
                        <button
                            type="button"
                            class="nav-tab"
                            aria-current=move || (navigation.active_view.get() == ActiveView::Live).then_some("page")
                            on:click=move |_| navigation.open(ActiveView::Live)
                        >
                            <span>{tr!("Live")}</span>
                            {move || live_pulse.get().then(|| view! { <span class="live-dot" aria-hidden="true"></span> })}
                        </button>
                    })}
                    {[
                        (ActiveView::Counter, tr!("Counter")),
                        (ActiveView::Analytics, tr!("Analytics")),
                        (ActiveView::Armory, tr!("Armory")),
                    ]
                        .into_iter()
                        .map(|(target, label)| view! {
                            <button
                                type="button"
                                class="nav-tab"
                                aria-current=move || (navigation.active_view.get() == target).then_some("page")
                                on:click=move |_| navigation.open(target)
                            >{label}</button>
                        }).collect_view()}
                </nav>

                {move || (navigation.active_view.get() == ActiveView::Match).then(|| {
                    let label = breadcrumb_match.get().unwrap_or_else(|| tr!("Match").to_owned());
                    view! {
                        <div class="topbar-breadcrumb" aria-label=tr!("Current match")>
                            <span class="crumb-sep" aria-hidden="true">"/"</span>
                            <span class="crumb-label">{label}</span>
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
                                <span>{move || if runtime.watching.get() { tr!("Watcher Active") } else { tr!("Watcher Paused") }}</span>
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
                                                preferences.steam_override.get_untracked(),
                                                preferences.auto_watch.get_untracked(),
                                            );
                                        }
                                    >{tr!("Rescan Replays")}</button>
                                    <button
                                        type="button"
                                        class="popover-item"
                                        on:click=move |_| trigger_import()
                                    >{tr!("Import Replay File")}</button>
                                    <button
                                        type="button"
                                        class="popover-item"
                                        on:click=move |_| {
                                            watcher_popover_open.set(false);
                                            runtime.toggle_watching();
                                        }
                                    >{move || if runtime.watching.get() { tr!("Pause Watcher") } else { tr!("Resume Watcher") }}</button>
                                </div>
                            })}
                        </div>
                    }.into_any()
                } else {
                    view! {
                        <button
                            type="button"
                            class="utility-btn"
                            on:click=move |_| trigger_import()
                        >{tr!("Import")}</button>
                    }.into_any()
                }}

                {move || runtime.update_status.with(|status| {
                    status.as_ref().is_some_and(|status| matches!(status.state, UpdateState::Ready(_)))
                }).then(|| view! {
                    <button
                        type="button"
                        class="utility-btn"
                        title=tr!("Update ready. Restart to use it")
                        on:click=move |_| runtime.restart_app()
                    >{tr!("Restart")}</button>
                })}
                {(!is_desktop).then(|| view! {
                    <a
                        class="utility-btn"
                        href="https://tactibellum.de/"
                        title=tr!("Back to tactibellum.de")
                    >"tactibellum.de"</a>
                })}
                <button
                    type="button"
                    class="icon-btn"
                    title=tr!("Settings")
                    aria-label=tr!("Open Settings")
                    aria-expanded=move || settings_open.get().to_string()
                    node_ref=settings_button
                    on:click=move |_| {
                        settings_open.set(true);
                    }
                ><Icon kind=IconKind::Settings /></button>
                {is_desktop.then(|| view! {
                    <div class="window-controls" role="group" aria-label=tr!("Window controls")>
                        <button type="button" aria-label=tr!("Minimize") title=tr!("Minimize")
                            on:click=move |_| spawn_local(async move {
                                if let Err(message) = tauri_bridge::minimize_window().await {
                                    runtime.error.set(Some(message));
                                }
                            })
                        ><Icon kind=IconKind::Minimize /></button>
                        <button type="button" aria-label=tr!("Maximize or restore") title=tr!("Maximize or restore")
                            on:click=move |_| spawn_local(async move {
                                if let Err(message) = tauri_bridge::toggle_maximize_window().await {
                                    runtime.error.set(Some(message));
                                }
                            })
                        ><Icon kind=IconKind::Maximize /></button>
                        <button type="button" class="window-close" aria-label=tr!("Close window") title=tr!("Close window")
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
    }
}
