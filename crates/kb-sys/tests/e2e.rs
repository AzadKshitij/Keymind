//! The real thing, end to end, in this process: `kb_sys::SystemWide` started here (with an engine inside), real keyboard
//! events, a real Windows Edit control.
//!
//! It is `#[ignore]`d because it types into the live desktop for about fifteen seconds and needs the window to take the
//! focus: do not use the keyboard while it runs. Run it with
//!
//!     cargo test --release -p kb-sys --test e2e -- --ignored --nocapture
//!
//! Every key is checked against the foreground window first, so if something else takes the focus the test stops
//! instead of typing into it.
#![cfg(windows)]

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// accepted as typing by suggestions started with `KBSYS_TEST=1`
const TEST_MARK: usize = 0x4B42_5445;

struct Rig {
    main: HWND,
    normal: HWND,
    password: HWND,
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, m, w, l) },
    }
}

fn make_rig() -> Rig {
    let (tx, rx) = channel::<(isize, isize, isize)>();
    std::thread::spawn(move || unsafe {
        let hi = GetModuleHandleW(None).unwrap();
        let class = w!("KbSysTestWindow");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hi.into(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW).unwrap(), ..Default::default() };
        RegisterClassW(&wc);
        let main = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("kbsys end-to-end test (do not type)"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 200, 200, 600, 200, None, None, Some(hi.into()), None).unwrap();
        let edit = |y: i32, style: u32| {
            CreateWindowExW(WS_EX_CLIENTEDGE, w!("EDIT"), PCWSTR::null(), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style), 10, y, 560, 28, Some(main), None, Some(hi.into()), None).unwrap()
        };
        let normal = edit(10, ES_AUTOHSCROLL as u32);
        let password = edit(60, (ES_AUTOHSCROLL | ES_PASSWORD) as u32);
        tx.send((main.0 as isize, normal.0 as isize, password.0 as isize)).unwrap();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    let (m, n, p) = rx.recv().unwrap();
    Rig { main: HWND(m as *mut _), normal: HWND(n as *mut _), password: HWND(p as *mut _) }
}

fn text_of(h: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { SendMessageW(h, WM_GETTEXT, Some(WPARAM(buf.len())), Some(LPARAM(buf.as_mut_ptr() as isize))) }.0 as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn set_text(h: HWND, s: &str) {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    unsafe { SendMessageW(h, WM_SETTEXT, Some(WPARAM(0)), Some(LPARAM(v.as_ptr() as isize))) };
}

fn focus(rig: &Rig, h: HWND) {
    // a short Alt tap lets this process take the foreground; then wait until it really has it
    let alt = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_MENU, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } },
    };
    unsafe {
        SendInput(&[alt(false), alt(true)], std::mem::size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(rig.main);
    }
    let end = Instant::now() + Duration::from_secs(5);
    while unsafe { GetForegroundWindow() } != rig.main {
        assert!(Instant::now() < end, "the test window could not take the focus; nothing was typed");
        std::thread::sleep(Duration::from_millis(100));
        unsafe { let _ = SetForegroundWindow(rig.main); }
    }
    // SetFocus must run on the thread that owns the control
    unsafe {
        let tid = GetWindowThreadProcessId(rig.main, None);
        let me = windows::Win32::System::Threading::GetCurrentThreadId();
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(None);
        let _ = windows::Win32::System::Threading::AttachThreadInput(me, tid, true);
        let _ = SetFocus(Some(h));
        let _ = windows::Win32::System::Threading::AttachThreadInput(me, tid, false);
    }
    // the Alt tap above starts the window's menu mode, which would eat the first letter: leave it (not marked, so it is ignored)
    let esc = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_ESCAPE, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } },
    };
    assert_eq!(unsafe { GetForegroundWindow() }, rig.main);
    unsafe { SendInput(&[esc(false), esc(true)], std::mem::size_of::<INPUT>() as i32) };
    std::thread::sleep(Duration::from_millis(700)); // the inspector looks at the new box
}

fn press(rig: &Rig, vk: VIRTUAL_KEY) {
    assert_eq!(unsafe { GetForegroundWindow() }, rig.main, "the focus moved away; stopping before typing into another program");
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    let ev = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: TEST_MARK } },
    };
    unsafe { SendInput(&[ev(false), ev(true)], std::mem::size_of::<INPUT>() as i32) };
    std::thread::sleep(Duration::from_millis(45));
}

