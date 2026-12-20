//! C interface to kb-core; see include/kb.h for the contract. No Rust panic crosses this boundary.
use kb_core::{Keyboard, Lexicon};
use std::ffi::{CStr, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

pub struct KbHandle(Keyboard);

const NONE: i32 = -1;
const ERROR: i32 = -2;

/// Borrow a C string as &str; None for NULL or invalid UTF-8.
unsafe fn text<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller promises a NUL-terminated string that outlives the call.
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

/// Run `f` on the handle, turning NULL handles, bad arguments and panics into ERROR.
unsafe fn with<'a>(h: *mut KbHandle, f: impl FnOnce(&'a mut Keyboard) -> i32) -> i32 {
    if h.is_null() {
        return ERROR;
    }
    // SAFETY: a non-NULL handle came from kb_open*/kb_open_memory and has not been closed.
    let kb = unsafe { &mut (*h).0 };
    catch_unwind(AssertUnwindSafe(|| f(kb))).unwrap_or(ERROR)
}

/// snprintf-style write of `s` into `out`.
unsafe fn put(s: &str, out: *mut c_char, cap: usize) -> i32 {
    let n = s.len().min(i32::MAX as usize);
    if !out.is_null() && cap > 0 {
        // never cut a UTF-8 character in half
        let mut k = n.min(cap - 1);
        while k > 0 && !s.is_char_boundary(k) {
            k -= 1;
        }
        // SAFETY: `out` has room for `cap` bytes and k + 1 <= cap.
        unsafe {
            std::ptr::copy_nonoverlapping(s.as_ptr(), out as *mut u8, k);
            *out.add(k) = 0;
        }
    }
    n as i32
}

fn boxed(r: Result<Keyboard, String>) -> *mut KbHandle {
    match r {
        Ok(k) => Box::into_raw(Box::new(KbHandle(k))),
        Err(_) => std::ptr::null_mut(),
    }
}

/// # Safety
/// `model_path` must be NULL or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_open(model_path: *const c_char) -> *mut KbHandle {
    let Some(p) = (unsafe { text(model_path) }) else { return std::ptr::null_mut() };
    catch_unwind(|| boxed(Keyboard::load_file(p))).unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `data` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_open_memory(data: *const u8, len: usize) -> *mut KbHandle {
    if data.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: the caller promises `len` readable bytes at `data`.
    let bytes = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
    catch_unwind(|| boxed(Keyboard::from_bytes(bytes))).unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `h` must be NULL or a live handle that is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_close(h: *mut KbHandle) {
    if !h.is_null() {
        // SAFETY: the handle was created by Box::into_raw above and is closed once.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(h) })));
    }
}

/// # Safety
/// `h` live handle, `ctx` NUL-terminated, `out` writable for `cap` bytes (or NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_complete(h: *mut KbHandle, ctx: *const c_char, out: *mut c_char, cap: usize) -> i32 {
    let Some(ctx) = (unsafe { text(ctx) }) else { return ERROR };
    unsafe { with(h, |kb| kb.complete(ctx).map_or(NONE, |s| put(&s, out, cap))) }
}

/// # Safety
/// As `kb_complete`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_complete_options(h: *mut KbHandle, ctx: *const c_char, beam: u32, out: *mut c_char, cap: usize) -> i32 {
    let Some(ctx) = (unsafe { text(ctx) }) else { return ERROR };
    unsafe {
        with(h, |kb| {
            let (opts, _) = kb.complete_options(ctx, beam.clamp(1, 16) as usize);
            if opts.is_empty() {
                return NONE;
            }
            let lines: Vec<&str> = opts.iter().map(|o| o.text.as_str()).collect();
            put(&lines.join("\n"), out, cap)
        })
    }
}

/// # Safety
/// As `kb_complete`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_fix(h: *mut KbHandle, ctx: *const c_char, out: *mut c_char, cap: usize) -> i32 {
    let Some(ctx) = (unsafe { text(ctx) }) else { return ERROR };
    unsafe { with(h, |kb| put(&kb.fix(ctx), out, cap)) }
}

/// # Safety
/// As `kb_complete`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_next_letters(h: *mut KbHandle, ctx: *const c_char, out: *mut c_char, cap: usize) -> i32 {
    let Some(ctx) = (unsafe { text(ctx) }) else { return ERROR };
    unsafe {
        with(h, |kb| {
            let s: String = kb.next_letters(ctx, 3).into_iter().map(|(c, _)| c).collect();
            put(&s, out, cap)
        })
    }
}

/// # Safety
/// `h` live handle, `word` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_observe(h: *mut KbHandle, word: *const c_char) -> i32 {
    let Some(w) = (unsafe { text(word) }) else { return ERROR };
    unsafe { with(h, |kb| kb.observe(w) as i32) }
}

/// # Safety
/// As `kb_observe`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_teach(h: *mut KbHandle, word: *const c_char) -> i32 {
    let Some(w) = (unsafe { text(word) }) else { return ERROR };
    unsafe { with(h, |kb| kb.lex.teach(w) as i32) }
}

/// # Safety
/// As `kb_observe`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_forget(h: *mut KbHandle, word: *const c_char) -> i32 {
    let Some(w) = (unsafe { text(word) }) else { return ERROR };
    unsafe {
        with(h, |kb| {
            kb.lex.forget(w);
            0
        })
    }
}

/// # Safety
/// `h` live handle, `words` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_set_seed(h: *mut KbHandle, words: *const c_char) -> i32 {
    let Some(w) = (unsafe { text(words) }) else { return ERROR };
    unsafe {
        with(h, |kb| {
            let mut lex = Lexicon::with_seed(w.split_whitespace());
            // keep what was learned; only the seed changes
            lex.learned = std::mem::take(&mut kb.lex.learned);
            lex.counts = std::mem::take(&mut kb.lex.counts);
            lex.threshold = kb.lex.threshold;
            lex.use_seed = kb.lex.use_seed;
            lex.version = kb.lex.version + 1;
            kb.lex = lex;
            0
        })
    }
}

/// # Safety
/// `h` live handle, `out` writable for `cap` bytes (or NULL).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_lexicon_save(h: *mut KbHandle, out: *mut c_char, cap: usize) -> i32 {
    unsafe { with(h, |kb| put(&kb.lex.to_text(), out, cap)) }
}

/// # Safety
/// As `kb_observe`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kb_lexicon_load(h: *mut KbHandle, text_in: *const c_char) -> i32 {
    let Some(t) = (unsafe { text(text_in) }) else { return ERROR };
    unsafe {
        with(h, |kb| {
            kb.lex.load_text(t);
            0
        })
    }
}
