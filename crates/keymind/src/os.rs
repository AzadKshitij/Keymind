//! What the program needs from the operating system beyond the engine: being the only tray, telling the running tray
//! to open the window or to quit, and finding, showing and ending the window's process.
//!
//! Windows is the platform these are written for; on the others the parts that need Windows do nothing (and say so).

use std::fs::File;
use std::path::PathBuf;
use std::sync::Mutex;

use kb_service::paths::data_dir;

/// the locks of this process stay held until it ends
static HELD: Mutex<Vec<File>> = Mutex::new(Vec::new());

/// Takes the lock named `name`; false if another process of ours already holds it.
/// (A file lock goes away with its process, however that ends.)
pub fn first_instance(name: &str) -> bool {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let Ok(f) = File::options().create(true).truncate(false).write(true).open(dir.join(format!("{name}.lock"))) else {
        return true; // cannot tell: better one too many than none
    };
    if f.try_lock().is_err() {
        return false;
    }
    if let Ok(mut h) = HELD.lock() {
        h.push(f);
    }
    true
}

/// where the window writes its process id while it is open
fn window_pid_file() -> PathBuf {
    data_dir().join("window.pid")
}

pub fn write_window_pid() {
    let _ = std::fs::write(window_pid_file(), std::process::id().to_string());
}

pub fn remove_window_pid() {
    let _ = std::fs::remove_file(window_pid_file());
}

/// the open window's process, if there is one (a stale note from a window that died is not believed)
pub fn window_pid() -> Option<u32> {
    let pid: u32 = std::fs::read_to_string(window_pid_file()).ok()?.trim().parse().ok()?;
    is_us(pid).then_some(pid)
}

#[cfg(windows)]
pub use win::*;
#[cfg(not(windows))]
pub use other::*;

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{BOOL, HSTRING, PWSTR};

    /// The names the running tray listens on. They carry a number made from the data folder, so a tray that works in
    /// another folder (a test, a second profile) is never woken by mistake.
    fn scoped(what: &str) -> String {
        let h = kb_service::paths::data_dir().to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
        format!("Local\\Keymind{h:016x}{what}")
    }

    pub fn open_event() -> String {
        scoped("Open")
    }

    pub fn quit_event() -> String {
        scoped("Quit")
    }

    /// lets `--help` and `--version` print into the console the program was started from
    /// Lets the menus of this program follow the system's light or dark setting. Windows has no documented way to do it:
    /// this is the one the system's own programs use (two functions of uxtheme.dll found by number, as in
    /// github.com/ysc3839/win32-darkmode). Where they are not there (before Windows 10 1903) nothing happens.
    /// Call it again after the system theme changed to update the menus.
    pub fn follow_system_menu_theme() {
        use windows::core::{PCSTR, w};
        const SET_PREFERRED_APP_MODE: usize = 135;
        const FLUSH_MENU_THEMES: usize = 136;
        const ALLOW_DARK: i32 = 1;
        // SAFETY: uxtheme.dll is a system library; the two functions have these signatures on every version that has
        // them, and a missing one is not called
        unsafe {
            let Ok(lib) = LoadLibraryW(w!("uxtheme.dll")) else { return };
            let set = GetProcAddress(lib, PCSTR(SET_PREFERRED_APP_MODE as *const u8));
            let flush = GetProcAddress(lib, PCSTR(FLUSH_MENU_THEMES as *const u8));
            if let (Some(set), Some(flush)) = (set, flush) {
                let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
                let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
                set(ALLOW_DARK);
                flush();
            }
        }
    }

    pub fn attach_console() {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }

    /// Wakes the tray that is waiting on `name`; false if there is none.
    pub fn signal(name: &str) -> bool {
        unsafe {
            match OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(name)) {
                Ok(h) => {
                    let ok = SetEvent(h).is_ok();
                    let _ = CloseHandle(h);
                    ok
                }
                Err(_) => false,
            }
        }
    }

    /// Calls `f(i)` on a thread each time the event `names[i]` is signalled. The thread lives as long as the process.
    pub fn listen(names: &[String], f: impl Fn(usize) + Send + 'static) -> bool {
        let handles: Vec<isize> = names
            .iter()
            .filter_map(|n| unsafe { CreateEventW(None, false, false, &HSTRING::from(n.as_str())).ok() })
            .map(|h| h.0 as isize)
            .collect();
        if handles.len() != names.len() {
            return false;
        }
        std::thread::Builder::new()
            .name("signals".into())
            .spawn(move || {
                let hs: Vec<HANDLE> = handles.iter().map(|h| HANDLE(*h as *mut _)).collect();
                loop {
                    let r = unsafe { WaitForMultipleObjects(&hs, false, INFINITE) };
                    let i = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
                    if i < hs.len() {
                        f(i);
                    } else {
                        return;
                    }
                }
            })
            .is_ok()
    }

    fn image_of(h: HANDLE) -> Option<String> {
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).ok()? };
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }

    /// is `pid` a running process of this very program (so a reused process id is not mistaken for it)
    pub fn is_us(pid: u32) -> bool {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) else { return false };
            let alive = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
            let ours = match (image_of(h), std::env::current_exe()) {
                (Some(a), Ok(b)) => a.eq_ignore_ascii_case(&b.to_string_lossy()),
                _ => false,
            };
            let _ = CloseHandle(h);
            alive && ours
        }
    }

    /// ends the process (only ever called for the window's, which keeps nothing unsaved)
    pub fn terminate(pid: u32) {
        if !is_us(pid) {
            return;
        }
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
                let _ = TerminateProcess(h, 0);
                let _ = WaitForSingleObject(h, 500);
                let _ = CloseHandle(h);
            }
        }
    }

    struct Find {
        pid: u32,
        found: HWND,
    }

    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let find = unsafe { &mut *(lparam.0 as *mut Find) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let top_level = unsafe { GetWindow(hwnd, GW_OWNER) }.map(|o| o.0.is_null()).unwrap_or(true);
        if pid == find.pid && unsafe { GetWindowTextLengthW(hwnd) } > 0 && top_level {
            find.found = hwnd;
            return BOOL(0);
        }
        BOOL(1)
    }

    /// brings the window of process `pid` to the front; false if it has none yet
    pub fn show_window_of(pid: u32) -> bool {
        let mut find = Find { pid, found: HWND::default() };
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(&mut find as *mut Find as isize));
            if find.found.0.is_null() {
                return false;
            }
            if IsIconic(find.found).as_bool() {
                let _ = ShowWindow(find.found, SW_RESTORE);
            }
            let _ = SetForegroundWindow(find.found);
        }
        true
    }
}

#[cfg(not(windows))]
mod other {
    pub fn open_event() -> String {
        "open".into()
    }

    pub fn quit_event() -> String {
        "quit".into()
    }

    pub fn follow_system_menu_theme() {}

    pub fn attach_console() {}

    pub fn signal(_name: &str) -> bool {
        false
    }

    pub fn listen(_names: &[String], _f: impl Fn(usize) + Send + 'static) -> bool {
        false
    }

    pub fn is_us(pid: u32) -> bool {
        std::process::Command::new("kill").args(["-0", &pid.to_string()]).status().is_ok_and(|s| s.success())
    }

    pub fn terminate(pid: u32) {
        let _ = std::process::Command::new("kill").arg(pid.to_string()).status();
    }

    pub fn show_window_of(_pid: u32) -> bool {
        false
    }
}
