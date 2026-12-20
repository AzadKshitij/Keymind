//! Typing into the program that has the focus, with `SendInput`.
//!
//! Characters go in as Unicode events, so they come out right whatever the keyboard layout is. Our own events carry
//! [`MARK`] in `dwExtraInfo` (and Windows flags them as injected), so the hook never mistakes them for the user.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_BACK, VK_DOWN, VK_TAB, VK_UP,
};

/// marks events sent by this program ("KBSY")
pub const MARK: usize = 0x4B42_5359;

fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: MARK } } }
}

fn tap(vk: VIRTUAL_KEY, out: &mut Vec<INPUT>) {
    out.push(key(vk, 0, KEYBD_EVENT_FLAGS(0)));
    out.push(key(vk, 0, KEYEVENTF_KEYUP));
}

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

/// press Backspace `delete` times and then type `insert`, as one batch so nothing the user types lands in between
pub fn replace(delete: usize, insert: &str) {
    let v = events(delete, insert);
    if v.is_empty() {
        return;
    }
    // SAFETY: `v` is a valid slice of INPUT, and the size is that of one INPUT
    unsafe {
        SendInput(&v, std::mem::size_of::<INPUT>() as i32);
    }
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
        assert_eq!(k(1).dwFlags, KEYEVENTF_KEYUP);
        assert_eq!(k(4).wScan, 'a' as u16);
        assert_eq!(k(4).dwFlags, KEYEVENTF_UNICODE);
        assert_eq!(k(7).wScan, 'b' as u16);
        assert!(v.iter().all(|e| unsafe { e.Anonymous.ki.dwExtraInfo } == MARK));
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
