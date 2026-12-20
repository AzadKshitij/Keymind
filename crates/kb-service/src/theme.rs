//! Whether the system is in dark or light mode (the "apps" setting of Windows), so Keymind's window and the box that
//! appears while typing in other programs can match it.

/// true when the system's apps use the dark theme; dark when it cannot be told
pub fn system_dark() -> bool {
    imp::apps_use_dark().unwrap_or(true)
}

#[cfg(windows)]
mod imp {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;

    pub fn apps_use_dark() -> Option<bool> {
        let mut value = 1u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: reads one DWORD into a local of the size given
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut value as *mut u32 as *mut core::ffi::c_void),
                Some(&mut size),
            )
        };
        r.is_ok().then_some(value == 0)
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn apps_use_dark() -> Option<bool> {
        None
    }
}
