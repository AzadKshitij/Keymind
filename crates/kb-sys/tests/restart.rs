//! Starting and stopping inside one process, as the main program's "Suggest in all apps" switch does: it must work
//! again and again, return promptly, leave no thread of ours behind, and cost nothing while idle.
//!
//! The hooks are installed system-wide for a few seconds; nothing is typed.
#![cfg(windows)]

use std::time::{Duration, Instant};

use kb_sys::{Options, SystemWide};
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetProcessTimes};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};
use windows::core::{PCWSTR, w};

fn thread_names() -> Vec<String> {
    use windows::Win32::System::Threading::{GetThreadDescription, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    let pid = unsafe { GetCurrentProcessId() };
    let mut v = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).expect("snapshot");
        let mut e = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut ok = Thread32First(snap, &mut e).is_ok();
        while ok {
            if e.th32OwnerProcessID == pid {
                let name = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, e.th32ThreadID).ok().and_then(|h| {
                    let d = GetThreadDescription(h).ok();
                    let _ = CloseHandle(h);
                    d.map(|d| d.to_string().unwrap_or_default())
                });
                v.push(format!("{}:{}", e.th32ThreadID, name.unwrap_or_default()));
            }
            ok = Thread32Next(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    v
}

fn thread_count() -> usize {
    let pid = unsafe { GetCurrentProcessId() };
    let mut n = 0;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).expect("snapshot");
        let mut e = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut ok = Thread32First(snap, &mut e).is_ok();
        while ok {
            if e.th32OwnerProcessID == pid {
                n += 1;
            }
            ok = Thread32Next(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    n
}

/// CPU time this process has used so far, in milliseconds
fn cpu_ms() -> u64 {
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).expect("times") };
    let t = |f: FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 10_000;
    t(k) + t(u)
}

/// is there a suggestion box window of THIS process (another program, such as an old `kbsys`, may have its own)
fn overlay_exists() -> bool {
    let me = unsafe { GetCurrentProcessId() };
    let mut prev = None;
    loop {
        let Ok(h) = (unsafe { FindWindowExW(None, prev, w!("KbSysOverlay"), PCWSTR::null()) }) else { return false };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if pid == me {
            return true;
        }
        prev = Some(h);
    }
}

#[test]
fn start_stop_start_again_leaves_nothing_running_and_idle_costs_nothing() {
    let dir = std::env::temp_dir().join(format!("kbsys_restart_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: set before any thread of ours reads them; this is the only test in this program
    unsafe {
        std::env::set_var("KB_DATA_DIR", &dir);
        std::env::set_var("KB_LEXICON", dir.join("lex.txt"));
    }
    assert!(!overlay_exists());
    let baseline = thread_count();
    eprintln!("baseline threads: {:?}", thread_names());

    // threads of ours have names; the others that appear are the system's (UI Automation and COM start a few worker
    // threads of their own, which the system retires later), so those are only checked not to pile up
    let ours = || thread_names().into_iter().filter(|n| n.contains(":kbsys-") || n.ends_with(":engine")).collect::<Vec<_>>();
    let mut settled = Vec::new();
    for round in 1..=3 {
        let t = Instant::now();
        let sw = SystemWide::start(Options { autocorrect: true, more_suggestions: false, ghost_text: true, more_words: true, embedded: true }).unwrap_or_else(|e| panic!("start {round}: {e}"));
        assert!(overlay_exists(), "the suggestion box window exists while running");
        assert!(ours().len() >= 5, "{:?}", ours());
        assert!(SystemWide::start(Options { autocorrect: true, more_suggestions: false, ghost_text: true, more_words: true, embedded: true }).is_err(), "a second start while running must fail");
        sw.set_autocorrect(false);
        sw.set_autocorrect(true);
        std::thread::sleep(Duration::from_millis(300));
        let t_stop = Instant::now();
        sw.stop();
        let (up, down) = (t.elapsed(), t_stop.elapsed());
        assert!(down < Duration::from_secs(3), "stop took {down:?}");
        assert!(!overlay_exists(), "the suggestion box window is destroyed by stop");
        // our own threads are gone when stop returns; the embedded engine's ends by itself once it has finished loading
        let end = Instant::now() + Duration::from_secs(20);
        while !ours().is_empty() {
            assert!(Instant::now() < end, "threads left behind: {:?}", ours());
            std::thread::sleep(Duration::from_millis(100));
        }
        settled.push(thread_count());
        eprintln!("round {round}: up {up:?}, stop took {down:?}, our threads gone after {:?}, process threads {} (baseline {baseline})", t_stop.elapsed(), settled[round - 1]);
    }
    assert!(settled[2] <= settled[0] + 1, "threads pile up from round to round: {settled:?}");

    // idle: all threads blocked. With the engine hosted elsewhere (nothing to connect to here)
    let sw = SystemWide::start(Options { autocorrect: true, more_suggestions: false, ghost_text: true, more_words: true, embedded: false }).expect("start, engine elsewhere");
    std::thread::sleep(Duration::from_secs(2));
    let (c0, t0) = (cpu_ms(), Instant::now());
    std::thread::sleep(Duration::from_secs(10));
    let (used, wall) = (cpu_ms() - c0, t0.elapsed());
    eprintln!("idle: {used} ms of CPU in {wall:?}");
    assert!(used < 250, "idle used {used} ms of CPU in {wall:?}");
    sw.stop();
    assert!(!overlay_exists());
}
