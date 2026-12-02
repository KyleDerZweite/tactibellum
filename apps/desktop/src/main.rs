//! Desktop entry point. All logic lives in the library so it can be tested.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    tb_desktop::run();
}
