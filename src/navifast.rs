//! Navifast desktop command.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> Result<(), String> {
    navifast::entrypoint::run()
}
