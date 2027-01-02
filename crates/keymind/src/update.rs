//! Checking for, downloading and applying a Keymind update.
//!
//! An update is described by a small JSON manifest published with every GitHub release:
//!
//! ```json
//! {
//!   "schema": 1,
//!   "version": "0.3.0",
//!   "installer": { "file": "Keymind-Setup-0.3.0.exe", "url": "https://...", "sha256": "..." }
//! }
//! ```
//!
//! The manifest is fetched with Windows' built-in `curl.exe` (no extra library), the installer is verified against
//! the SHA-256 in the manifest, and a detached PowerShell helper runs the silent installer and starts the installed
//! copy again. Nothing is sent anywhere except the update request itself, and only when this command/menu is used.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// the version this executable was built as
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// where the rolling update manifest lives (the `keymind-update.json` asset of the latest release)
pub const DEFAULT_MANIFEST_URL: &str = "https://github.com/AzadKshitij/Keymind/releases/latest/download/keymind-update.json";
/// exit code of `--check-update` when a newer version exists
pub const EXIT_UPDATE_AVAILABLE: i32 = 10;

static CHECKING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub schema: u32,
    pub version: String,
    #[serde(default)]
    pub tag: Option<String>,
    pub installer: Installer,
    #[serde(default)]
    pub published: Option<String>,
    #[serde(default)]
    pub notes_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Installer {
    pub file: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: Option<u64>,
}

pub enum Status {
    UpToDate,
    Available(Manifest),
}

fn manifest_url() -> String {
    std::env::var("KB_UPDATE_URL").unwrap_or_else(|_| DEFAULT_MANIFEST_URL.to_string())
}

fn hidden_command(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: the GUI program must not flash consoles
    }
    c
}

fn curl() -> &'static str {
    if cfg!(windows) { "curl.exe" } else { "curl" }
}

fn run_curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let out = hidden_command(curl())
        .args(["-fsSL", "--connect-timeout", "8", "--max-time", "60", "--retry", "2", "--retry-delay", "1"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run {}: {e}", curl()))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("download failed ({}): {}", out.status.code().map_or("terminated".into(), |c| c.to_string()), err.trim()));
    }
    Ok(out.stdout)
}

fn validate_manifest(m: Manifest) -> Result<Manifest, String> {
    if m.schema != 1 {
        return Err(format!("unsupported update manifest schema {}", m.schema));
    }
    parse_version(&m.version)?;
    let sha = m.installer.sha256.trim().to_ascii_lowercase();
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("update manifest has an invalid installer sha256".into());
    }
    let file_ok = !m.installer.file.is_empty()
        && m.installer.file.ends_with(".exe")
        && !m.installer.file.chars().any(|c| c == '/' || c == '\\' || c == ':');
    if !file_ok {
        return Err("update manifest has an invalid installer file name".into());
    }
    let url_ok = m.installer.url.starts_with("https://") || m.installer.url.starts_with("file://");
    if !url_ok {
        return Err("update manifest installer URL must be https".into());
    }
    Ok(Manifest { installer: Installer { sha256: sha, ..m.installer }, ..m })
}

/// fetch and validate the latest update manifest
pub fn fetch_manifest() -> Result<Manifest, String> {
    let url = manifest_url();
    if !(url.starts_with("https://") || url.starts_with("file://")) {
        return Err("KB_UPDATE_URL must be an https:// or file:// URL".into());
    }
    let bytes = run_curl(&["-H", &format!("User-Agent: Keymind/{CURRENT_VERSION}"), &url])?;
    let text = String::from_utf8(bytes).map_err(|_| "update manifest is not UTF-8".to_string())?;
    let m: Manifest = serde_json::from_str(&text).map_err(|e| format!("could not read the update manifest: {e}"))?;
    validate_manifest(m)
}

