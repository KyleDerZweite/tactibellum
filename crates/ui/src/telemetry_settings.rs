//! Match sharing in the desktop client: the settings toggle and the one-time question.

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use serde::Deserialize;

/// Whether the user agreed to share existing and new matches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    #[default]
    Off,
    On,
    /// Sharing was turned on before anything could be sent. Nothing is sent until the user
    /// confirms it.
    Ask,
}

impl Consent {
    #[must_use]
    pub fn from_answer(share: bool) -> Self {
        if share { Self::On } else { Self::Off }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncStatus {
    Syncing,
    UpToDate,
    Incomplete,
    Offline,
    Unavailable,
}

impl SyncStatus {
    fn text(self) -> &'static str {
        match self {
            Self::Syncing => tr!("Sharing your matches…"),
            Self::UpToDate => tr!("No matches are waiting to be shared."),
            Self::Incomplete => {
                tr!("Some matches could not be shared yet. Tactibellum will try again later.")
            }
            Self::Offline => {
                tr!("The server is not available. Tactibellum will try again later.")
            }
            Self::Unavailable => tr!(
                "The server does not accept matches from this version right now. Nothing was sent."
            ),
        }
    }
}

/// The payload of `desktop://contribution-status`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct ContributionStatus {
    pub consent: Consent,
    pub contributed_matches: u64,
    pub sync: Option<SyncStatus>,
}

use crate::tr;

#[component]
pub fn TelemetrySettings(
    status: Signal<ContributionStatus>,
    on_answer: Callback<bool>,
) -> impl IntoView {
    let shares = Memo::new(move |_| status.get().consent == Consent::On);
    view! {
        <div class="setting-group telemetry-settings">
            <label class="setting-check">
                <input
                    type="checkbox"
                    aria-describedby="match-sharing-hint"
                    prop:checked=move || shares.get()
                    on:change=move |ev| on_answer.run(event_target_checked(&ev))
                />
                <span>{tr!("Share pseudonymized matches to improve meta stats and models")}</span>
            </label>
            <p id="match-sharing-hint" class="setting-hint">
                {tr!("Uploads your existing and new matches to the Tactibellum server. Player names and account IDs are removed first.")}
            </p>
            {move || shares.get().then(|| view! {
                <p class="setting-hint">
                    {move || tr!("Matches shared: {}", status.get().contributed_matches)}
                </p>
                <p class="setting-hint" role="status">
                    {move || status.get().sync.map(SyncStatus::text)}
                </p>
            })}
        </div>
    }
}

/// Asks once whether an earlier opt-in still holds, now that matches are really sent.
#[component]
pub fn ContributionPrompt(
    status: Signal<ContributionStatus>,
    on_answer: Callback<bool>,
    inert: Signal<bool>,
) -> impl IntoView {
    let asks = Memo::new(move |_| status.get().consent == Consent::Ask);
    move || {
        asks.get().then(|| {
            view! {
                <section
                    class="consent-bar"
                    aria-label=tr!("Match sharing")
                    inert=move || inert.get()
                >
                    <p>
                        {tr!("You turned on match sharing before Tactibellum could send anything. Do you still want to share your existing and new matches, without player names?")}
                    </p>
                    <div class="consent-actions">
                        <button
                            type="button"
                            class="btn-secondary"
                            on:click=move |_| on_answer.run(false)
                        >{tr!("Don't share")}</button>
                        <button
                            type="button"
                            class="btn-secondary"
                            on:click=move |_| on_answer.run(true)
                        >{tr!("Share matches")}</button>
                    </div>
                </section>
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reads_the_event_of_the_desktop_app() {
        let status: ContributionStatus = serde_json::from_str(
            r#"{"consent":"ask","contributed_matches":3,"sync":"up_to_date"}"#,
        )
        .unwrap();
        assert_eq!(
            status,
            ContributionStatus {
                consent: Consent::Ask,
                contributed_matches: 3,
                sync: Some(SyncStatus::UpToDate),
            }
        );
        let off: ContributionStatus =
            serde_json::from_str(r#"{"consent":"off","contributed_matches":0,"sync":null}"#)
                .unwrap();
        assert_eq!(off, ContributionStatus::default());
    }
}
