#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    if let Err(message) = modular_shell_console::run() {
        modular_shell_console::show_startup_error(&message);
        std::process::exit(1);
    }
}
