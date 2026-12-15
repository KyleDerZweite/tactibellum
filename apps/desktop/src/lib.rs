//! Linux desktop shell for Tactibellum. The Leptos frontend from `apps/web`
//! runs in the webview; these commands give it native, read-only access to
//! the local game data through `tb-ingest`.

mod coach;
pub mod commands;
pub mod triage;
mod updates;

use commands::{AppStoreState, WatcherState};

/// Build and run the Tauri application.
pub fn run() {
    tauri::Builder::default()
        .manage(coach::CoachState::default())
        .manage(WatcherState::default())
        .manage(AppStoreState::default())
        .manage(updates::UpdateState::default())
        .setup(|app| {
            updates::setup(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::discover_installs,
            commands::list_replays,
            commands::load_replay,
            commands::detailed_fight,
            coach::coach,
            coach::cancel_coach,
            commands::fit_surrogate_model,
            commands::kv_get,
            commands::kv_set,
            commands::start_watching,
            commands::stop_watching,
            updates::update_status,
            updates::retry_update,
            updates::restart_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}
