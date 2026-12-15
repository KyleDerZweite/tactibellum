//! Desktop entry point. All logic lives in the library so it can be tested.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    if let Some(code) = tb_desktop::triage::maybe_run_from_args(std::env::args_os()) {
        return code;
    }
    tb_desktop::run();
    std::process::ExitCode::SUCCESS
}
