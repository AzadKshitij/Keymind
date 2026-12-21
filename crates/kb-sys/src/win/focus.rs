//! Deciding whether the box that has the focus is one to follow.
//!
//! Suggestions are wanted in ordinary text boxes. They are never wanted (and nothing is learned) in password boxes,
//! in programs on the exclusion list, or where there is no text box at all. This runs on its own thread because asking
//! another program about its focused element can take many milliseconds, and the typing path must never wait for it.
//! Until its verdict arrives, the worker follows nothing.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{AccessibleObjectFromWindow, CUIAutomation, IAccessible, IUIAutomation, IUIAutomationTextPattern, IUIAutomationTextRange, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character, UIA_TextPatternId};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Interface;

use super::Ev;
use super::hook::{LAST_CLICK_X, LAST_CLICK_Y};

/// the caret as UI Automation reports it, for programs (browsers, Electron apps) that do not report it the old way
pub static CARET_OK: AtomicBool = AtomicBool::new(false);
pub static CARET_X: AtomicI32 = AtomicI32::new(0);
pub static CARET_TOP: AtomicI32 = AtomicI32::new(0);
pub static CARET_BOTTOM: AtomicI32 = AtomicI32::new(0);

/// the focus moved: the last caret position means nothing any more
pub fn forget_caret() {
    CARET_OK.store(false, Ordering::Release);
}

/// forget everything a previous run left behind
pub fn reset() {
    forget_caret();
    for a in [&CARET_X, &CARET_TOP, &CARET_BOTTOM, &FALLBACK_X, &FALLBACK_TOP, &FALLBACK_BOTTOM] {
        a.store(0, Ordering::Relaxed);
    }
}

/// COM is initialised for the life of a thread; this undoes it when the thread's work is over (declare it first, so it
/// is dropped last, after the UI Automation objects)
struct Com(bool);

impl Com {
    fn new() -> Com {
        // SAFETY: initialises COM for this thread; undone in Drop when it succeeded
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful CoInitializeEx on this thread
            unsafe { CoUninitialize() };
        }
    }
}

/// where to put the box when the program does not say where its caret is
pub static FALLBACK_X: AtomicI32 = AtomicI32::new(0);
pub static FALLBACK_TOP: AtomicI32 = AtomicI32::new(0);
pub static FALLBACK_BOTTOM: AtomicI32 = AtomicI32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub allowed: bool,
    /// typed words may be counted for the personal word list: the box is *known* not to be a password box
    pub learn: bool,
}

/// what UI Automation says about the focused element
#[derive(Clone, Copy, Debug)]
pub struct Uia {
    pub password: bool,
    pub text_like: bool,
}

/// everything known about the focus
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub exe: String,
    pub win32_edit: bool,
    pub win32_password: bool,
    pub has_caret: bool,
    pub uia: Option<Uia>,
}

/// programs where suggestions are never shown: this program's own windows, password managers, remote desktops
const BUILT_IN: &[&str] = &["keymind.exe", "keyboard.exe", "kb-app.exe", "kb-lite.exe", "kbtray.exe", "kbsys.exe", "kbd.exe", "keepass.exe", "keepassxc.exe", "1password.exe", "bitwarden.exe", "lastpass.exe", "mstsc.exe"];

pub struct Excluded(Vec<String>);

impl Excluded {
    pub fn new(extra: &str) -> Excluded {
        let mut v: Vec<String> = BUILT_IN.iter().map(|s| s.to_string()).collect();
        v.extend(extra.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty() && !l.starts_with('#')));
        Excluded(v)
    }

    /// the built-in list plus the user's own `excluded_programs.txt` (one program name per line) in the data folder
    pub fn load() -> Excluded {
        let extra = std::fs::read_to_string(crate::exclusions_file()).unwrap_or_default();
        Excluded::new(&extra)
    }

    pub fn has(&self, exe: &str) -> bool {
        let exe = exe.to_lowercase();
        self.0.iter().any(|e| *e == exe)
    }
}

