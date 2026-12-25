//! Linux desktop shell for Tactibellum. The Leptos frontend from `apps/web`
//! runs in the webview; these commands give it native, read-only access to
//! the local game data through `tb-ingest`. Only `board_export` creates files for the game.

mod board_export;
mod coach;
pub mod commands;
mod restart;
mod telemetry;
pub mod triage;
mod updates;

use commands::{AppStoreState, WatcherState};

/// Build and run the Tauri application.
pub fn run() {
    let _instance_lock = match restart::InstanceLock::acquire_default() {
        Ok(lock) => Some(lock),
        Err(restart::LockError::AlreadyRunning) => {
            eprintln!("Tactibellum is already running.");
            return;
        }
        Err(restart::LockError::Io(error)) => {
            eprintln!("could not acquire single-instance lock: {error}");
            None
        }
    };

    tauri::Builder::default()
        .manage(coach::CoachState::default())
        .manage(WatcherState::default())
        .manage(AppStoreState::default())
        .manage(telemetry::TelemetryState::default())
        .manage(updates::UpdateState::default())
        .setup(|app| {
            updates::setup(app.handle());
            telemetry::setup(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::discover_installs,
            commands::list_replays,
            commands::load_replay,
            commands::detailed_fight,
            coach::coach,
            coach::cancel_coach,
            board_export::export_board,
            commands::kv_get,
            commands::kv_set,
            commands::record_live_prediction,
            commands::list_live_predictions,
            commands::start_watching,
            commands::stop_watching,
            updates::update_status,
            updates::retry_update,
            updates::set_update_channel,
            updates::restart_app,
            telemetry::get_telemetry_opt_in,
            telemetry::set_telemetry_opt_in,
            telemetry::telemetry_contributed_matches,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}
