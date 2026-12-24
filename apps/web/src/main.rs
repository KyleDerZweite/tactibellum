//! Tactibellum Companion App (Desktop via Tauri + Web parity).

mod app;
mod desktop;
mod errors;
mod library;
mod navigation;
mod replay_store;
mod settings;
mod storage;
mod tauri_bridge;
mod topbar;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}