pub fn decide(f: &Facts, excluded: &Excluded) -> Verdict {
    let no = Verdict { allowed: false, learn: false };
    if excluded.has(&f.exe) || f.win32_password {
        return no;
    }
    match f.uia {
        Some(u) if u.password => no,
        Some(u) if u.text_like => Verdict { allowed: true, learn: true },
        Some(_) => {
            // UI Automation says it is not a text box; a caret or an Edit control says otherwise: follow, but learn nothing
            Verdict { allowed: f.has_caret || f.win32_edit, learn: f.win32_edit }
        }
        None => Verdict { allowed: f.has_caret || f.win32_edit, learn: f.win32_edit },
    }
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: writes into a local buffer
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn exe_of(pid: u32) -> String {
    // SAFETY: the handle is closed again; the buffer is local
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/']).next().unwrap_or("").to_string()
    }
}

fn ask_uia(uia: &IUIAutomation) -> Option<(Uia, RECT)> {
    // SAFETY: COM calls on an interface obtained from CoCreateInstance, on the thread that initialised COM
    unsafe {
        let el = uia.GetFocusedElement().ok()?;
        let password = el.CurrentIsPassword().ok()?.as_bool();
        let ct = el.CurrentControlType().ok()?.0;
        // Edit 50004, Document 50030, ComboBox 50003 (editable ones), Text 50020 in some editors
        let text_like = matches!(ct, 50004 | 50030 | 50003 | 50020);
        let rect = el.CurrentBoundingRectangle().unwrap_or_default();
        Some((Uia { password, text_like }, rect))
    }
}

/// the facts about the focus right now
fn look(uia: Option<&IUIAutomation>) -> Facts {
    let mut f = Facts::default();
    // SAFETY: plain queries into local structures
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return f;
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(fg, Some(&mut pid));
        f.exe = exe_of(pid);
        let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let focus = if GetGUIThreadInfo(tid, &mut gui).is_ok() { gui.hwndFocus } else { HWND::default() };
        f.has_caret = !gui.hwndCaret.0.is_null();
        if !focus.0.is_null() {
            let class = class_of(focus).to_lowercase();
            if class == "edit" || class.starts_with("richedit") {
                f.win32_edit = true;
                f.win32_password = GetWindowLongW(focus, GWL_STYLE) as u32 & 0x20 != 0; // ES_PASSWORD
            }
        }
    }
    let mut anchor = None;
    if let Some(u) = uia.and_then(ask_uia) {
        f.uia = Some(u.0);
        anchor = Some(u.1);
    }
    // where the box goes when the caret is not reported: over a one-line box, else around the last click
    let (x, top, bottom) = match anchor {
        Some(r) if r.bottom > r.top && r.bottom - r.top <= 80 => (r.left, r.top, r.bottom),
        _ => {
            let (cx, cy) = (LAST_CLICK_X.load(Ordering::Relaxed), LAST_CLICK_Y.load(Ordering::Relaxed));
            (cx, cy - 10, cy + 10)
        }
    };
    FALLBACK_X.store(x, Ordering::Relaxed);
    FALLBACK_TOP.store(top, Ordering::Relaxed);
    FALLBACK_BOTTOM.store(bottom, Ordering::Relaxed);
    f
}

/// the first rectangle (left, top, width, height) of a text range, in screen pixels
fn first_rect(r: &IUIAutomationTextRange) -> Option<(f64, f64, f64, f64)> {
    // SAFETY: the SAFEARRAY comes from UI Automation, is read while locked, and is destroyed here
    unsafe {
        let sa = r.GetBoundingRectangles().ok()?;
        if sa.is_null() {
            return None;
        }
        let n = SafeArrayGetUBound(sa, 1).ok()? - SafeArrayGetLBound(sa, 1).ok()? + 1;
        let mut out = None;
        if n >= 4 {
            let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
            if SafeArrayAccessData(sa, &mut p).is_ok() {
                let v = std::slice::from_raw_parts(p as *const f64, n as usize);
                out = Some((v[0], v[1], v[2], v[3]));
                let _ = SafeArrayUnaccessData(sa);
            }
        }
        let _ = SafeArrayDestroy(sa);
        out
    }
}

