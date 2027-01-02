//! Typing into the program that has the focus, with `SendInput`.
//!
//! Characters go in as Unicode events, so they come out right whatever the keyboard layout is. Our own events carry
//! [`MARK`] in `dwExtraInfo` (and Windows flags them as injected), so the hook never mistakes them for the user.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_BACK, VK_DOWN,
    VK_LEFT, VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};

/// marks events sent by this program ("KBSY")
pub const MARK: usize = 0x4B42_5359;

fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: MARK } } }
}

/// A real key press, with the scan code a keyboard would send. Browsers build the DOM event's `code` from it, and web
/// editors such as Google Docs can ignore a Backspace that has none.
fn tap(vk: VIRTUAL_KEY, out: &mut Vec<INPUT>) {
    // SAFETY: a plain table lookup
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    let ext = if matches!(vk, VK_UP | VK_DOWN | VK_LEFT) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    out.push(key(vk, scan, ext));
    out.push(key(vk, scan, ext | KEYEVENTF_KEYUP));
}

/// Programs built on a browser engine (Chrome, Edge, Electron apps, Firefox) hand keys to a web page that handles them
/// asynchronously; a whole word's worth of Backspaces arriving in one burst is not always counted in full (Google Docs
/// turned "expeted" into "eexpected"). They get the keys one at a time instead.
fn paced_target() -> bool {
    let mut buf = [0u16; 64];
    // SAFETY: writes into a local buffer
    let n = unsafe { GetClassNameW(GetForegroundWindow(), &mut buf) };
    let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    class.starts_with("Chrome_WidgetWin") || class.starts_with("MozillaWindowClass")
}

/// pause between keys for a paced program
const PACE: std::time::Duration = std::time::Duration::from_millis(6);

