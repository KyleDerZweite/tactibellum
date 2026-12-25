//! User preferences and the settings dialog.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use tb_domain::PatchData;
use tb_ui::i18n::{Language, set_language, translate};
use tb_ui::telemetry_settings::TelemetrySettings;
use tb_ui::{Icon, IconKind, tr};
use wasm_bindgen::JsCast;

use crate::desktop::{DesktopRuntime, UpdateChannel, UpdateState};
use crate::storage::{LANGUAGE_KEY, STREAMER_MODE_KEY, local_storage};

#[derive(Clone, Copy)]
pub(crate) struct Preferences {
    pub steam_override: RwSignal<String>,
    pub auto_watch: RwSignal<bool>,
    pub default_flipped: RwSignal<bool>,
    pub preferred_player: RwSignal<String>,
    pub streamer_mode: RwSignal<bool>,
    /// `None` follows the system.
    pub language_choice: RwSignal<Option<Language>>,
    /// The language on screen. Set after the lookup has switched, so tracking it is enough.
    pub language: RwSignal<Language>,
    /// Changing the language rebuilds the open dialog, which drops the keyboard focus.
    focus_language: StoredValue<bool>,
}

fn system_language() -> Language {
    web_sys::window()
        .and_then(|window| window.navigator().language())
        .and_then(|tag| Language::from_tag(&tag))
        .unwrap_or_default()
}

fn apply_language(language: Language) {
    set_language(language);
    if let Some(root) = document().document_element() {
        let _ = root.set_attribute("lang", language.code());
    }
}

impl Preferences {
    pub(crate) fn load() -> Self {
        let language_choice = local_storage()
            .and_then(|storage| storage.get_item(LANGUAGE_KEY).ok().flatten())
            .and_then(|code| Language::from_tag(&code));
        let language = language_choice.unwrap_or_else(system_language);
        apply_language(language);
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
            language_choice: RwSignal::new(language_choice),
            language: RwSignal::new(language),
            focus_language: StoredValue::new(false),
        }
    }

    fn choose_language(self, choice: Option<Language>) {
        if let Some(storage) = local_storage() {
            let _ = match choice {
                Some(language) => storage.set_item(LANGUAGE_KEY, language.code()),
                None => storage.remove_item(LANGUAGE_KEY),
            };
        }
        self.language_choice.set(choice);
        let language = choice.unwrap_or_else(system_language);
        if self.language.get_untracked() != language {
            apply_language(language);
            self.focus_language.set_value(true);
            self.language.set(language);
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
            <legend>{tr!("Update channel")}</legend>
            {option(UpdateChannel::Stable, tr!("Stable"), tr!("Tested releases."))}
            {option(UpdateChannel::Nightly, tr!("Nightly"), tr!("Newest changes first. Can break."))}
            {move || (channel.get() == Some(UpdateChannel::Stable)
                && runtime.update_status.with(|status| {
                    status.as_ref().is_some_and(|status| status.version.contains("-nightly."))
                })).then(|| view! {
                    <p class="panel-muted small">{tr!("You stay on this nightly build until a newer stable release is available.")}</p>
                })}
        </fieldset>
    }
}

fn language_input_id(choice: Option<Language>) -> String {
    format!("language-{}", choice.map_or("system", Language::code))
}

