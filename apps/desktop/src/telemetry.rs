//! Opt-in upload of anonymized matches to the Tactibellum cloud.
//!
//! No network call leaves the process without the user's consent. Failed uploads are
//! retried on the next sync, which runs on app start and when the replay library changes.

mod config;
mod ledger;
mod manifest;
#[cfg(test)]
mod test_support;
mod worker;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::AppStoreState;
use ledger::UploadLedger;
use worker::SyncOutcome;

/// The user's answer to sharing existing and new matches.
const CONSENT_KEY: &str = "contribution_consent";

/// The toggle of versions that had no server to send to. Its value is not a consent to
/// uploads, but it tells whom to ask.
const LEGACY_OPT_IN_KEY: &str = "telemetry_opt_in";

const STATUS_EVENT: &str = "desktop://contribution-status";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Consent {
    Off,
    On,
    /// Sharing was turned on before anything could be sent, so the user has to confirm it.
    Ask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SyncStatus {
    Syncing,
    UpToDate,
    Incomplete,
    Offline,
    Unavailable,
}

impl SyncStatus {
    /// `None` after a sync that stopped because the user turned sharing off.
    fn after(outcome: SyncOutcome) -> Option<Self> {
        match outcome {
            SyncOutcome::Idle | SyncOutcome::Synced => Some(Self::UpToDate),
            SyncOutcome::Incomplete => Some(Self::Incomplete),
            SyncOutcome::Offline => Some(Self::Offline),
            SyncOutcome::Disabled => Some(Self::Unavailable),
            SyncOutcome::SkippedOptIn => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ContributionDto {
    consent: Consent,
    contributed_matches: u64,
    sync: Option<SyncStatus>,
}

#[derive(Default)]
pub(crate) struct TelemetryState {
    scan_root: Mutex<Option<PathBuf>>,
    status: Mutex<Option<SyncStatus>>,
    /// Counts withdrawals. A running sync stops when it changes.
    withdrawals: AtomicU64,
    sync: tauri::async_runtime::Mutex<()>,
}

impl fmt::Debug for TelemetryState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelemetryState").finish_non_exhaustive()
    }
}

fn parse_bool(raw: Option<&str>) -> Option<bool> {
    serde_json::from_str(raw?).ok()
}

fn resolve_consent(answer: Option<&str>, legacy_opt_in: Option<&str>) -> Consent {
    match (parse_bool(answer), parse_bool(legacy_opt_in)) {
        (Some(true), _) => Consent::On,
        (None, Some(true)) => Consent::Ask,
        _ => Consent::Off,
    }
}

fn decode_stored_url(raw: &str) -> String {
    serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_owned())
}

fn load_consent(app: &AppHandle) -> Result<Consent, String> {
    app.state::<AppStoreState>().with_store(|store| {
        let read = |key| store.get_kv(key).map_err(|error| error.sanitized_message());
        Ok(resolve_consent(
            read(CONSENT_KEY)?.as_deref(),
            read(LEGACY_OPT_IN_KEY)?.as_deref(),
        ))
    })
}

fn load_base_url(app: &AppHandle) -> String {
    let env = std::env::var(config::CLOUD_BASE_URL_ENV).ok();
    let stored = app
        .state::<AppStoreState>()
        .with_store(|store| {
            store
                .get_kv(config::CLOUD_BASE_URL_KEY)
                .map_err(|error| error.sanitized_message())
        })
        .unwrap_or(None);
    config::resolve_base_url(
        env.as_deref(),
        stored.as_deref().map(decode_stored_url).as_deref(),
    )
}

fn default_scan_root() -> Option<PathBuf> {
    tb_ingest::discover_from_env(None)
        .into_iter()
        .next()
        .map(|paths| paths.replay_scan_root().to_path_buf())
}

pub(crate) fn setup(app: &AppHandle) {
    trigger_sync(app.clone());
}

/// Remember the active replay folder and schedule a background sync.
pub(crate) fn notify_replays(app: &AppHandle, scan_root: &Path) {
    let state = app.state::<TelemetryState>();
    *state
        .scan_root
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(scan_root.to_path_buf());
    trigger_sync(app.clone());
}

fn trigger_sync(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        run_sync(app).await;
    });
}