fn parse_version(v: &str) -> Result<[u32; 3], String> {
    let s = v.trim().trim_start_matches('v');
    let core = s.split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.');
    let mut nums = [0u32; 3];
    for slot in &mut nums {
        let p = parts.next().ok_or_else(|| format!("invalid version '{v}'"))?;
        *slot = p.parse().map_err(|_| format!("invalid version '{v}'"))?;
    }
    if parts.next().is_some() {
        return Err(format!("invalid version '{v}'"));
    }
    Ok(nums)
}

/// is `remote` a newer X.Y.Z version than `current`?
pub fn is_newer(remote: &str, current: &str) -> Result<bool, String> {
    Ok(parse_version(remote)? > parse_version(current)?)
}

/// look for a newer version; a manifest for the same or an older version counts as up to date
pub fn check() -> Result<Status, String> {
    let m = fetch_manifest()?;
    if is_newer(&m.version, CURRENT_VERSION)? {
        Ok(Status::Available(m))
    } else {
        Ok(Status::UpToDate)
    }
}

// ---- SHA-256 (small self-contained implementation; no extra dependency) ------------------------------------------------

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
    0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in w[..16].iter_mut().enumerate() {
            *word = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, add) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(add);
        }
    }
    h.iter().map(|w| format!("{w:08x}")).collect()
}

pub fn file_sha256(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    Ok(sha256_hex(&bytes))
}

// ---- downloading and applying ------------------------------------------------------------------------------------------

fn updates_dir() -> PathBuf {
    kb_service::paths::data_dir().join("updates")
}

/// download the installer to the data folder, verify its size/SHA-256 and return its path
pub fn download_installer(m: &Manifest) -> Result<PathBuf, String> {
    let dir = updates_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let name = format!("Keymind-Setup-{}.exe", m.version.trim_start_matches('v'));
    let dest = dir.join(name);
    if dest.is_file() {
        if let Ok(sha) = file_sha256(&dest) {
            if sha == m.installer.sha256 {
                return Ok(dest);
            }
        }
    }
    let tmp = dir.join(format!(".download-{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let url = m.installer.url.as_str();
    let out = hidden_command(curl())
        .args(["-fsSL", "--connect-timeout", "10", "--max-time", "600", "--retry", "2", "--retry-delay", "2", "-H", &format!("User-Agent: Keymind/{CURRENT_VERSION}"), "-o"])
        .arg(&tmp)
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run {}: {e}", curl()))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("download failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    if let Some(want) = m.installer.size {
        let got = std::fs::metadata(&tmp).map_err(|e| e.to_string())?.len();
        if got != want {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("downloaded installer has size {got}, expected {want}"));
        }
    }
    let got = file_sha256(&tmp)?;
    if got != m.installer.sha256 {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("downloaded installer failed verification (sha256 {got})"));
    }
    let _ = std::fs::remove_file(&dest);
    std::fs::rename(&tmp, &dest).map_err(|e| format!("could not keep {}: {e}", dest.display()))?;
    Ok(dest)
}

fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

/// Start a detached helper that silently installs `installer`, waits for it, and starts the installed copy again.
/// The running Keymind is stopped by the installer itself.
pub fn launch_installer(installer: &Path) -> Result<(), String> {
    let installer = installer.canonicalize().unwrap_or_else(|_| installer.to_path_buf());
    let path = ps_quote(&installer.display().to_string());
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue'; \
         $p = Start-Process -FilePath '{path}' -ArgumentList '/S' -Wait -PassThru -WindowStyle Hidden; \
         if ($p.ExitCode -eq 0) {{ \
           $exe = Join-Path $env:LOCALAPPDATA 'Programs\\Keymind\\keymind.exe'; \
           if (Test-Path $exe) {{ Start-Process -FilePath $exe -ArgumentList '--background' -WindowStyle Hidden }} \
         }}"
    );
    let spawn = |flags: u32| -> std::io::Result<()> {
        let mut c = Command::new("powershell.exe");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-Command", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(flags);
        }
        #[cfg(not(windows))]
        let _ = flags;
        c.spawn().map(|_| ())
    };
    // DETACHED_PROCESS | CREATE_NO_WINDOW, out of the caller's job object when allowed
    spawn(0x0800_0008 | 0x0100_0000).or_else(|_| spawn(0x0800_0008)).map_err(|e| format!("could not start the installer helper: {e}"))
}