/// the caret as the focused element's text pattern reports it: (x, top, bottom)
fn caret_uia(uia: &IUIAutomation) -> Option<(i32, i32, i32)> {
    // SAFETY: COM calls on interfaces obtained from UI Automation, on the thread that initialised COM
    unsafe {
        let el = uia.GetFocusedElement().ok()?;
        let pat: IUIAutomationTextPattern = el.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
        let sel = pat.GetSelection().ok()?;
        if sel.Length().ok()? < 1 {
            return None;
        }
        let r = sel.GetElement(0).ok()?;
        // A caret is an empty range, and programs disagree about its rectangle: some give none, and Chrome's address bar
        // gives a sliver at the *start of the box* wherever the caret is. The character before the caret always has an
        // honest rectangle (the caret is at its right edge), so that comes first. The empty range's own rectangle is
        // only used when there is no such character (the caret is at the start, or just after a line break).
        let before = r.Clone().ok()?;
        if before.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1).ok()? == -1 {
            let line_break = before.GetText(2).map(|t| String::from_utf16_lossy(&t).contains(['\r', '\n'])).unwrap_or(false);
            if !line_break {
                if let Some((l, t, w, h)) = first_rect(&before).filter(|r| r.3 > 0.0) {
                    return Some(((l + w) as i32, t as i32, (t + h) as i32));
                }
            }
        }
        if let Some((l, t, _, h)) = first_rect(&r).filter(|r| r.3 > 0.0) {
            return Some((l as i32, t as i32, (t + h) as i32));
        }
        let after = r.Clone().ok()?;
        if after.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, 1).ok()? == 1 {
            if let Some((l, t, _, h)) = first_rect(&after).filter(|r| r.3 > 0.0) {
                return Some((l as i32, t as i32, (t + h) as i32));
            }
        }
        None
    }
}