/// Apply `change` to the sync status and send the whole status to the window. The lock spans
/// both, so the window receives the events in the order of the changes.
fn publish(app: &AppHandle, change: impl FnOnce(&mut Option<SyncStatus>)) -> Result<(), String> {
    let state = app.state::<TelemetryState>();
    let mut status = state
        .status
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    change(&mut status);
    let contributed_matches = tb_ingest::platform::data_root().map_or(0, |root| {
        UploadLedger::load(&UploadLedger::path(&root)).contributed_matches
    });
    let contribution = ContributionDto {
        consent: load_consent(app)?,
        contributed_matches,
        sync: *status,
    };
    app.emit(STATUS_EVENT, contribution)
        .map_err(|_| tb_domain::msg!("The sharing status could not be updated.").to_owned())
}

/// Like [`publish`] for a background sync, which has nobody to report an error to.
fn publish_sync(app: &AppHandle, sync: Option<SyncStatus>) {
    let _ = publish(app, |status| *status = sync);
}

async fn run_sync(app: AppHandle) {
    let state = app.state::<TelemetryState>();
    let _guard = state.sync.lock().await;
    // Read before the stored consent, so a withdrawal in between is noticed.
    let withdrawals = state.withdrawals.load(Ordering::Acquire);
    let worker_app = app.clone();
    let settings = tauri::async_runtime::spawn_blocking(move || {
        (load_consent(&worker_app), load_base_url(&worker_app))
    })
    .await;
    let Ok((Ok(Consent::On), base_url)) = settings else {
        return;
    };
    let Some(data_root) = tb_ingest::platform::data_root() else {
        return;
    };
    let scan_root = state
        .scan_root
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
        .or_else(default_scan_root);
    let Some(scan_root) = scan_root else {
        return;
    };
    let Some(client) = worker::build_client() else {
        return;
    };
    publish_sync(&app, Some(SyncStatus::Syncing));
    let outcome = worker::sync(&client, &base_url, &data_root, &scan_root, || {
        state.withdrawals.load(Ordering::Acquire) == withdrawals
    })
    .await;
    publish_sync(&app, SyncStatus::after(outcome));
}

/// Send the current status as an event. All later changes arrive the same way.
#[tauri::command]
pub(crate) async fn request_contribution_status(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || publish(&app, |_| {}))
        .await
        .map_err(|_| tb_domain::msg!("Local storage worker failed. Please try again.").to_owned())?
}

/// Store the user's answer. Turning sharing off stops a running sync before its next request.
#[tauri::command]
pub(crate) async fn set_contribution_consent(enabled: bool, app: AppHandle) -> Result<(), String> {
    let store_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        store_app.state::<AppStoreState>().with_store(|store| {
            store
                .set_kv(CONSENT_KEY, if enabled { "true" } else { "false" })
                .map_err(|error| error.sanitized_message())
        })?;
        if !enabled {
            store_app
                .state::<TelemetryState>()
                .withdrawals
                .fetch_add(1, Ordering::AcqRel);
        }
        publish(&store_app, |status| {
            if !enabled {
                *status = None;
            }
        })
    })
    .await
    .map_err(|_| "Local storage worker failed. Please try again.".to_owned())??;
    if enabled {
        trigger_sync(app);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_answer_counts_as_consent() {
        assert_eq!(resolve_consent(None, None), Consent::Off);
        assert_eq!(resolve_consent(None, Some("false")), Consent::Off);
        assert_eq!(resolve_consent(None, Some("true")), Consent::Ask);
        assert_eq!(resolve_consent(Some("true"), Some("true")), Consent::On);
        assert_eq!(resolve_consent(Some("true"), None), Consent::On);
        assert_eq!(resolve_consent(Some("false"), Some("true")), Consent::Off);
        assert_eq!(resolve_consent(Some("broken"), None), Consent::Off);
    }

    #[test]
    fn contribution_status_uses_the_names_the_client_reads() {
        let dto = ContributionDto {
            consent: Consent::Ask,
            contributed_matches: 3,
            sync: SyncStatus::after(SyncOutcome::Synced),
        };
        assert_eq!(
            serde_json::to_value(dto).unwrap(),
            serde_json::json!({"consent": "ask", "contributed_matches": 3, "sync": "up_to_date"})
        );
        assert_eq!(SyncStatus::after(SyncOutcome::SkippedOptIn), None);
    }
}
