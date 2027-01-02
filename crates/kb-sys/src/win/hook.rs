//! Watching the keyboard and mouse of the whole system.
//!
//! A low-level hook runs *inside the typing path of every program*, and Windows drops hooks that are slow, so the
//! callbacks here do almost nothing: they turn the event into a [`Key`], put it on a channel for the worker thread, and
//! answer one question synchronously: should this key be kept from the program (Tab that accepts a suggestion,
//! Backspace that undoes a correction)? Those two answers are read from atomic flags the worker keeps up to date.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU16, AtomicU64, Ordering};
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::Ev;
use super::inject::MARK;
use crate::brain::Key;

/// set by the worker: Tab would accept the suggestion now
pub static TAB_SWALLOW: AtomicBool = AtomicBool::new(false);
/// set by the worker: Up and Down would choose among the listed suggestions now
pub static NAV_SWALLOW: AtomicBool = AtomicBool::new(false);
/// set by the worker: Backspace would undo the last correction now
pub static UNDO_SWALLOW: AtomicBool = AtomicBool::new(false);
/// where the user last clicked (screen coordinates), the best guess for the caret in programs that do not report one
pub static LAST_CLICK_X: AtomicI32 = AtomicI32::new(0);
pub static LAST_CLICK_Y: AtomicI32 = AtomicI32::new(0);

/// counts the times the focus may have moved; the inspector reports the count its answer is good for
pub static PENDING_SEQ: AtomicU64 = AtomicU64::new(0);
/// counts real user input (key presses, clicks, focus changes). A fix is only injected when this has not changed
/// since the space was typed: any typing after the space makes the correction stale.
pub static INPUT_SEQ: AtomicU64 = AtomicU64::new(0);

/// the current user-input counter
pub fn input_seq() -> u64 {
    INPUT_SEQ.load(Ordering::Acquire)
}

/// note a real user input event (our own injected events are marked and never counted)
fn note_input() {
    INPUT_SEQ.fetch_add(1, Ordering::AcqRel);
}

// the channels are set when the hooks start and cleared when they end, so that the library can be started again
static TX: Mutex<Option<Sender<Ev>>> = Mutex::new(None);
static INSPECT: Mutex<Option<Sender<()>>> = Mutex::new(None);
/// the Tab / Backspace whose key-down was kept back, so that its key-up is too
static TAB_HELD: AtomicBool = AtomicBool::new(false);
static BACK_HELD: AtomicBool = AtomicBool::new(false);
/// the Up or Down (its key code) whose key-down was kept back, 0 for none
static NAV_HELD: AtomicU16 = AtomicU16::new(0);
/// events marked with this are accepted as typing even though they are injected (end-to-end tests only)
const TEST_MARK: usize = 0x4B42_5445;
/// `KBSYS_TEST=1` was set when the hooks started
static TEST_MODE: AtomicBool = AtomicBool::new(false);

fn test_mode() -> bool {
    TEST_MODE.load(Ordering::Relaxed)
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// forget everything a previous run left behind: the channels and the flags
pub fn reset() {
    *locked(&TX) = None;
    *locked(&INSPECT) = None;
    for f in [&TAB_SWALLOW, &NAV_SWALLOW, &UNDO_SWALLOW, &TAB_HELD, &BACK_HELD, &TEST_MODE] {
        f.store(false, Ordering::Release);
    }
    NAV_HELD.store(0, Ordering::Release);
    PENDING_SEQ.store(0, Ordering::Release);
    LAST_CLICK_X.store(0, Ordering::Relaxed);
    LAST_CLICK_Y.store(0, Ordering::Relaxed);
}

fn send(k: Key) {
    if let Some(tx) = locked(&TX).as_ref() {
        let _ = tx.send(Ev::Key(k, input_seq()));
    }
}

/// the focus may have moved to another box: follow nothing until the inspector has looked at it
fn pending() {
    let n = PENDING_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
    if let Some(tx) = locked(&TX).as_ref() {
        let _ = tx.send(Ev::Pending(n));
    }
    if let Some(tx) = locked(&INSPECT).as_ref() {
        let _ = tx.send(());
    }
}

fn down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: plain query
    unsafe { GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0 }
}