/// Whether the foreground window belongs to a browser engine (Chrome, Edge, Electron apps).
fn chromium_foreground() -> bool {
    // SAFETY: writes into a local buffer
    let class = unsafe {
        let mut buf = [0u16; 64];
        let n = GetClassNameW(GetForegroundWindow(), &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    };
    class.starts_with("Chrome_WidgetWin")
}

/// The caret as the system's caret accessibility object reports it (screen pixels: x, top, bottom). Chrome keeps this
/// one right, where its UI Automation text rectangles are not: once something has been using accessibility, the address
/// bar answers every text range with a sliver at the start of the box, wherever the caret is.
fn caret_msaa() -> Option<(i32, i32, i32)> {
    // SAFETY: COM calls on the thread that initialised COM; every out value is a local
    unsafe {
        let mut acc: Option<IAccessible> = None;
        AccessibleObjectFromWindow(GetForegroundWindow(), OBJID_CARET.0 as u32, &IAccessible::IID, &mut acc as *mut _ as *mut *mut core::ffi::c_void).ok()?;
        let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
        acc?.accLocation(&mut x, &mut y, &mut w, &mut h, &VARIANT::from(0i32)).ok()?;
        // a caret that was never placed is reported at the origin with no height
        (h > 0 && (x != 0 || y != 0)).then_some((x, y, y + h))
    }
}

/// The caret tracker thread: after each change of the suggestion box, finds out where the caret really is and has the
/// box move there, so the box follows the caret as you type.
pub fn track(requests: Receiver<()>) {
    let _com = Com::new();
    // SAFETY: COM is initialised for this thread
    let uia: Option<IUIAutomation> = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok() };
    let Some(uia) = uia else { return };
    // Browsers (Google Docs above all) report the caret a moment *after* a key was typed, so the first answer is often
    // the position before the letter just typed. It is asked again a few times, and the box moves when the answer does.
    const ASK_AT_MS: [u64; 4] = [0, 70, 180, 400];
    let mut again = false;
    loop {
        if !again && requests.recv().is_err() {
            return;
        }
        again = false;
        while requests.try_recv().is_ok() {}
        let mut waited = 0;
        for at in ASK_AT_MS {
            if at > waited {
                // a newer request (another key) starts the questions over
                match requests.recv_timeout(Duration::from_millis(at - waited)) {
                    Ok(()) => {
                        again = true;
                        break;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                waited = at;
            }
            let found = if chromium_foreground() { caret_msaa().or_else(|| caret_uia(&uia)) } else { caret_uia(&uia) };
            match found {
                Some((x, top, bottom)) => {
                    let moved = !CARET_OK.load(Ordering::Acquire) || CARET_X.load(Ordering::Relaxed) != x || CARET_TOP.load(Ordering::Relaxed) != top || CARET_BOTTOM.load(Ordering::Relaxed) != bottom;
                    CARET_X.store(x, Ordering::Relaxed);
                    CARET_TOP.store(top, Ordering::Relaxed);
                    CARET_BOTTOM.store(bottom, Ordering::Relaxed);
                    CARET_OK.store(true, Ordering::Release);
                    if moved {
                        super::overlay::reposition();
                    }
                }
                None => CARET_OK.store(false, Ordering::Release),
            }
        }
    }
}

/// The inspector thread: each request (a focus change, a click, a Tab) is answered with a verdict for the worker.
pub fn run(requests: Receiver<()>, worker: Sender<Ev>, excluded: Excluded) {
    let _com = Com::new();
    // SAFETY: COM is initialised for this thread
    let uia: Option<IUIAutomation> = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok() };
    while requests.recv().is_ok() {
        // wait for the burst of events a focus change makes, then look once
        std::thread::sleep(Duration::from_millis(40));
        while requests.try_recv().is_ok() {}
        // the count is read before looking: every focus event up to it is covered by this look
        let seen = super::hook::PENDING_SEQ.load(Ordering::Acquire);
        let v = decide(&look(uia.as_ref()), &excluded);
        if worker.send(Ev::Focus(v, seen)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(exe: &str) -> Facts {
        Facts { exe: exe.into(), ..Default::default() }
    }

    #[test]
    fn a_password_box_is_never_followed() {
        let ex = Excluded::new("");
        let f = Facts { win32_edit: true, win32_password: true, has_caret: true, ..facts("notepad.exe") };
        assert_eq!(decide(&f, &ex), Verdict { allowed: false, learn: false });
        let f = Facts { uia: Some(Uia { password: true, text_like: true }), ..facts("chrome.exe") };
        assert_eq!(decide(&f, &ex), Verdict { allowed: false, learn: false });
    }

    #[test]
    fn a_text_box_is_followed_and_learned_from_only_when_it_is_known_not_to_be_a_password_box() {
        let ex = Excluded::new("");
        let f = Facts { uia: Some(Uia { password: false, text_like: true }), ..facts("chrome.exe") };
        assert_eq!(decide(&f, &ex), Verdict { allowed: true, learn: true });
        // a caret but no answer from UI Automation: suggest, do not learn
        let f = Facts { has_caret: true, ..facts("legacy.exe") };
        assert_eq!(decide(&f, &ex), Verdict { allowed: true, learn: false });
        // a plain Edit control that is not a password box
        let f = Facts { win32_edit: true, has_caret: true, ..facts("notepad.exe") };
        assert_eq!(decide(&f, &ex), Verdict { allowed: true, learn: true });
    }

    #[test]
    fn where_there_is_no_text_box_nothing_is_followed() {
        let ex = Excluded::new("");
        assert!(!decide(&facts("explorer.exe"), &ex).allowed);
        let f = Facts { uia: Some(Uia { password: false, text_like: false }), ..facts("game.exe") };
        assert!(!decide(&f, &ex).allowed);
    }

    #[test]
    fn excluded_programs_are_skipped_whatever_the_case_and_the_users_file_adds_to_the_list() {
        let ex = Excluded::new("# my own\n  Secret.EXE \n\n");
        let f = Facts { uia: Some(Uia { password: false, text_like: true }), ..facts("KeePassXC.exe") };
        assert!(!decide(&f, &ex).allowed);
        let f = Facts { uia: Some(Uia { password: false, text_like: true }), ..facts("secret.exe") };
        assert!(!decide(&f, &ex).allowed);
        let f = Facts { uia: Some(Uia { password: false, text_like: true }), ..facts("kbsys.exe") };
        assert!(!decide(&f, &ex).allowed, "this program's own windows");
        let f = Facts { uia: Some(Uia { password: false, text_like: true }), ..facts("Keymind.exe") };
        assert!(!decide(&f, &ex).allowed, "the single program's own windows");
    }
}
