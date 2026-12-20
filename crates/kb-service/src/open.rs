//! Opening a file of the user's in the program the system associates with it (used by the window and the tray menu).

use std::io;
use std::path::Path;

/// creates the file (and its folder) with `header` if it is not there yet
pub fn ensure_file(path: &Path, header: &str) -> io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, header)
}

/// opens a file in the program the system associates with it
pub fn open_path(path: &Path) -> io::Result<()> {
    use std::process::{Command, Stdio};
    let mut c;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c = Command::new("cmd");
        c.args(["/c", "start", ""]).arg(path).creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(target_os = "macos")]
    {
        c = Command::new("open");
        c.arg(path);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        c = Command::new("xdg-open");
        c.arg(path);
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map(|_| ())
}