/// the character(s) the key types with the current layout and modifiers; empty for keys that type nothing
fn chars_of(vk: u32, scan: u32) -> Vec<char> {
    let mut state = [0u8; 256];
    let set = |state: &mut [u8; 256], vk: VIRTUAL_KEY, on: bool| {
        if on {
            state[vk.0 as usize] = 0x80;
        }
    };
    let shift = down(VK_SHIFT);
    let ctrl = down(VK_CONTROL);
    let alt = down(VK_MENU);
    set(&mut state, VK_SHIFT, shift);
    set(&mut state, VK_LSHIFT, down(VK_LSHIFT));
    set(&mut state, VK_RSHIFT, down(VK_RSHIFT));
    set(&mut state, VK_CONTROL, ctrl);
    set(&mut state, VK_LCONTROL, down(VK_LCONTROL));
    set(&mut state, VK_MENU, alt);
    set(&mut state, VK_LMENU, down(VK_LMENU));
    set(&mut state, VK_RMENU, down(VK_RMENU));
    // SAFETY: plain queries and a conversion into a local buffer
    unsafe {
        if GetKeyState(VK_CAPITAL.0 as i32) & 1 != 0 {
            state[VK_CAPITAL.0 as usize] = 1;
        }
        let tid = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let hkl = GetKeyboardLayout(tid);
        let mut buf = [0u16; 8];
        // flag 4: leave the keyboard's dead-key state alone, so asking never changes what the program will type
        let n = ToUnicodeEx(vk, scan, &state, &mut buf, 4, Some(hkl));
        if n <= 0 {
            return Vec::new();
        }
        String::from_utf16_lossy(&buf[..n as usize]).chars().collect()
    }
}

/// layouts of languages written with an input method editor: the keys are not the text, so we do not follow them
fn ime_layout() -> bool {
    // SAFETY: plain queries
    unsafe {
        let tid = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let lang = (GetKeyboardLayout(tid).0 as usize & 0x3ff) as u32;
        matches!(lang, 0x04 | 0x11 | 0x12) // Chinese, Japanese, Korean
    }
}

/// what to do with a key press; true keeps the key from the program
fn on_key_down(k: &KBDLLHOOKSTRUCT) -> bool {
    let vk = VIRTUAL_KEY(k.vkCode as u16);
    let ctrl = down(VK_CONTROL);
    let alt = down(VK_MENU);
    let win = down(VK_LWIN) || down(VK_RWIN);
    let plain = !ctrl && !alt && !win;
    match vk {
        VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN | VK_CAPITAL | VK_NUMLOCK | VK_SCROLL => false,
        VK_TAB => {
            if plain && !down(VK_SHIFT) && TAB_SWALLOW.load(Ordering::Acquire) {
                TAB_HELD.store(true, Ordering::Release);
                send(Key::Tab { swallowed: true });
                return true;
            }
            pending(); // Tab often moves the focus to another box
            false
        }
        VK_BACK => {
            if plain && !down(VK_SHIFT) && UNDO_SWALLOW.load(Ordering::Acquire) {
                BACK_HELD.store(true, Ordering::Release);
                send(Key::Backspace { swallowed: true });
                return true;
            }
            if plain { send(Key::Backspace { swallowed: false }) } else { send(Key::Reset) }
            false
        }
        VK_UP | VK_DOWN => {
            if plain && !down(VK_SHIFT) && NAV_SWALLOW.load(Ordering::Acquire) {
                NAV_HELD.store(vk.0, Ordering::Release);
                send(Key::Nav { down: vk == VK_DOWN, swallowed: true });
                return true;
            }
            send(Key::Reset); // the caret moves
            false
        }
        VK_ESCAPE => {
            send(Key::Escape);
            false
        }
        _ => {
            if !plain && !(ctrl && alt && !win) {
                // a shortcut (Ctrl+V, Alt+Tab, Win+...) may change the text or the focus in ways we cannot follow
                send(Key::Reset);
                return false;
            }
            if ime_layout() {
                return false;
            }
            let cs = chars_of(k.vkCode, k.scanCode);
            if cs.is_empty() {
                // an arrow, Home, Enter, Delete, a function key...: the caret may have moved
                send(Key::Reset);
            } else {
                for c in cs {
                    if c == '\r' || c == '\n' || c == '\u{1b}' || c.is_control() {
                        send(Key::Reset);
                    } else {
                        send(Key::Char(c));
                    }
                }
            }
            false
        }
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lParam points to a KBDLLHOOKSTRUCT that lives for the call
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        let injected = k.flags.0 & LLKHF_INJECTED.0 != 0;
        let ours = k.dwExtraInfo == MARK;
        let counts = !ours && (!injected || (test_mode() && k.dwExtraInfo == TEST_MARK));
        if counts {
            let msg = wp.0 as u32;
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                note_input();
                if on_key_down(k) {
                    return LRESULT(1);
                }
            } else if msg == WM_KEYUP || msg == WM_SYSKEYUP {
                let vk = k.vkCode as u16;
                if ((vk == VK_UP.0 || vk == VK_DOWN.0) && NAV_HELD.compare_exchange(vk, 0, Ordering::AcqRel, Ordering::Acquire).is_ok())
                    || (vk == VK_TAB.0 && TAB_HELD.swap(false, Ordering::AcqRel)) || (vk == VK_BACK.0 && BACK_HELD.swap(false, Ordering::AcqRel)) {
                    return LRESULT(1);
                }
            }
        }
    }
    // SAFETY: passing the call on unchanged
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let msg = wp.0 as u32;
        if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN {
            note_input();
            // SAFETY: for HC_ACTION, lParam points to a MSLLHOOKSTRUCT that lives for the call
            let m = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
            LAST_CLICK_X.store(m.pt.x, Ordering::Relaxed);
            LAST_CLICK_Y.store(m.pt.y, Ordering::Relaxed);
            // the caret moves: whatever was typed before the click no longer leads up to it
            send(Key::Reset);
            pending();
        }
    }
    // SAFETY: passing the call on unchanged
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

