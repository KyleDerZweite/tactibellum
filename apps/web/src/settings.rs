//! User preferences and the settings dialog.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_domain::PatchData;
use tb_ui::telemetry_settings::TelemetrySettings;
use tb_ui::{Icon, IconKind};

use crate::desktop::{DesktopRuntime, UpdateChannel, UpdateState};
use crate::storage::{STREAMER_MODE_KEY, local_storage};

#[derive(Clone, Copy)]
pub(crate) struct Preferences {
    pub steam_override: RwSignal<String>,
    pub auto_watch: RwSignal<bool>,
    pub default_flipped: RwSignal<bool>,
    pub preferred_player: RwSignal<String>,
    pub streamer_mode: RwSignal<bool>,
}

impl Preferences {
    pub(crate) fn load() -> Self {
        Self {
            steam_override: RwSignal::new(String::new()),
            auto_watch: RwSignal::new(true),
            default_flipped: RwSignal::new(false),
            preferred_player: RwSignal::new(String::new()),
            streamer_mode: RwSignal::new(
                local_storage()
                    .and_then(|storage| storage.get_item(STREAMER_MODE_KEY).ok().flatten())
                    .as_deref()
                    == Some("true"),
            ),
        }
    }
}

#[component]
fn ChannelSetting(runtime: DesktopRuntime) -> impl IntoView {
    let channel = Memo::new(move |_| {
        runtime
            .update_status
            .with(|status| status.as_ref().map(|status| status.channel))
    });
    let busy = Memo::new(move |_| {
        runtime.update_status.with(|status| {
            !status
                .as_ref()
                .is_some_and(|status| status.state.can_retry())
        })
    });
    let inputs = [(); 2].map(|()| NodeRef::<leptos::html::Input>::new());
    let input = move |value| inputs[usize::from(value == UpdateChannel::Nightly)];
    // Switching disables both options until the check ends, which drops the keyboard focus.
    let switched = StoredValue::new(false);
    Effect::new(move |_| {
        if !busy.get() && switched.get_value() {
            switched.set_value(false);
            request_animation_frame(move || {
                let selected = channel.get_untracked().map(input);
                if let Some(selected) = selected.and_then(|input| input.get_untracked()) {
                    let _ = selected.focus();
                }
            });
        }
    });
    let option = move |value: UpdateChannel, label: &'static str, hint: &'static str| {
        view! {
            <label class="setting-check">
                <input
                    type="radio"
                    name="update-channel"
                    node_ref=input(value)
                    prop:checked=move || channel.get() == Some(value)
                    prop:disabled=busy
                    on:change=move |_| {
                        switched.set_value(true);
                        runtime.set_update_channel(value);
                    }
                />
                <span>{label}" "<span class="panel-muted small">{hint}</span></span>
            </label>
        }
    };
    view! {
        <fieldset class="setting-channel">
            <legend>"Update channel"</legend>
            {option(UpdateChannel::Stable, "Stable", "Tested releases.")}
            {option(UpdateChannel::Nightly, "Nightly", "Newest changes first. Can break.")}
            {move || (channel.get() == Some(UpdateChannel::Stable)
                && runtime.update_status.with(|status| {
                    status.as_ref().is_some_and(|status| status.version.contains("-nightly."))
                })).then(|| view! {
                    <p class="panel-muted small">"You stay on this nightly build until a newer stable release is available."</p>
                })}
        </fieldset>
    }
}

/// `trigger` is the button that opened the dialog; it gets the focus back on close.
#[component]
#[expect(
    unreachable_pub,
    reason = "leptos #[component] expands to pub; pub(crate) is the intended visibility"
)]
pub(crate) fn SettingsModal(
    runtime: DesktopRuntime,
    is_desktop: bool,
    preferences: Preferences,
    open: RwSignal<bool>,
    trigger: NodeRef<leptos::html::Button>,
) -> impl IntoView {
    let Preferences {
        steam_override,
        auto_watch,
        default_flipped,
        preferred_player,
        streamer_mode,
    } = preferences;
    let dev_tools_open = RwSignal::new(false);
    let close_settings_button = NodeRef::<leptos::html::Button>::new();
    let close_settings = move || {
        open.set(false);
        let trigger = trigger.get_untracked();
        request_animation_frame(move || {
            if let Some(trigger) = trigger {
                let _ = trigger.focus();
            }
        });
    };
    // On the window, because a control that disappears leaves the focus outside the dialog.
    let escape = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && open.get_untracked() {
            close_settings();
        }
    });
    on_cleanup(move || escape.remove());
    Effect::new(move |_| {
        if open.get() {
            if is_desktop {
                runtime.refresh_telemetry();
            }
            if let Some(button) = close_settings_button.get() {
                request_animation_frame(move || {
                    let _ = button.focus();
                });
            }
        }
    });

    view! {
        {move || open.get().then(|| view! {
            <div class="modal-backdrop" on:click=move |_| close_settings()>
                <div
                    class="settings-modal"
                    role="dialog"
                    aria-modal="true"
                    aria-labelledby="settings-title"
                    on:click=move |ev| ev.stop_propagation()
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
                                    status.as_ref().is_some_and(|status| !matches!(status.state, UpdateState::Unavailable))
                                }).then(|| view! { <ChannelSetting runtime=runtime /> })}
                                {move || runtime.update_status.with(|status| {
                                    status.as_ref().is_some_and(|status| matches!(status.state, UpdateState::Ready(_)))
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

                        {is_desktop.then(|| view! {
                            <TelemetrySettings
                                enabled=runtime.telemetry_opt_in.read_only().into()
                                contributed_matches=runtime.telemetry_contributed_matches.read_only().into()
                                on_toggle=Callback::new(move |enabled| runtime.set_telemetry_opt_in(enabled))
                            />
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
    }
}
