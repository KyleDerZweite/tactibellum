//! Opt-in anonymous telemetry toggle for the desktop settings modal.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;

use crate::tr;

#[component]
pub fn TelemetrySettings(
    enabled: Signal<bool>,
    contributed_matches: Signal<u64>,
    on_toggle: Callback<bool>,
) -> impl IntoView {
    view! {
        <div class="setting-group telemetry-settings">
            <label class="setting-check">
                <input
                    type="checkbox"
                    prop:checked=move || enabled.get()
                    on:change=move |ev| on_toggle.run(event_target_checked(&ev))
                />
                <span>{tr!("Share anonymized matches to improve meta stats and models")}</span>
            </label>
            <p class="setting-hint">
                {tr!("Sends anonymized match data only, without player names.")}
            </p>
            {move || enabled.get().then(|| view! {
                <p class="setting-field" role="status">
                    {tr!("Matches shared: {}", contributed_matches.get())}
                </p>
            })}
        </div>
    }
}