#[component]
fn LanguageSetting(preferences: Preferences) -> impl IntoView {
    let choices = [None, Some(Language::English), Some(Language::German)];
    view! {
        <fieldset class="setting-channel">
            <legend>{tr!("Language")}</legend>
            {choices.map(|choice| view! {
                <label class="setting-check">
                    <input
                        type="radio"
                        name="language"
                        id=language_input_id(choice)
                        prop:checked=move || preferences.language_choice.get() == choice
                        on:change=move |_| preferences.choose_language(choice)
                    />
                    <span lang=choice.map(Language::code)>
                        {choice.map_or_else(|| tr!("System language"), Language::name)}
                    </span>
                </label>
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
        ..
    } = preferences;
    let dev_tools_open = RwSignal::new(false);
    // A memo keeps the channel options mounted, and focused, while the status changes.
    let updates_available = Memo::new(move |_| {
        runtime.update_status.with(|status| {
            status
                .as_ref()
                .is_some_and(|status| !matches!(status.state, UpdateState::Unavailable))
        })
    });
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
                let language_changed = preferences.focus_language.get_value();
                preferences.focus_language.set_value(false);
                request_animation_frame(move || {
                    let choice = preferences.language_choice.get_untracked();
                    let input = language_changed
                        .then(|| document().get_element_by_id(&language_input_id(choice)))
                        .flatten()
                        .and_then(|input| input.dyn_into::<web_sys::HtmlElement>().ok());
                    let _ = input.map_or_else(|| button.focus(), |input| input.focus());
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
                        <h2 id="settings-title" class="section-heading">{tr!("Settings")}</h2>
                        <button
                            type="button"
                            class="icon-btn"
                            aria-label=tr!("Close Settings")
                            node_ref=close_settings_button
                            on:click=move |_| close_settings()
                        ><Icon kind=IconKind::Close /></button>
                    </header>
                    <div class="modal-body">
                        {is_desktop.then(|| view! {
                            <div class="setting-updates">
                                <h3 class="section-heading">{tr!("App updates")}</h3>
                                <p class="setting-field">
                                    {move || runtime.update_status.with(|status| status.as_ref().map(|status| tr!("Current version {}", &status.version)))}
                                </p>
                                <p class="setting-field" role="status">
                                    {move || runtime.update_status.with(|status| status.as_ref().map(|status| status.state.message()))}
                                </p>
                                {move || updates_available.get().then(|| view! { <ChannelSetting runtime=runtime /> })}
                                {move || runtime.update_status.with(|status| {
                                    status.as_ref().is_some_and(|status| matches!(status.state, UpdateState::Ready(_)))
                                }).then(|| view! {
                                    <button type="button" class="btn-primary" on:click=move |_| runtime.restart_app()>
                                        {tr!("Restart now")}
                                    </button>
                                })}
                                {move || runtime.update_status.with(|status| {
                                    status.as_ref().is_some_and(|status| status.state.can_retry())
                                }).then(|| view! {
                                    <button type="button" class="btn-primary" on:click=move |_| runtime.retry_update()>
                                        {tr!("Check for updates")}
                                    </button>
                                })}
                            </div>
                        })}
                        <LanguageSetting preferences=preferences />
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
                            <span>{tr!("Streamer Mode")}</span>
                        </label>

                        {move || (!streamer_mode.get()).then(|| view! {
                            <div class="setting-field">
                                <label for="pref-player-name">{tr!("Your Player Name (for South orientation & Win/Loss)")}</label>
                                <input
                                    id="pref-player-name"
                                    type="text"
                                    placeholder=tr!("Auto-detect first player")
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
                            <span>{tr!("Invert default board orientation")}</span>
                        </label>

                        {is_desktop.then(|| view! {
                            <div class="setting-group">
                                <label class="setting-check">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || auto_watch.get()
                                        on:change=move |ev| auto_watch.set(event_target_checked(&ev))
                                    />
                                    <span>{tr!("Auto-watch local Steam replay folder")}</span>
                                </label>
                                <div class="setting-field">
                                    <label for="steam-path-override">{tr!("Game Data Folder (optional override)")}</label>
                                    <input
                                        id="steam-path-override"
                                        type="text"
                                        placeholder=tr!("Detected automatically")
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
                                >{tr!("Save & Rescan")}</button>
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
                                <span class="section-heading">{tr!("Diagnostics")}</span>
                                <span class="mono">{move || if dev_tools_open.get() { "−" } else { "+" }}</span>
                            </button>
                            {move || dev_tools_open.get().then(|| view! {
                                <div class="dev-body mono">
                                    <p>{if is_desktop { tr!("Runtime: Desktop (Tauri)") } else { tr!("Runtime: Browser (WASM)") }}</p>
                                    <p>{tr!("Catalog: {}", &PatchData::bundled().version)}</p>
                                    {is_desktop.then(|| view! {
                                        <p>{move || runtime.install.get().map_or_else(
                                            || tr!("Install: Not detected").to_owned(),
                                            |i| tr!("Install: {} ({})", translate(&i.source), &i.data_dir),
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
