//! Calls the C interface the way a C caller would: raw pointers, NUL-terminated strings, snprintf-style results.
use kbffi::*;
use std::ffi::{CStr, CString, c_char};

fn model() -> CString {
    CString::new(format!("{}/../../models/k0.kbm", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn read(buf: &[u8]) -> String {
    CStr::from_bytes_until_nul(buf).unwrap().to_str().unwrap().to_string()
}

#[test]
fn round_trip() {
    unsafe {
        let h = kb_open(model().as_ptr());
        assert!(!h.is_null());
        let mut out = [0u8; 64];
        let ctx = CString::new("see you tomo").unwrap();
        let n = kb_complete(h, ctx.as_ptr(), out.as_mut_ptr() as *mut c_char, out.len());
        assert_eq!((n, read(&out).as_str()), (4, "rrow"));

        // too small a buffer: snprintf semantics, cut but still NUL-terminated
        let mut small = [9u8; 3];
        let n = kb_complete(h, ctx.as_ptr(), small.as_mut_ptr() as *mut c_char, small.len());
        assert_eq!((n, read(&small).as_str()), (4, "rr"));
        // a NULL buffer asks only for the length
        assert_eq!(kb_complete(h, ctx.as_ptr(), std::ptr::null_mut(), 0), 4);

        let quiet = CString::new("Done. ").unwrap();
        assert_eq!(kb_complete(h, quiet.as_ptr(), out.as_mut_ptr() as *mut c_char, out.len()), -1);

        let n = kb_next_letters(h, ctx.as_ptr(), out.as_mut_ptr() as *mut c_char, out.len());
        assert_eq!((n, read(&out).chars().next()), (3, Some('r')));

        let n = kb_complete_options(h, ctx.as_ptr(), 6, out.as_mut_ptr() as *mut c_char, out.len());
        assert!(n > 0 && read(&out).lines().any(|l| l == "rrow"));

        let typed = CString::new("the cat").unwrap();
        let n = kb_fix(h, typed.as_ptr(), out.as_mut_ptr() as *mut c_char, out.len());
        assert_eq!((n, read(&out).as_str()), (3, "cat"));
        kb_close(h);
    }
}

#[test]
fn bad_arguments_are_errors_not_crashes() {
    unsafe {
        let mut out = [0u8; 8];
        let ctx = CString::new("hi").unwrap();
        assert_eq!(kb_complete(std::ptr::null_mut(), ctx.as_ptr(), out.as_mut_ptr() as *mut c_char, 8), -2);
        let h = kb_open(model().as_ptr());
        assert_eq!(kb_complete(h, std::ptr::null(), out.as_mut_ptr() as *mut c_char, 8), -2);
        let bad = [0xffu8, 0xfe, 0];
        assert_eq!(kb_complete(h, bad.as_ptr() as *const c_char, out.as_mut_ptr() as *mut c_char, 8), -2);
        assert!(kb_open(std::ptr::null()).is_null());
        let nope = CString::new("does-not-exist.kbm").unwrap();
        assert!(kb_open(nope.as_ptr()).is_null());
        assert!(kb_open_memory(b"junk".as_ptr(), 4).is_null());
        kb_close(h);
        kb_close(std::ptr::null_mut());
    }
}

#[test]
fn personal_list_through_the_interface() {
    unsafe {
        let bytes = std::fs::read(format!("{}/../../models/k0.kbm", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let h = kb_open_memory(bytes.as_ptr(), bytes.len());
        assert!(!h.is_null());
        let w = CString::new("tmrw").unwrap();
        assert_eq!(kb_observe(h, w.as_ptr()), 0);
        assert_eq!(kb_observe(h, w.as_ptr()), 1); // learned on the second commit
        let mut saved = vec![0u8; 256];
        let n = kb_lexicon_save(h, saved.as_mut_ptr() as *mut c_char, saved.len());
        assert!(n > 0 && read(&saved).contains("learned\ttmrw"));
        let seed = CString::new("yaar bhai").unwrap();
        assert_eq!(kb_set_seed(h, seed.as_ptr()), 0);
        let t = CString::new(read(&saved)).unwrap();
        assert_eq!(kb_lexicon_load(h, t.as_ptr()), 0);
        assert_eq!(kb_teach(h, w.as_ptr()), 0); // already known
        kb_forget(h, w.as_ptr());
        kb_close(h);
    }
}