// ---- command line and tray entry points ---------------------------------------------------------------------------------

/// `keymind --check-update`: prints the result, changes nothing. Exit 10 means an update is available.
pub fn run_check() -> i32 {
    match check() {
        Ok(Status::UpToDate) => {
            println!("Keymind {CURRENT_VERSION} is up to date.");
            0
        }
        Ok(Status::Available(m)) => {
            println!("Update available: Keymind {CURRENT_VERSION} -> {}", m.version);
            println!("Run `keymind --update` to download and install it, or get it from GitHub Releases.");
            EXIT_UPDATE_AVAILABLE
        }
        Err(e) => {
            eprintln!("keymind: update check failed: {e}");
            1
        }
    }
}

/// `keymind --update`: download, verify and silently install the newest release, then start the new copy.
pub fn run_update() -> i32 {
    match check() {
        Ok(Status::UpToDate) => {
            println!("Keymind {CURRENT_VERSION} is already up to date.");
            0
        }
        Ok(Status::Available(m)) => match download_installer(&m) {
            Ok(file) => {
                println!("Downloaded and verified Keymind {} ({}). Installing and restarting...", m.version, file.display());
                if let Err(e) = launch_installer(&file) {
                    eprintln!("keymind: {e}");
                    return 1;
                }
                // give the helper a moment to start the installer; the installer closes this process if it is the tray
                std::thread::sleep(Duration::from_millis(150));
                0
            }
            Err(e) => {
                eprintln!("keymind: update failed: {e}");
                1
            }
        },
        Err(e) => {
            eprintln!("keymind: update check failed: {e}");
            1
        }
    }
}

/// Tray menu "Check for updates...": runs on its own thread, shows simple Windows message boxes and, if the user
/// agrees, installs the update and asks the tray to quit.
pub fn tray_check() {
    if CHECKING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::Builder::new()
        .name("update-check".into())
        .spawn(|| {
            let result = (|| -> Result<(), String> {
                match check()? {
                    Status::UpToDate => {
                        message("Keymind is up to date", &format!("You have the newest version, Keymind {CURRENT_VERSION}."), false);
                    }
                    Status::Available(m) => {
                        let notes = m.notes_url.as_deref().map(|u| format!("\n\nRelease notes: {u}")).unwrap_or_default();
                        let ask = format!(
                            "Keymind {} is available. You have {CURRENT_VERSION}.\n\nDownload and install it now? Keymind will close and start again when it is done.{notes}",
                            m.version
                        );
                        if confirm(&ask) {
                            let file = download_installer(&m)?;
                            message(
                                "Installing update",
                                &format!("Keymind {} has been downloaded and verified. It will be installed now, and Keymind will start again in a few seconds.", m.version),
                                false,
                            );
                            launch_installer(&file)?;
                            crate::os::signal(&crate::os::quit_event());
                        }
                    }
                }
                Ok(())
            })();
            if let Err(e) = result {
                message("Update failed", &e, true);
            }
            CHECKING.store(false, Ordering::Release);
        })
        .ok();
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn message(title: &str, body: &str, warning: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MessageBoxW};
    use windows::core::PCWSTR;
    let t = wide(title);
    let b = wide(body);
    // SAFETY: both pointers are valid null-terminated UTF-16 strings for the duration of the call
    unsafe {
        MessageBoxW(None, PCWSTR(b.as_ptr()), PCWSTR(t.as_ptr()), MB_OK | if warning { MB_ICONWARNING } else { MB_ICONINFORMATION });
    }
}

#[cfg(not(windows))]
fn message(title: &str, body: &str, _warning: bool) {
    eprintln!("{title}: {body}");
}