unsafe extern "system" fn focus_proc(_h: HWINEVENTHOOK, event: u32, _hwnd: HWND, _id_object: i32, _id_child: i32, _thread: u32, _time: u32) {
    // a window switch: a correction meant for the old window must never be typed into the new one
    if event == EVENT_SYSTEM_FOREGROUND {
        note_input();
    }
    pending();
}

const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const EVENT_OBJECT_FOCUS: u32 = 0x8005;

/// Installs the hooks and runs this thread's message loop until `WM_QUIT`; the hooks are removed again when it ends.
/// Reports the thread id (to post `WM_QUIT` to), or what went wrong if the hooks could not be set.
pub fn run(tx: Sender<Ev>, inspect_tx: Sender<()>, ready: Sender<Result<u32, String>>) {
    TEST_MODE.store(std::env::var_os("KBSYS_TEST").is_some_and(|v| v == "1"), Ordering::Release);
    *locked(&TX) = Some(tx);
    *locked(&INSPECT) = Some(inspect_tx);
    // SAFETY: standard hook set-up; the callbacks above match the required signatures
    unsafe {
        let module = GetModuleHandleW(None).ok().map(|m| m.into());
        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), module, 0);
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0);
        let (kb, mouse) = match (kb, mouse) {
            (Ok(a), Ok(b)) => (a, b),
            (a, b) => {
                let msg = format!("could not install the keyboard hook: {:?} {:?}", a.as_ref().err(), b.as_ref().err());
                if let Ok(h) = a {
                    let _ = UnhookWindowsHookEx(h);
                }
                if let Ok(h) = b {
                    let _ = UnhookWindowsHookEx(h);
                }
                *locked(&TX) = None;
                *locked(&INSPECT) = None;
                let _ = ready.send(Err(msg));
                return;
            }
        };
        let w1 = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(focus_proc), 0, 0, 0);
        let w2 = SetWinEventHook(EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS, None, Some(focus_proc), 0, 0, 0);
        // make sure this thread has a message queue before anyone is told to post to it
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
        let tid = windows::Win32::System::Threading::GetCurrentThreadId();
        let _ = ready.send(Ok(tid));
        // GetMessageW answers -1 on an error, which must end the loop as well as 0 (WM_QUIT)
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = UnhookWindowsHookEx(kb);
        let _ = UnhookWindowsHookEx(mouse);
        if !w1.is_invalid() {
            let _ = UnhookWinEvent(w1);
        }
        if !w2.is_invalid() {
            let _ = UnhookWinEvent(w2);
        }
    }
    reset();
}