fn type_str(rig: &Rig, s: &str) {
    for c in s.chars() {
        match c {
            'a'..='z' => press(rig, VIRTUAL_KEY(c.to_ascii_uppercase() as u16)),
            'A'..='Z' => {
                // Shift down, key, Shift up (these are marked too, so the hook sees the modifier)
                let sh = |up: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_SHIFT, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: TEST_MARK } } };
                unsafe { SendInput(&[sh(false)], std::mem::size_of::<INPUT>() as i32) };
                press(rig, VIRTUAL_KEY(c as u16));
                unsafe { SendInput(&[sh(true)], std::mem::size_of::<INPUT>() as i32) };
            }
            ' ' => press(rig, VK_SPACE),
            other => panic!("the test does not type {other:?}"),
        }
    }
}

/// the grey text window: its title and where it is on screen (left, top, width, height)
fn ghost_window() -> Option<(String, (i32, i32, i32, i32))> {
    unsafe {
        let h = FindWindowW(w!("KbSysGhost"), PCWSTR::null()).ok()?;
        if !IsWindowVisible(h).as_bool() {
            return None;
        }
        let mut buf = [0u16; 128];
        let n = GetWindowTextW(h, &mut buf);
        let mut r = windows::Win32::Foundation::RECT::default();
        GetWindowRect(h, &mut r).ok()?;
        Some((String::from_utf16_lossy(&buf[..n.max(0) as usize]), (r.left, r.top, r.right - r.left, r.bottom - r.top)))
    }
}

/// where the real caret of `edit` is on screen: (left, top, bottom)
fn caret_of(edit: HWND) -> (i32, i32, i32) {
    unsafe {
        let tid = GetWindowThreadProcessId(edit, None);
        let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(tid, &mut gui).expect("the caret");
        let mut p = windows::Win32::Foundation::POINT { x: gui.rcCaret.left, y: gui.rcCaret.top };
        let mut q = windows::Win32::Foundation::POINT { x: gui.rcCaret.left, y: gui.rcCaret.bottom };
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(gui.hwndCaret, &mut p);
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(gui.hwndCaret, &mut q);
        (p.x, p.y, q.y)
    }
}

/// `KBSYS_SHOT=<file.bmp>`: saves a picture of the test window as it is on screen now (it is in front, so the box and the
/// grey text over it are in it). Only the test's own window is copied, nothing else on the screen.
fn save_shot(rig: &Rig, name: &str) {
    use windows::Win32::Graphics::Gdi::*;
    let Some(dir) = std::env::var_os("KBSYS_SHOT") else { return };
    unsafe {
        let mut r = windows::Win32::Foundation::RECT::default();
        GetWindowRect(rig.main, &mut r).unwrap();
        let (x, y, w, h) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old = SelectObject(mem, bmp.into());
        let _ = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
        let px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
        let mut out = Vec::new();
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&((54 + px.len()) as u32).to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&(-h).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&[0u8; 24]);
        out.extend_from_slice(px);
        let _ = std::fs::write(std::path::Path::new(&dir).join(name), out);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
    }
}

fn overlay_text() -> Option<String> {
    unsafe {
        let h = FindWindowW(w!("KbSysOverlay"), PCWSTR::null()).ok()?;
        if !IsWindowVisible(h).as_bool() {
            return None;
        }
        let mut buf = [0u16; 128];
        let n = GetWindowTextW(h, &mut buf);
        Some(String::from_utf16_lossy(&buf[..n.max(0) as usize]))
    }
}

