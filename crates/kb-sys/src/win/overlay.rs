//! The small suggestion box that floats next to the caret in whatever program is being typed in.
//!
//! It is a topmost popup that never takes the focus and lets mouse clicks fall through to the program underneath, drawn
//! with GDI so it costs next to nothing. It runs on its own thread; the worker only posts it "show this" and "hide".

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::Sender;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use super::focus::{CARET_BOTTOM, CARET_OK, CARET_TOP, CARET_X, FALLBACK_BOTTOM, FALLBACK_TOP, FALLBACK_X};

const WM_SHOW: u32 = WM_APP + 1;
const WM_HIDE: u32 = WM_APP + 2;
const WM_MOVE_TO_CARET: u32 = WM_APP + 3;
const WM_GHOST_OFF: u32 = WM_APP + 4;

static OVERLAY: AtomicIsize = AtomicIsize::new(0);
static PENDING: Mutex<Option<(String, Vec<String>, usize)>> = Mutex::new(None);
static DRAW: Mutex<Option<Draw>> = Mutex::new(None);
/// the ghost text: a second window that draws the chosen suggestion in grey right after the caret
static GHOST: AtomicIsize = AtomicIsize::new(0);
static GHOST_ON: AtomicBool = AtomicBool::new(true);
/// the size of the picture the ghost window shows now, `None` while it is hidden
static GHOST_SIZE: Mutex<Option<(i32, i32)>> = Mutex::new(None);

#[derive(Clone)]
struct Draw {
    prefix: String,
    /// one row for each suggestion (what Tab would add), and the chosen one
    items: Vec<(String, i32)>,
    sel: usize,
    pad: i32,
    prefix_w: i32,
    /// the height of one row
    row_h: i32,
    w: i32,
    h: i32,
    dpi: u32,
    /// the system is in dark mode (read each time the box is shown, so a change of theme is followed)
    dark: bool,
}