/// the events that press Backspace `delete` times, then type `insert`
pub fn events(delete: usize, insert: &str) -> Vec<INPUT> {
    let mut v = Vec::with_capacity(delete * 2 + insert.len() * 2);
    for _ in 0..delete {
        tap(VK_BACK, &mut v);
    }
    for c in insert.chars() {
        if c == '\t' {
            tap(VK_TAB, &mut v);
            continue;
        }
        let mut buf = [0u16; 2];
        for unit in c.encode_utf16(&mut buf) {
            v.push(key(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE));
            v.push(key(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
    }
    v
}

/// press Up or Down once, for a program the hook kept the key from
pub fn arrow(down: bool) {
    let mut v = Vec::with_capacity(2);
    tap(if down { VK_DOWN } else { VK_UP }, &mut v);
    // SAFETY: `v` is a valid slice of INPUT, and the size is that of one INPUT
    unsafe {
        SendInput(&v, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Press and release a key as its own group of events.
fn tapped(vk: VIRTUAL_KEY) -> Vec<INPUT> {
    let mut v = Vec::with_capacity(2);
    tap(vk, &mut v);
    v
}

/// The groups of events (each sent on its own) that replace the `delete` characters before the caret with `insert` by
/// *selecting* them (Shift+Left) and typing over the selection.
///
/// Web editors treat a Backspace that comes right after one of their own automatic changes as "undo that change": Google
/// Docs capitalises the first letter of a sentence when the space is typed, so the first Backspace of a correction only
/// took the capital back and the word was left with its first letter ("expeted " became "eexpected "). Typing over a
/// selection is not a Backspace, so there is nothing to undo.
fn select_and_type(delete: usize, insert: &str) -> Vec<Vec<INPUT>> {
    // SAFETY: a plain table lookup
    let shift_scan = unsafe { MapVirtualKeyW(VK_SHIFT.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    let mut groups = vec![vec![key(VK_SHIFT, shift_scan, KEYBD_EVENT_FLAGS(0))]];
    for _ in 0..delete {
        groups.push(tapped(VK_LEFT));
    }
    groups.push(vec![key(VK_SHIFT, shift_scan, KEYEVENTF_KEYUP)]);
    groups.extend(events(0, insert).chunks_exact(2).map(|p| p.to_vec()));
    groups
}

/// the foreground window as a plain handle value
pub fn foreground_window() -> isize {
    // SAFETY: a plain query
    unsafe { GetForegroundWindow().0 as isize }
}

/// true when the user has not typed, clicked or switched windows since `mark` was taken, and the window is still the
/// one the correction was meant for
fn still_valid(mark: u64, window: isize) -> bool {
    crate::win::hook::input_seq() == mark && foreground_window() == window
}

/// press Backspace `delete` times and then type `insert`: as one batch so nothing the user types lands in between, or,
/// for programs that cannot take it that fast (see [`paced_target`]), one key at a time
pub fn replace(delete: usize, insert: &str) {
    let mark = crate::win::hook::input_seq();
    let window = foreground_window();
    let _ = replace_checked(delete, insert, mark, window);
}

/// Like [`replace`], but only carries it out while nothing has changed since `mark` and the foreground window is still
/// `window`. A correction that the user has already typed past is dropped instead of corrupting the text. Returns
/// false when it was dropped (or when `SendInput` refused the events); the caller should then forget what it thought
/// the text was.
pub fn replace_checked(delete: usize, insert: &str, mark: u64, window: isize) -> bool {
    let v = events(delete, insert);
    if v.is_empty() {
        return true;
    }
    if !still_valid(mark, window) {
        return false;
    }
    if paced_target() {
        // A correction replaces the word by selecting it (Shift+Left) and typing over the selection. That has no
        // Backspace in it, so it can go in one batch: the browser sees the keys in order and the user has no gap to
        // type into. Only a pure deletion (plain Backspaces) still needs one key at a time.
        if !insert.is_empty() {
            let all: Vec<INPUT> = if delete > 0 {
                select_and_type(delete, insert).into_iter().flatten().collect()
            } else {
                v
            };
            if !still_valid(mark, window) {
                return false;
            }
            // SAFETY: `all` is a valid slice of INPUT, and the size is that of one INPUT
            let sent = unsafe { SendInput(&all, std::mem::size_of::<INPUT>() as i32) };
            return sent as usize == all.len();
        }
        let groups: Vec<Vec<INPUT>> = v.chunks_exact(2).map(|p| p.to_vec()).collect();
        let n = groups.len();
        for (i, g) in groups.into_iter().enumerate() {
            if !still_valid(mark, window) {
                return false;
            }
            // SAFETY: `g` is a valid slice of INPUT, and the size is that of one INPUT
            let sent = unsafe { SendInput(&g, std::mem::size_of::<INPUT>() as i32) };
            if sent as usize != g.len() {
                return false;
            }
            if i + 1 < n {
                std::thread::sleep(PACE);
            }
        }
        return true;
    }
    if !still_valid(mark, window) {
        return false;
    }
    // SAFETY: `v` is a valid slice of INPUT, and the size is that of one INPUT
    let sent = unsafe { SendInput(&v, std::mem::size_of::<INPUT>() as i32) };
    sent as usize == v.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replacement_is_backspaces_then_characters_each_pressed_and_released() {
        let v = events(2, "ab");
        assert_eq!(v.len(), 2 * 2 + 2 * 2);
        // SAFETY: every event was built as a keyboard event
        let k = |i: usize| unsafe { v[i].Anonymous.ki };
        assert_eq!(k(0).wVk, VK_BACK);
        assert_eq!(k(0).wScan, 0x0E, "a real Backspace has its scan code");
        assert_eq!(k(1).dwFlags, KEYEVENTF_KEYUP);
        assert_eq!(k(4).wScan, 'a' as u16);
        assert_eq!(k(4).dwFlags, KEYEVENTF_UNICODE);
        assert_eq!(k(7).wScan, 'b' as u16);
        assert!(v.iter().all(|e| unsafe { e.Anonymous.ki.dwExtraInfo } == MARK));
    }

    #[test]
    fn a_correction_for_a_browser_selects_the_word_and_types_over_it() {
        let g = select_and_type(2, "ab");
        // Shift down, Left x2, Shift up, then 'a' and 'b'
        assert_eq!(g.len(), 1 + 2 + 1 + 2);
        // SAFETY: every event was built as a keyboard event
        let k = |i: usize, j: usize| unsafe { g[i][j].Anonymous.ki };
        assert_eq!(k(0, 0).wVk, VK_SHIFT);
        assert_eq!(k(1, 0).wVk, VK_LEFT);
        assert_eq!(k(3, 0).dwFlags, KEYEVENTF_KEYUP);
        assert_eq!(k(4, 0).wScan, 'a' as u16);
        assert!(g.iter().flatten().all(|e| unsafe { e.Anonymous.ki.dwExtraInfo } == MARK));
    }

    #[test]
    fn a_replacement_whose_guard_has_moved_on_never_calls_send_input() {
        // an impossible input mark: the call must bail out before touching the keyboard
        assert!(!replace_checked(2, "ab", u64::MAX, foreground_window()));
    }

    #[test]
    fn characters_outside_the_basic_plane_go_in_as_two_units_and_tab_as_a_key() {
        let v = events(0, "😀");
        assert_eq!(v.len(), 4);
        let v = events(0, "\t");
        assert_eq!(unsafe { v[0].Anonymous.ki.wVk }, VK_TAB);
        assert!(events(0, "").is_empty());
    }
}