#[cfg(windows)]
fn confirm(question: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONQUESTION, MB_YESNO, MessageBoxW};
    use windows::core::PCWSTR;
    let t = wide("Keymind update");
    let q = wide(question);
    // SAFETY: both pointers are valid null-terminated UTF-16 strings for the duration of the call
    unsafe { MessageBoxW(None, PCWSTR(q.as_ptr()), PCWSTR(t.as_ptr()), MB_YESNO | MB_ICONQUESTION) == IDYES }
}

#[cfg(not(windows))]
fn confirm(question: &str) -> bool {
    eprintln!("{question}");
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_the_standard_vectors() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("0.3.0", "0.2.0").unwrap());
        assert!(is_newer("v0.10.0", "0.9.9").unwrap());
        assert!(!is_newer("0.2.0", "0.3.0").unwrap());
        assert!(!is_newer("0.3.0", "0.3.0").unwrap());
        assert!(is_newer("0.3.0", "0.10.0").is_ok());
        assert!(parse_version("0.3").is_err());
        assert!(parse_version("nope").is_err());
    }

    #[test]
    fn a_manifest_is_checked_before_use() {
        let good = r#"{"schema":1,"version":"0.3.1","installer":{"file":"Keymind-Setup-0.3.1.exe","url":"https://example.test/Keymind-Setup-0.3.1.exe","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","size":123}}"#;
        let m: Manifest = serde_json::from_str(good).unwrap();
        assert!(validate_manifest(m).is_ok());

        let bad_sha = good.replace("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "nothex");
        let m: Manifest = serde_json::from_str(&bad_sha).unwrap();
        assert!(validate_manifest(m).is_err());

        let bad_url = good.replace("https://example.test", "http://example.test");
        let m: Manifest = serde_json::from_str(&bad_url).unwrap();
        assert!(validate_manifest(m).is_err());

        let bad_file = good.replace("Keymind-Setup-0.3.1.exe", "..\\\\evil.exe");
        let m: Manifest = serde_json::from_str(&bad_file).unwrap();
        assert!(validate_manifest(m).is_err());
    }

    #[test]
    fn file_hash_reads_a_file() {
        let p = std::env::temp_dir().join(format!("kb_update_hash_{}.txt", std::process::id()));
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(file_sha256(&p).unwrap(), sha256_hex(b"abc"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn downloads_and_verifies_an_installer() {
        if std::process::Command::new(curl()).arg("--version").output().is_err() {
            return; // a minimal test machine without curl: the rest of the unit tests still run
        }
        let base = std::env::temp_dir().join(format!("kb_update_download_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let src = base.join("Keymind-Setup-9.9.9.exe");
        std::fs::write(&src, b"verified installer bytes").unwrap();
        let data = base.join("data");
        let old = std::env::var_os("KB_DATA_DIR");
        // SAFETY: this is the only test in this binary that touches KB_DATA_DIR, and the other update tests do not.
        unsafe { std::env::set_var("KB_DATA_DIR", &data) };
        let url = format!("file:///{} ", src.display().to_string().replace('\\', "/"));
        let manifest = Manifest {
            schema: 1,
            version: "9.9.9".into(),
            tag: Some("v9.9.9".into()),
            installer: Installer {
                file: "Keymind-Setup-9.9.9.exe".into(),
                url: url.trim().to_string(),
                sha256: sha256_hex(b"verified installer bytes"),
                size: Some(24),
            },
            published: None,
            notes_url: None,
        };
        let dest = download_installer(&manifest).unwrap();
        assert!(dest.starts_with(&data));
        assert_eq!(std::fs::read(&dest).unwrap(), b"verified installer bytes");
        // a wrong hash is refused and leaves no downloaded file behind
        let mut bad = manifest.clone();
        bad.version = "9.9.10".into();
        bad.installer.sha256 = "0".repeat(64);
        assert!(download_installer(&bad).is_err());
        assert!(!data.join("updates").join("Keymind-Setup-9.9.10.exe").exists());
        // SAFETY: as above
        unsafe {
            match old {
                Some(v) => std::env::set_var("KB_DATA_DIR", v),
                None => std::env::remove_var("KB_DATA_DIR"),
            }
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