fn wait_for<T>(what: &str, secs: u64, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// starts the suggestions (one copy per process, so these tests run one at a time: `--ignored --test-threads=1`),
/// runs `f` against a real window, and always removes the hooks again
fn with_rig(more_suggestions: bool, more_words: bool, f: impl FnOnce(&Rig)) {
    let data = std::env::temp_dir().join(format!("kbsys_e2e_{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    // SAFETY: set before the library starts and before any other thread reads them
    unsafe {
        std::env::set_var("KBSYS_TEST", "1");
        std::env::set_var("KB_DATA_DIR", &data);
        std::env::set_var("KB_LEXICON", data.join("user_lexicon.txt"));
    }
    let sys = kb_sys::SystemWide::start(kb_sys::Options { autocorrect: true, more_suggestions, ghost_text: true, more_words, embedded: true }).expect("start the suggestions");
    std::thread::sleep(Duration::from_secs(2)); // the engine loads

    let rig = make_rig();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&rig)));
    unsafe { let _ = PostMessageW(Some(rig.main), WM_CLOSE, WPARAM(0), LPARAM(0)); }
    sys.stop();
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

#[test]
#[ignore = "types into the live desktop; run by hand with --ignored --test-threads=1"]
fn suggestions_corrections_and_password_boxes_in_a_real_text_box() {
    with_rig(false, false, scenarios);
}

#[test]
#[ignore = "types into the live desktop; run by hand with --ignored --test-threads=1"]
fn three_suggestions_are_chosen_with_down_and_taken_with_tab() {
    with_rig(true, false, |rig| {
        focus(rig, rig.normal);
        type_str(rig, "see you tomo");
        let first = wait_for("the first suggestion", 15, || overlay_text().filter(|t| t.starts_with("tomo|")));
        assert_eq!(first, "tomo|rrow", "the engine's own choice is chosen to begin with");
        // the other suggestions arrive a moment later; Down is only kept from the box once the list shows
        std::thread::sleep(Duration::from_secs(1));
        press(rig, VK_DOWN);
        let second = wait_for("the second suggestion to be chosen", 5, || overlay_text().filter(|t| t.starts_with("tomo|") && *t != first));
        press(rig, VK_TAB);
        std::thread::sleep(Duration::from_secs(1));
        let suffix = second.trim_start_matches("tomo|");
        assert_eq!(text_of(rig.normal), format!("see you tomo{suffix}"), "Tab takes the chosen row, and Down never reached the box");
        // with nothing listed, Down is an ordinary key again
        assert_eq!(overlay_text(), None);
    });
}

#[test]
#[ignore = "types into the live desktop; run by hand with --ignored --test-threads=1"]
fn a_phrase_is_taken_one_word_at_a_time_with_tab() {
    with_rig(false, true, |rig| {
        focus(rig, rig.normal);
        type_str(rig, "please let me kn");
        // the engine goes on past the word being typed ("ow if") because it is sure enough of both
        let shown = wait_for("the phrase", 15, || overlay_text().filter(|t| t.starts_with("kn|")));
        assert_eq!(shown, "kn|ow if");
        assert_eq!(wait_for("the ghost text", 5, || ghost_window()).0, "ghost|ow if");
        press(rig, VK_TAB);
        wait_for("the first word", 5, || (text_of(rig.normal) == "please let me know").then_some(()));
        // what is left stays in grey, right after the caret
        let (title, (gx, gy, _, gh)) = wait_for("the rest in grey", 5, || ghost_window().filter(|(t, _)| t == "ghost| if"));
        let (cx, ctop, cbottom) = caret_of(rig.normal);
        assert_eq!((gx, gy, gh), (cx + 1, ctop, cbottom - ctop), "{title}: the rest sits right after the caret");
        press(rig, VK_TAB);
        wait_for("the second word", 5, || (text_of(rig.normal) == "please let me know if").then_some(()));
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(overlay_text(), None);
        assert_eq!(ghost_window(), None, "nothing is left to take");
        assert_eq!(text_of(rig.normal), "please let me know if", "no Tab character got in");
    });
}

fn scenarios(rig: &Rig) {
    // 1. an ordinary box: a suggestion appears, and Tab takes it without putting a Tab character in
    focus(rig, rig.normal);
    type_str(rig, "see you tomo");
    let shown = wait_for("the suggestion box", 15, || overlay_text().filter(|t| t.starts_with("tomo|")));
    assert_eq!(shown, "tomo|rrow");
    // the grey text sits right after the caret, as tall as the caret
    let (title, (gx, gy, _, gh)) = wait_for("the ghost text", 5, || ghost_window()).clone();
    let (cx, ctop, cbottom) = caret_of(rig.normal);
    save_shot(rig, "ghost.bmp");
    assert_eq!(title, "ghost|rrow");
    assert_eq!((gx, gy, gh), (cx + 1, ctop, cbottom - ctop), "the ghost text is right after the caret");
    press(rig, VK_TAB);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(text_of(rig.normal), "see you tomorrow", "Tab should finish the word (overlay now: {:?})", overlay_text());
    assert_eq!(ghost_window(), None, "the grey text goes when the word is taken");

    // 2. a misspelt word is corrected at the space, and one Backspace puts it back
    set_text(rig.normal, "");
    focus(rig, rig.normal);
    type_str(rig, "I will be there tomorow ");
    wait_for("the correction", 15, || (text_of(rig.normal) == "I will be there tomorrow ").then_some(()));
    press(rig, VK_BACK);
    wait_for("the undo", 5, || (text_of(rig.normal) == "I will be there tomorow ").then_some(()));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(text_of(rig.normal), "I will be there tomorow ", "the Backspace must undo the correction exactly once");

    // 3. a password box: no box, no help, nothing touched
    focus(rig, rig.password);
    type_str(rig, "see you tomo");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(overlay_text(), None, "a suggestion box must never appear over a password box");
    assert_eq!(text_of(rig.password), "see you tomo");
    type_str(rig, "rrow tomorow ");
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(text_of(rig.password), "see you tomorrow tomorow ", "a password box is not corrected");
}
