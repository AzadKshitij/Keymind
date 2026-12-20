//! Where the engine program keeps its files: the personal word list and the note a client reads to find it.

use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// the per-user folder of `name` (the app's name on Windows and macOS, lower case on Linux)
fn default_dir(name: &str) -> PathBuf {
    let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir()).join(name)
    } else if cfg!(target_os = "macos") {
        home().join("Library").join("Application Support").join(name)
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".local").join("share")).join(name.to_lowercase())
    }
}

/// the per-user folder (override with `KB_DATA_DIR`)
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("KB_DATA_DIR") {
        return PathBuf::from(d);
    }
    let dir = default_dir("Keymind");
    static MOVED: std::sync::Once = std::sync::Once::new();
    MOVED.call_once(|| bring_over_the_old_files(&dir, &default_dir(if cfg!(windows) || cfg!(target_os = "macos") { "KeyboardSuggest" } else { "keyboard-suggest" })));
    dir
}

/// The app was called "Keyboard" (folder `KeyboardSuggest`) before it was Keymind: the learned words and the settings
/// are copied over once, so nothing the user taught it is lost. The old folder is left as it is.
fn bring_over_the_old_files(new: &std::path::Path, old: &std::path::Path) {
    if new.join("settings.json").exists() || new.join("user_lexicon.txt").exists() {
        return;
    }
    for (from, to) in [("user_lexicon.txt", "user_lexicon.txt"), ("settings.json", "settings.json"), ("kbsys_exclude.txt", "excluded_programs.txt")] {
        if old.join(from).is_file() && !new.join(to).exists() {
            let _ = std::fs::create_dir_all(new);
            let _ = std::fs::copy(old.join(from), new.join(to));
        }
    }
}

/// the personal word list (override with `KB_LEXICON`)
pub fn lexicon_path() -> PathBuf {
    std::env::var_os("KB_LEXICON").map(PathBuf::from).unwrap_or_else(|| data_dir().join("user_lexicon.txt"))
}

fn discovery_path() -> PathBuf {
    data_dir().join("daemon.json")
}

/// what a client needs to find a running engine program
#[derive(Debug, Serialize, Deserialize)]
pub struct Discovery {
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

pub fn write_discovery(d: &Discovery) -> io::Result<()> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir)?;
    let json = serde_json::to_string(d).map_err(io::Error::other)?;
    let path = discovery_path();
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path)?;
        f.write_all(json.as_bytes())
    }
    #[cfg(not(unix))]
    {
        // the per-user data folder is private to the user on Windows
        std::fs::write(path, json)
    }
}

pub fn read_discovery() -> Option<Discovery> {
    serde_json::from_str(&std::fs::read_to_string(discovery_path()).ok()?).ok()
}

/// removes the note, but only if it is still this process's own
pub fn remove_discovery_if_mine(pid: u32) {
    if read_discovery().is_some_and(|d| d.pid == pid) {
        let _ = std::fs::remove_file(discovery_path());
    }
}

pub fn random_token() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the operating system's random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_and_settings_of_the_old_folder_are_copied_once() {
        let base = std::env::temp_dir().join(format!("kb_paths_test_{}", std::process::id()));
        let (old, new) = (base.join("old"), base.join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("user_lexicon.txt"), "zorp\n").unwrap();
        std::fs::write(old.join("kbsys_exclude.txt"), "notepad.exe\n").unwrap();
        bring_over_the_old_files(&new, &old);
        assert_eq!(std::fs::read_to_string(new.join("user_lexicon.txt")).unwrap(), "zorp\n");
        assert_eq!(std::fs::read_to_string(new.join("excluded_programs.txt")).unwrap(), "notepad.exe\n");
        assert!(old.join("user_lexicon.txt").exists(), "the old folder is left alone");
        // words learned since are not overwritten by a second go
        std::fs::write(new.join("user_lexicon.txt"), "zorp\nblick\n").unwrap();
        bring_over_the_old_files(&new, &old);
        assert_eq!(std::fs::read_to_string(new.join("user_lexicon.txt")).unwrap(), "zorp\nblick\n");
        let _ = std::fs::remove_dir_all(&base);
    }
}
