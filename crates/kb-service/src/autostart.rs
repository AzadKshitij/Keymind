//! "Start at login", with each system's own mechanism and no extra libraries:
//!
//! * Windows: a value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (set with the built-in `reg` tool)
//! * macOS: a LaunchAgent file in `~/Library/LaunchAgents` (starts at the next login)
//! * Linux and other Unix: an XDG autostart entry in `~/.config/autostart`
//!
//! Only the current user is touched; nothing needs administrator rights.

use std::io;
use std::path::Path;

/// the name the entry is registered under (override with `KB_AUTOSTART_NAME`, used by the tests)
fn entry_name() -> String {
    std::env::var("KB_AUTOSTART_NAME").unwrap_or_else(|_| "Keymind".into())
}

/// where the entry file goes on macOS and Linux (override with `KB_AUTOSTART_DIR`, used by the tests)
#[cfg(not(windows))]
fn entry_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("KB_AUTOSTART_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    if cfg!(target_os = "macos") {
        home.join("Library").join("LaunchAgents")
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".config")).join("autostart")
    }
}

#[cfg(not(windows))]
fn entry_file() -> PathBuf {
    let name = entry_name();
    if cfg!(target_os = "macos") { entry_dir().join(format!("com.{}.plist", name.to_lowercase())) } else { entry_dir().join(format!("{}.desktop", name.to_lowercase())) }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// the macOS LaunchAgent that runs `exe` at login
pub fn launch_agent_text(name: &str, exe: &Path) -> String {
    launch_agent_text_with(name, exe, &[])
}

/// the macOS LaunchAgent that runs `exe` with `args` at login
pub fn launch_agent_text_with(name: &str, exe: &Path, args: &[&str]) -> String {
    let extra: String = args.iter().map(|a| format!("    <string>{}</string>\n", xml_escape(a))).collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>com.{}</string>\n  <key>ProgramArguments</key>\n  <array>\n    <string>{}</string>\n{extra}  </array>\n  <key>RunAtLoad</key>\n  <true/>\n</dict>\n</plist>\n",
        xml_escape(&name.to_lowercase()),
        xml_escape(&exe.to_string_lossy())
    )
}

/// the XDG autostart entry that runs `exe` at login
pub fn desktop_entry_text(name: &str, exe: &Path) -> String {
    desktop_entry_text_with(name, exe, &[])
}

/// the XDG autostart entry that runs `exe` with `args` at login
pub fn desktop_entry_text_with(name: &str, exe: &Path, args: &[&str]) -> String {
    let args: String = args.iter().map(|a| format!(" {a}")).collect();
    // the Exec value: quote the path, escaping what the Desktop Entry specification says to escape inside quotes
    let quoted: String = exe.to_string_lossy().chars().flat_map(|c| if matches!(c, '"' | '`' | '$' | '\\') { vec!['\\', c] } else { vec![c] }).collect();
    format!("[Desktop Entry]\nType=Application\nName={name}\nComment=Keymind: a mind that lives in the keys\nExec=\"{quoted}\"{args}\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n")
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

    fn reg(args: &[&str]) -> io::Result<std::process::Output> {
        Command::new("reg").args(args).creation_flags(0x0800_0000).output() // CREATE_NO_WINDOW
    }

    pub fn enable(exe: &Path, args: &[&str]) -> io::Result<()> {
        let mut value = format!("\"{}\"", exe.display());
        for a in args {
            value.push(' ');
            value.push_str(a);
        }
        let out = reg(&["add", KEY, "/v", &entry_name(), "/t", "REG_SZ", "/d", &value, "/f"])?;
        if out.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string())) }
    }

    pub fn disable() -> io::Result<()> {
        // deleting a value that is not there is not an error for us
        reg(&["delete", KEY, "/v", &entry_name(), "/f"]).map(|_| ())
    }

    pub fn status() -> Option<String> {
        let out = reg(&["query", KEY, "/v", &entry_name()]).ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let line = text.lines().find(|l| l.trim_start().starts_with(&entry_name()))?;
        Some(line.split("REG_SZ").nth(1)?.trim().trim_matches('"').to_string())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn enable(exe: &Path, args: &[&str]) -> io::Result<()> {
        let file = entry_file();
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = if cfg!(target_os = "macos") { launch_agent_text_with(&entry_name(), exe, args) } else { desktop_entry_text_with(&entry_name(), exe, args) };
        std::fs::write(file, text)
    }

    pub fn disable() -> io::Result<()> {
        match std::fs::remove_file(entry_file()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    pub fn status() -> Option<String> {
        let text = std::fs::read_to_string(entry_file()).ok()?;
        // the program path from either file format
        if cfg!(target_os = "macos") {
            let after = text.split("<array>").nth(1)?;
            Some(after.split("<string>").nth(1)?.split("</string>").next()?.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
        } else {
            let line = text.lines().find_map(|l| l.strip_prefix("Exec="))?;
            Some(line.trim().trim_matches('"').replace("\\\\", "\\").replace("\\\"", "\"").replace("\\`", "`").replace("\\$", "$"))
        }
    }
}

/// Registers `exe` to start at login (replacing any earlier entry of ours).
pub fn enable(exe: &Path) -> io::Result<()> {
    imp::enable(exe, &[])
}

/// Registers `exe` with command-line `args` (for example `--background`) to start at login.
pub fn enable_with_args(exe: &Path, args: &[&str]) -> io::Result<()> {
    imp::enable(exe, args)
}

pub fn disable() -> io::Result<()> {
    imp::disable()
}

/// the command that starts at login, if one is registered (the program and its arguments)
pub fn status() -> Option<String> {
    imp::status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_macos_entry_runs_the_program_at_login_and_escapes_xml() {
        let t = launch_agent_text("Keymind", Path::new("/Users/a&b/<kb>/kbtray"));
        assert!(t.contains("<string>com.keymind</string>") && t.contains("<key>RunAtLoad</key>\n  <true/>"));
        assert!(t.contains("<string>/Users/a&amp;b/&lt;kb&gt;/kbtray</string>"));
    }

    #[test]
    fn the_linux_entry_quotes_the_path() {
        let t = desktop_entry_text("Keymind", Path::new("/home/me/my apps/$kb\"x/kbd"));
        assert!(t.starts_with("[Desktop Entry]\nType=Application\n"));
        assert!(t.contains("Exec=\"/home/me/my apps/\\$kb\\\"x/kbd\"\n"), "{t}");
        assert!(t.contains("X-GNOME-Autostart-enabled=true"));
    }
}
