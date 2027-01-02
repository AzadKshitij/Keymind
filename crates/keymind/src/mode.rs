//! Which job this run of the program does. One program, several modes, chosen by how it was started:
//!
//! * no arguments (double-click): the tray. If the tray is already there, it is asked to open the window.
//! * `--background`: the tray, started with Windows; it never opens a window by itself.
//! * `--window`: the one window. The tray starts it as a process of this same program.
//! * `--quit`: asks the running tray to close everything and exit.
//! * `--selftest`: the tray, driven without a mouse by a test, then it exits.
//! * `--check-update`: asks the release feed whether a newer version exists.
//! * `--update`: downloads, verifies and installs the newest release.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Tray { background: bool },
    Window,
    Quit,
    Selftest,
    CheckUpdate,
    Update,
    Help,
    Version,
}

impl Mode {
    pub fn parse<I, S>(args: I) -> Mode
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut mode = Mode::Tray { background: false };
        for a in args {
            match a.as_ref() {
                "--background" => mode = Mode::Tray { background: true },
                "--window" => mode = Mode::Window,
                "--quit" => mode = Mode::Quit,
                "--selftest" => mode = Mode::Selftest,
                "--check-update" => return Mode::CheckUpdate,
                "--update" => return Mode::Update,
                "--version" | "-V" => return Mode::Version,
                "--help" | "-h" | "/?" => return Mode::Help,
                _ => {}
            }
        }
        mode
    }
}

pub const HELP: &str = "Keymind: a mind that lives in the keys\n\
\n\
  keymind              start in the tray (or open the window if it is already running)\n\
  keymind --background start in the tray and stay out of the way (what \"Start at login\" uses)\n\
  keymind --window     open the window (the tray does this when you click its icon)\n\
  keymind --quit       close the running tray, the window and the engine\n\
  keymind --check-update  ask the release feed if a newer version exists (exit code 10 if there is one)\n\
  keymind --update     download, verify and install the newest release, then start it again\n\
  keymind --help       this text\n\
\n\
Left-click the tray icon to open the window, right-click it for the menu. Quit in that menu stops everything.\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_way_it_is_started_picks_the_mode() {
        let m = |a: &[&str]| Mode::parse(a.iter().copied());
        assert_eq!(m(&[]), Mode::Tray { background: false });
        assert_eq!(m(&["--background"]), Mode::Tray { background: true });
        assert_eq!(m(&["--window"]), Mode::Window);
        assert_eq!(m(&["--quit"]), Mode::Quit);
        assert_eq!(m(&["--selftest"]), Mode::Selftest);
        assert_eq!(m(&["--check-update"]), Mode::CheckUpdate);
        assert_eq!(m(&["--update"]), Mode::Update);
        assert_eq!(m(&["--help"]), Mode::Help);
        assert_eq!(m(&["--version"]), Mode::Version);
        assert_eq!(m(&["something", "else"]), Mode::Tray { background: false }, "unknown words are ignored");
    }
}
