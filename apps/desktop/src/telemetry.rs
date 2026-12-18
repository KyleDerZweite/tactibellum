//! Fire-and-forget cloud manifest sync and opt-in anonymous telemetry.
//!
//! No network call leaves the process unless the persisted opt-in toggle is
//! enabled. Upload failures are silent and retried on the next app start.

mod config;
mod ledger;
mod manifest;
#[cfg(test)]
mod test_support;
mod worker;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tauri::{AppHandle, Manager};

use crate::commands::AppStoreState;
use ledger::UploadLedger;

pub(crate) const OPT_IN_KEY: &str = "telemetry_opt_in";

pub(crate) struct TelemetryState {
    scan_root: Mutex<Option<PathBuf>>,
    lock: tauri::async_runtime::Mutex<()>,
}

impl fmt::Debug for TelemetryState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelemetryState").finish_non_exhaustive()
    }
}

impl Default for TelemetryState {
    fn default() -> Self {
        Self {
            scan_root: Mutex::new(None),
            lock: tauri::async_runtime::Mutex::new(()),
        }
    }
}

fn parse_opt_in(raw: &str) -> bool {
    serde_json::from_str::<bool>(raw).unwrap_or(false)
}

fn decode_stored_url(raw: &str) -> String {
    serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_owned())
}

fn load_settings(app: &AppHandle) -> (bool, Option<String>) {
    let env_url = std::env::var(config::CLOUD_BASE_URL_ENV).ok();
    let state = app.state::<AppStoreState>();
    let (opt_in_value, url_value) = state
        .with_store(|store| {
            let opt_in = store
                .get_kv(OPT_IN_KEY)
                .map_err(|error| error.sanitized_message())?;
            let url = store
                .get_kv(config::CLOUD_BASE_URL_KEY)
                .map_err(|error| error.sanitized_message())?;
            Ok((opt_in, url))
        })
        .unwrap_or((None, None));
    let opt_in = opt_in_value.as_deref().map(parse_opt_in).unwrap_or(false);
    let stored = url_value.as_deref().map(decode_stored_url);
    (
        opt_in,
        config::resolve_base_url(env_url.as_deref(), stored.as_deref()),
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

pub(crate) fn trigger_sync(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        run_sync(app).await;
    });
}

async fn run_sync(app: AppHandle) {
    let state = app.state::<TelemetryState>();
    let _guard = state.lock.lock().await;
    let worker_app = app.clone();
    let settings = tauri::async_runtime::spawn_blocking(move || load_settings(&worker_app)).await;
    let (opt_in, base_url) = match settings {
        Ok(settings) => settings,
        Err(_) => return,
    };
    if !opt_in {
        return;
    }
    let Some(base_url) = base_url else {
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
    let _ = worker::sync_if_enabled(&client, &base_url, &data_root, &scan_root, true).await;
}

#[tauri::command]
pub(crate) async fn get_telemetry_opt_in(app: AppHandle) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppStoreState>();
        state
            .with_store(|store| {
                store
                    .get_kv(OPT_IN_KEY)
                    .map_err(|error| error.sanitized_message())
            })
            .map(|raw| raw.as_deref().map(parse_opt_in).unwrap_or(false))
    })
    .await
    .map_err(|_| "Local storage worker failed. Please try again.".to_owned())?
}

#[tauri::command]
pub(crate) async fn set_telemetry_opt_in(enabled: bool, app: AppHandle) -> Result<(), String> {
    let store_app = app.clone();
    let value = serde_json::to_string(&enabled).map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = store_app.state::<AppStoreState>();
        state.with_store(|store| {
            store
                .set_kv(OPT_IN_KEY, &value)
                .map_err(|error| error.sanitized_message())
        })
    })
    .await
    .map_err(|_| "Local storage worker failed. Please try again.".to_owned())??;
    if enabled {
        trigger_sync(app);
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn telemetry_contributed_matches() -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(root) = tb_ingest::platform::data_root() else {
            return 0;
        };
        UploadLedger::load(&UploadLedger::path(&root)).contributed_matches
    })
    .await
    .map_err(|_| "Local storage worker failed. Please try again.".to_owned())
}
