//! The real program, as one exe: start it like a double-click, start it again, let it open its window, then quit it and
//! check that nothing is left. It opens the real window on the desktop for a few seconds.
//! "Suggest in all apps" is switched off in the throwaway settings, so no keyboard hook is installed by this test.

#![cfg(windows)]

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn wait_until(what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("timed out waiting for {what}");
}

fn process_exists(pid: u32) -> bool {
    let out = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

fn exe() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_keymind"));
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

struct Kill(Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill(); // only if the test failed halfway: the child is the one this test started
    }
}

#[test]
fn one_program_is_the_tray_then_the_window_and_quitting_leaves_nothing() {
    let dir = std::env::temp_dir().join(format!("kb_one_exe_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: this is the only test of this file, so nothing else uses the environment meanwhile.
    unsafe {
        std::env::set_var("KB_DATA_DIR", &dir);
        std::env::set_var("KB_PORT", "0");
    }
    let cfg = kb_service::Config { all_apps: false, model: kb_service::Model::Small, ..Default::default() };
    cfg.save().unwrap();

    // 1. started like a double-click: a tray with the engine inside it, and no window
    let mut tray = Kill(exe().spawn().unwrap());
    wait_until("the engine to answer", 30, || kb_service::link::connect_once().is_ok());
    let note = kb_service::paths::read_discovery().expect("the engine's note");
    assert_eq!(note.pid, tray.0.id(), "the engine lives inside the tray process");
    assert!(!dir.join("window.pid").exists(), "no window by itself");

    // 2. started again: it does not make a second tray, it asks the first one for the window and ends
    let second = exe().status().unwrap();
    assert!(second.success());
    wait_until("the window to open", 60, || dir.join("window.pid").exists());
    let window_pid: u32 = std::fs::read_to_string(dir.join("window.pid")).unwrap().trim().parse().unwrap();
    assert_ne!(window_pid, tray.0.id(), "the window is a process of its own");
    assert!(process_exists(window_pid));
    assert_eq!(kb_service::paths::read_discovery().unwrap().pid, tray.0.id(), "still one engine");
    std::thread::sleep(Duration::from_secs(2));
    assert!(process_exists(window_pid), "the window stays open");

    // 3. quit: the tray, its window and its engine are all gone
    assert!(exe().arg("--quit").status().unwrap().success());
    let end = Instant::now() + Duration::from_secs(15);
    let status = loop {
        if let Some(s) = tray.0.try_wait().unwrap() {
            break s;
        }
        assert!(Instant::now() < end, "the tray did not end");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(status.success(), "{status:?}");
    wait_until("the window process to end", 10, || !process_exists(window_pid));
    assert!(kb_service::paths::read_discovery().is_none(), "the engine's note is removed");
    assert!(kb_service::link::connect_once().is_err(), "nobody is listening any more");

    // 4. with nothing running, --quit has nothing to say to
    assert!(!exe().arg("--quit").status().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}
