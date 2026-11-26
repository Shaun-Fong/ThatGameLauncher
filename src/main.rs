#![windows_subsystem = "windows"]

mod config;
mod dialogs;
mod hash;
mod launch;
mod manifest;
mod save;
mod ui;
mod util;
mod verify;

fn main() {
    ui::run();
}
