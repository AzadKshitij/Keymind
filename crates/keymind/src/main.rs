//! `keymind`: a mind that lives in the keys. Typing suggestions, as ONE program that does a different job depending on how it was started.
//!
//! * the tray (the default): holds the engine and, if switched on, the suggestions in every app; click its icon
//!   for the window
//! * the window (`--window`): the settings and a place to try it, a process of this same program
//! * `--quit`: asks the running tray to end everything
//!
//! See `mode.rs` for the full list.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod mode;
mod model;
mod os;
mod update;
#[cfg(any(windows, target_os = "macos"))]
mod tray;

use mode::{HELP, Mode};

/// the one window: only one at a time (a second start brings the first to the front)
fn window() -> i32 {
    if !os::first_instance("window") {
        if let Some(pid) = os::window_pid() {
            os::show_window_of(pid);
        }
        return 0;
    }
    os::write_window_pid();
    let r = kb_window::run();
    os::remove_window_pid();
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("keymind: the window stopped: {e}");
            1
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn tray(background: bool, selftest: bool) -> i32 {
    tray::run(background, selftest)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn tray(_background: bool, _selftest: bool) -> i32 {
    // no tray icon here yet: the window is the program
    window()
}

fn main() {
    let mode = Mode::parse(std::env::args().skip(1));
    let code = match mode {
        Mode::Tray { background } => tray(background, false),
        Mode::Selftest => tray(false, true),
        Mode::Window => window(),
        Mode::Quit => {
            if os::signal(&os::quit_event()) {
                0
            } else {
                1
            }
        }
        Mode::Help => {
            os::attach_console();
            print!("{HELP}");
            0
        }
        Mode::Version => {
            os::attach_console();
            println!("keymind {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Mode::CheckUpdate => {
            os::attach_console();
            update::run_check()
        }
        Mode::Update => {
            os::attach_console();
            update::run_update()
        }
    };
    std::process::exit(code);
}