/// forget everything a previous run left behind
pub fn reset() {
    OVERLAY.store(0, Ordering::Release);
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *DRAW.lock().unwrap_or_else(|e| e.into_inner()) = None;
    GHOST.store(0, Ordering::Release);
    GHOST_ON.store(true, Ordering::Release);
    *GHOST_SIZE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// the grey text after the caret on or off; takes effect with the next suggestion (off: at once)
pub fn set_ghost(on: bool) {
    GHOST_ON.store(on, Ordering::Release);
    if !on {
        if let Some(h) = hwnd() {
            // SAFETY: posting to a window of this process
            unsafe {
                let _ = PostMessageW(Some(h), WM_GHOST_OFF, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn hwnd() -> Option<HWND> {
    let p = OVERLAY.load(Ordering::Acquire);
    (p != 0).then(|| HWND(p as *mut _))
}

/// show the box with `prefix` (already typed) and one row for each of `items` (what Tab would add), the `sel`ected one
/// marked; callable from any thread
pub fn show(prefix: &str, items: &[String], sel: usize) {
    *PENDING.lock().unwrap() = Some((prefix.to_string(), items.to_vec(), sel.min(items.len().saturating_sub(1))));
    if let Some(h) = hwnd() {
        // SAFETY: posting to a window of this process
        unsafe {
            let _ = PostMessageW(Some(h), WM_SHOW, WPARAM(0), LPARAM(0));
        }
    }
}

/// the caret moved (or was found): put the box where the caret is now
pub fn reposition() {
    if let Some(h) = hwnd() {
        // SAFETY: posting to a window of this process
        unsafe {
            let _ = PostMessageW(Some(h), WM_MOVE_TO_CARET, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn hide() {
    *PENDING.lock().unwrap() = None;
    if let Some(h) = hwnd() {
        // SAFETY: posting to a window of this process
        unsafe {
            let _ = PostMessageW(Some(h), WM_HIDE, WPARAM(0), LPARAM(0));
        }
    }
}

/// where the box goes: above the caret, flipped below it when there is no room above, and kept inside the screen
pub fn place(caret_top: i32, caret_bottom: i32, caret_x: i32, w: i32, h: i32, work: (i32, i32, i32, i32)) -> (i32, i32) {
    let (left, top, right, bottom) = work;
    let gap = 4;
    let mut y = caret_top - h - gap;
    if y < top {
        y = caret_bottom + gap;
    }
    let y = y.clamp(top, (bottom - h).max(top));
    let x = caret_x.clamp(left, (right - w).max(left));
    (x, y)
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn extent(dc: HDC, s: &str) -> i32 {
    let mut size = SIZE::default();
    // SAFETY: measuring into a local
    unsafe {
        let _ = GetTextExtentPoint32W(dc, &wide(s), &mut size);
    }
    size.cx
}

/// how wide `s` is in `font`
fn text_width(dc: HDC, font: &HFONT, s: &str) -> i32 {
    // SAFETY: selects a font for a measurement and puts the old one back
    unsafe {
        let old = SelectObject(dc, (*font).into());
        let w = extent(dc, s);
        SelectObject(dc, old);
        w
    }
}

fn make_font(dpi: u32, bold: bool, points: i32) -> HFONT {
    let height = -(points * dpi as i32 / 72);
    // SAFETY: creates a GDI font, deleted by the caller
    unsafe { CreateFontW(height, 0, 0, 0, if bold { 700 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI")) }
}

/// where the caret is on screen: as the program reports it, else as UI Automation reports it, else the best guess the
/// inspector made; the last number says whether it is known exactly (the first two) or guessed
fn caret() -> (i32, i32, i32, bool) {
    // SAFETY: queries into local structures
    unsafe {
        let fg = GetForegroundWindow();
        let tid = GetWindowThreadProcessId(fg, None);
        let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if GetGUIThreadInfo(tid, &mut gui).is_ok() && !gui.hwndCaret.0.is_null() && (gui.rcCaret.bottom > gui.rcCaret.top) {
            let mut top_left = POINT { x: gui.rcCaret.left, y: gui.rcCaret.top };
            let mut bottom = POINT { x: gui.rcCaret.left, y: gui.rcCaret.bottom };
            if ClientToScreen(gui.hwndCaret, &mut top_left).as_bool() && ClientToScreen(gui.hwndCaret, &mut bottom).as_bool() {
                return (top_left.y, bottom.y, top_left.x, true);
            }
        }
    }
    if CARET_OK.load(Ordering::Acquire) {
        return (CARET_TOP.load(Ordering::Relaxed), CARET_BOTTOM.load(Ordering::Relaxed), CARET_X.load(Ordering::Relaxed), true);
    }
    (FALLBACK_TOP.load(Ordering::Relaxed), FALLBACK_BOTTOM.load(Ordering::Relaxed), FALLBACK_X.load(Ordering::Relaxed), false)
}

fn work_area(x: i32, y: i32) -> (i32, i32, i32, i32) {
    // SAFETY: queries into local structures
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let r: RECT = mi.rcWork;
            return (r.left, r.top, r.right, r.bottom);
        }
    }
    (0, 0, 1920, 1080)
}

fn do_show(h: HWND) {
    let Some((prefix, items, sel)) = PENDING.lock().unwrap().take() else { return };
    if items.is_empty() {
        return;
    }
    // SAFETY: GDI calls on this thread's own window; every object created is deleted
    unsafe {
        let dpi = GetDpiForWindow(h).max(96);
        let dc = GetDC(Some(h));
        let reg = make_font(dpi, false, 11);
        let bold = make_font(dpi, true, 11);
        let small = make_font(dpi, false, 8);
        let old = SelectObject(dc, reg.into());
        let prefix_w = extent(dc, &prefix);
        SelectObject(dc, bold.into());
        let items: Vec<(String, i32)> = items.into_iter().map(|t| { let w = extent(dc, &t); (t, w) }).collect();
        SelectObject(dc, small.into());
        let hint_w = extent(dc, "Tab");
        let text_h = {
            SelectObject(dc, reg.into());
            let mut tm = TEXTMETRICW::default();
            let _ = GetTextMetricsW(dc, &mut tm);
            tm.tmHeight
        };
        SelectObject(dc, old);
        let _ = DeleteObject(reg.into());
        let _ = DeleteObject(bold.into());
        let _ = DeleteObject(small.into());
        ReleaseDC(Some(h), dc);

        let pad = 8 * dpi as i32 / 96;
        let row_h = text_h + pad;
        let widest = items.iter().map(|(_, w)| *w).max().unwrap_or(0);
        let w = pad + prefix_w + widest + pad + hint_w + pad * 2;
        let shown = items[sel].0.clone();
        let d = Draw { prefix: prefix.clone(), items, sel, pad, prefix_w, row_h, w, h: row_h, dpi, dark: kb_service::theme::system_dark() };
        let d = Draw { h: d.row_h * d.items.len() as i32, ..d };
        let (top, bottom, cx, exact) = caret();
        let (x, y) = place(top, bottom, cx, w, d.h, work_area(cx, bottom));
        show_ghost(&shown, top, bottom, cx, exact);
        *DRAW.lock().unwrap() = Some(d.clone());
        if std::env::var_os("KBSYS_TEST").is_some_and(|v| v == "1") {
            // lets an end-to-end test see what is showing; never done in normal use
            let title = wide(&format!("{prefix}|{shown}\0"));
            let _ = SetWindowTextW(h, PCWSTR(title.as_ptr()));
        }
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, w, d.h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(h), None, true);
    }
}

// ---- the ghost text ---------------------------------------------------------------------------------------------------

fn ghost_hwnd() -> Option<HWND> {
    let p = GHOST.load(Ordering::Acquire);
    (p != 0).then(|| HWND(p as *mut _))
}

fn hide_ghost() {
    *GHOST_SIZE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if let Some(g) = ghost_hwnd() {
        // SAFETY: hiding this thread's own window
        unsafe {
            let _ = ShowWindow(g, SW_HIDE);
        }
    }
}

/// Draws `text` in grey, as tall as the caret, and puts it right after the caret. Only when the caret is known exactly:
/// a guess would put the text over the wrong place, and the box above the caret is still there.
fn show_ghost(text: &str, top: i32, bottom: i32, cx: i32, exact: bool) {
    let Some(g) = ghost_hwnd() else { return };
    let text = text.replace('\n', " ");
    if !GHOST_ON.load(Ordering::Acquire) || !exact || text.trim().is_empty() || bottom - top < 8 {
        hide_ghost();
        return;
    }
    let height = (bottom - top).clamp(8, 96);
    // SAFETY: GDI calls on this thread; every object created is deleted
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let font = CreateFontW(height, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"));
        let old_font = SelectObject(mem, font.into());
        let width = extent(mem, &text).max(1) + 2;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let ok = match CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(bmp) if !bits.is_null() => {
                let old_bmp = SelectObject(mem, bmp.into());
                // white text on black: how white a pixel is says how much of it is text
                SetBkMode(mem, TRANSPARENT);
                SetTextColor(mem, rgb(255, 255, 255));
                let _ = TextOutW(mem, 1, 0, &wide(&text));
                let px = std::slice::from_raw_parts_mut(bits as *mut u32, (width * height) as usize);
                let (gr, gg, gb) = (128u32, 128u32, 128u32); // mid grey: readable on a light and on a dark box
                for p in px.iter_mut() {
                    let a = ((*p >> 8) & 0xff).max((*p >> 16) & 0xff).max(*p & 0xff);
                    // premultiplied: the colour is scaled by the coverage
                    *p = (a << 24) | (gr * a / 255) << 16 | (gg * a / 255) << 8 | (gb * a / 255);
                }
                let pt = POINT { x: cx + 1, y: top };
                let size = SIZE { cx: width, cy: height };
                let src = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                let ok = UpdateLayeredWindow(g, Some(screen), Some(&pt), Some(&size), Some(mem), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
                SelectObject(mem, old_bmp);
                let _ = DeleteObject(bmp.into());
                ok
            }
            _ => false,
        };
        SelectObject(mem, old_font);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if ok {
            *GHOST_SIZE.lock().unwrap_or_else(|e| e.into_inner()) = Some((width, height));
            if std::env::var_os("KBSYS_TEST").is_some_and(|v| v == "1") {
                // lets an end-to-end test see what is showing; never done in normal use
                let title = wide(&format!("ghost|{text}\0"));
                let _ = SetWindowTextW(g, PCWSTR(title.as_ptr()));
            }
            let _ = SetWindowPos(g, Some(HWND_TOPMOST), cx + 1, top, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        } else {
            hide_ghost();
        }
    }
}

/// the caret moved: the grey text goes with it (and goes away when the caret is no longer known exactly)
fn move_ghost(top: i32, _bottom: i32, cx: i32, exact: bool) {
    let showing = GHOST_SIZE.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    if !showing {
        return;
    }
    if !exact {
        hide_ghost();
        return;
    }
    if let Some(g) = ghost_hwnd() {
        // SAFETY: moving this thread's own window
        unsafe {
            let _ = SetWindowPos(g, Some(HWND_TOPMOST), cx + 1, top, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

fn move_to_caret(h: HWND) {
    let Some(d) = DRAW.lock().unwrap().clone() else { return };
    // SAFETY: queries and a move of this thread's own window
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return;
        }
        let (top, bottom, cx, exact) = caret();
        let (x, y) = place(top, bottom, cx, d.w, d.h, work_area(cx, bottom));
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        move_ghost(top, bottom, cx, exact);
    }
}

fn paint(h: HWND) {
    let d = DRAW.lock().unwrap().clone();
    // SAFETY: GDI calls between BeginPaint and EndPaint on this thread's own window; objects are deleted after use
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        // a WM_PAINT must always be answered with BeginPaint/EndPaint, or Windows sends it again and again
        let Some(d) = d else {
            let _ = EndPaint(h, &ps);
            return;
        };
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        // the app's own palette (kb-ui theme.rs): near-black card and grey text in dark mode, white and grey in light mode,
        // and the icon's red-pink for the suggestion
        let (back, edge, text, hint, accent, soft) = if d.dark {
            (rgb(24, 24, 24), rgb(64, 64, 64), rgb(150, 150, 150), rgb(120, 120, 120), rgb(255, 92, 138), rgb(58, 28, 38))
        } else {
            (rgb(255, 255, 255), rgb(214, 214, 214), rgb(112, 112, 112), rgb(150, 150, 150), rgb(226, 59, 108), rgb(255, 228, 236))
        };
        let brush = CreateSolidBrush(back);
        let pen = CreatePen(PS_SOLID, 1, edge);
        let (ob, op) = (SelectObject(dc, brush.into()), SelectObject(dc, pen.into()));
        let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, 8, 8);
        SelectObject(dc, ob);
        SelectObject(dc, op);
        let _ = DeleteObject(brush.into());
        let _ = DeleteObject(pen.into());

        SetBkMode(dc, TRANSPARENT);
        let reg = make_font(d.dpi, false, 11);
        let bold = make_font(d.dpi, true, 11);
        let small = make_font(d.dpi, false, 8);
        let old = SelectObject(dc, reg.into());
        let many = d.items.len() > 1;
        for (i, (item, _)) in d.items.iter().enumerate() {
            let top = d.row_h * i as i32;
            let y = top + d.pad / 2;
            let mut x = d.pad;
            if many && i == d.sel {
                // the chosen row: a soft tint of the accent colour behind it
                let tint = CreateSolidBrush(soft);
                let nopen = GetStockObject(NULL_PEN);
                let (ob, op) = (SelectObject(dc, tint.into()), SelectObject(dc, nopen));
                let _ = RoundRect(dc, r.left + 3, top + 3, r.right - 3, top + d.row_h + 1, 6, 6);
                SelectObject(dc, ob);
                SelectObject(dc, op);
                let _ = DeleteObject(tint.into());
            }
            SelectObject(dc, reg.into());
            SetTextColor(dc, text);
            let _ = TextOutW(dc, x, y, &wide(&d.prefix));
            x += d.prefix_w;
            SelectObject(dc, bold.into());
            SetTextColor(dc, accent);
            let _ = TextOutW(dc, x, y, &wide(item));
            if !many || i == d.sel {
                x = d.w - d.pad * 2 - text_width(dc, &small, "Tab").min(d.w);
                SelectObject(dc, small.into());
                SetTextColor(dc, hint);
                let _ = TextOutW(dc, x.max(d.pad), y + d.pad / 4, &wide("Tab"));
            }
        }
        SelectObject(dc, old);
        let _ = DeleteObject(reg.into());
        let _ = DeleteObject(bold.into());
        let _ = DeleteObject(small.into());
        let _ = EndPaint(h, &ps);
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SHOW => {
            do_show(h);
            LRESULT(0)
        }
        WM_MOVE_TO_CARET => {
            move_to_caret(h);
            LRESULT(0)
        }
        WM_HIDE => {
            // SAFETY: hiding this thread's own window
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
            hide_ghost();
            LRESULT(0)
        }
        WM_GHOST_OFF => {
            hide_ghost();
            LRESULT(0)
        }
        WM_PAINT => {
            paint(h);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        // never take the focus, whatever happens
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // SAFETY: the default handling for everything else
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

unsafe extern "system" fn ghost_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // SAFETY: the default handling for everything else
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

/// The overlay thread: creates the window, reports back its thread id (to post `WM_QUIT` to), and runs its message
/// loop until `WM_QUIT`; then destroys the window and the window class, so that it can be started again.
pub fn run(ready: Sender<Result<u32, String>>) {
    // SAFETY: standard window creation on this thread
    unsafe {
        let module = GetModuleHandleW(None).ok();
        let instance: Option<HINSTANCE> = module.map(|m| m.into());
        let class = w!("KbSysOverlay");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance.unwrap_or_default(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        // a class left behind by an earlier run makes this fail harmlessly: it is the same class
        RegisterClassExW(&wc);
        let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        let h = match CreateWindowExW(ex, class, w!("kbsys overlay"), WS_POPUP, 0, 0, 10, 10, None, None, instance, None) {
            Ok(h) => h,
            Err(e) => {
                let _ = UnregisterClassW(class, instance);
                let _ = ready.send(Err(format!("could not create the suggestion box: {e}")));
                return;
            }
        };
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 245, LWA_ALPHA);
        // the window for the grey text after the caret; without it the box still works
        let ghost_class = w!("KbSysGhost");
        let gwc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(ghost_proc), hInstance: instance.unwrap_or_default(), lpszClassName: ghost_class, ..Default::default() };
        RegisterClassExW(&gwc);
        let gex = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        let ghost = CreateWindowExW(gex, ghost_class, w!("kbsys ghost"), WS_POPUP, 0, 0, 1, 1, None, None, instance, None).ok();
        if let Some(g) = ghost {
            GHOST.store(g.0 as isize, Ordering::Release);
        }
        OVERLAY.store(h.0 as isize, Ordering::Release);
        let _ = ready.send(Ok(windows::Win32::System::Threading::GetCurrentThreadId()));
        let mut msg = MSG::default();
        // GetMessageW answers -1 on an error, which must end the loop as well as 0 (WM_QUIT)
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        OVERLAY.store(0, Ordering::Release); // nobody posts to a window that is going away
        GHOST.store(0, Ordering::Release);
        if let Some(g) = ghost {
            let _ = DestroyWindow(g);
        }
        let _ = UnregisterClassW(ghost_class, instance);
        let _ = DestroyWindow(h);
        let _ = UnregisterClassW(class, instance);
    }
    reset();
}

#[cfg(test)]
mod tests {
    use super::place;

    const SCREEN: (i32, i32, i32, i32) = (0, 0, 1920, 1040);

    #[test]
    fn the_box_goes_just_above_the_caret() {
        assert_eq!(place(100, 118, 300, 120, 26, SCREEN), (300, 70));
    }

    #[test]
    fn at_the_top_of_the_screen_it_goes_below_the_caret() {
        assert_eq!(place(10, 28, 300, 120, 26, SCREEN), (300, 32));
    }

    #[test]
    fn near_the_right_edge_it_is_pulled_back_in_and_never_leaves_the_screen() {
        assert_eq!(place(100, 118, 1900, 120, 26, SCREEN).0, 1800);
        let (x, y) = place(-50, -30, -400, 120, 26, SCREEN);
        assert!(x >= 0 && y >= 0);
        // on a second monitor to the left
        assert_eq!(place(100, 118, -1000, 120, 26, (-1920, 0, 0, 1080)), (-1000, 70));
    }
}
