//! The engine as a service: the socket side in this process (as the tray process runs it), and clients of it.
//! The environment is shared by the whole test process, so the tests take turns.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use kb_service::link::{Link, RemoteOptions};
use kb_service::paths::{self, Discovery};
use kb_service::proto::{Hello, Job, Reply, VERSION, Welcome, Which};
use kb_service::{engine, server};

static TURN: Mutex<()> = Mutex::new(());

/// a private data folder for one test, and the right to use the environment
struct Scene {
    _turn: MutexGuard<'static, ()>,
    dir: std::path::PathBuf,
}

impl Scene {
    fn new(name: &str) -> Scene {
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("kb_service_test_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // SAFETY: tests take turns (TURN), and nothing else in this process reads the environment meanwhile.
        unsafe {
            std::env::set_var("KB_DATA_DIR", &dir);
            std::env::set_var("KB_PORT", "0");
            std::env::remove_var("KB_LEXICON");
        }
        Scene { _turn: turn, dir }
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn wait_for(link: &Link, what: &str, mut ok: impl FnMut(&Reply) -> bool) -> Reply {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if let Some(r) = link.recv_timeout(Duration::from_millis(100)) {
            if ok(&r) {
                return r;
            }
        }
    }
    panic!("timed out waiting for {what}");
}

fn no_wake() -> kb_service::Wake {
    Arc::new(|| {})
}

/// the socket side running in this process, with the engine loop on a thread
fn start_in_process(which: Which) -> (u16, String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let token = paths::random_token();
    paths::write_discovery(&Discovery { port, token: token.clone(), pid: std::process::id() }).unwrap();
    let (etx, erx) = channel();
    let t = token.clone();
    std::thread::spawn(move || server::serve(listener, t, etx));
    let engine = std::thread::spawn(move || engine::run(erx, which, paths::lexicon_path()));
    (port, token, engine)
}

fn open(link: &Link) {
    wait_for(link, "the engine to be ready", |r| matches!(r, Reply::Ready { .. }));
}

fn suggest(link: &Link, seq: u64, ctx: &str) -> Option<String> {
    link.send(Job::Suggest { seq, ctx: ctx.into(), want_all: false, words: false });
    match wait_for(link, "a suggestion", |r| matches!(r, Reply::Quick { seq: s, .. } if *s == seq)) {
        Reply::Quick { complete, .. } => complete,
        _ => unreachable!(),
    }
}

#[test]
fn a_client_gets_suggestions_corrections_and_learning_over_the_socket() {
    let _s = Scene::new("basic");
    let (_, _, engine) = start_in_process(Which::K5);
    let link = Link::remote(no_wake(), RemoteOptions { start_if_missing: false, daemon_path: None });
    open(&link);
    assert_eq!(suggest(&link, 1, "see you tomo").as_deref(), Some("rrow"));
    // the alternatives come after the quick answer, with chances
    match wait_for(&link, "alternatives", |r| matches!(r, Reply::Options { seq: 1, .. })) {
        Reply::Options { opts, letters, .. } => {
            assert!(!opts.is_empty() && opts.iter().all(|o| o.chance > 0.0));
            assert!(!letters.is_empty());
        }
        _ => unreachable!(),
    }
    // autocorrect
    link.send(Job::Fix { ctx: "I will be there tomorow ".into(), complete: true, seq: 0 });
    match wait_for(&link, "a fix", |r| matches!(r, Reply::Fixed { .. })) {
        Reply::Fixed { fix: Some(f), .. } => assert!(f.fixed && f.applied == "tomorrow", "{f:?}"),
        r => panic!("{r:?}"),
    }
    // learning: a made-up word typed twice is learned, and the word list is saved in the data folder
    link.send(Job::Observe("zorp".into()));
    link.send(Job::Observe("zorp".into()));
    wait_for(&link, "learning", |r| matches!(r, Reply::Learned { count: 1, .. }));
    assert!(std::fs::read_to_string(paths::lexicon_path()).unwrap().contains("zorp"));
    // model switch is global and answered with Ready
    link.send(Job::Switch(Which::K4));
    match wait_for(&link, "K4", |r| matches!(r, Reply::Ready { which: Which::K4, .. })) {
        Reply::Ready { params, .. } => assert_eq!(params, 3_550_464),
        _ => unreachable!(),
    }
    assert_eq!(suggest(&link, 2, "see you tomo").as_deref(), Some("rrow"));
    link.send(Job::Switch(Which::K0));
    match wait_for(&link, "K0", |r| matches!(r, Reply::Ready { which: Which::K0, .. })) {
        Reply::Ready { params, .. } => assert_eq!(params, 35_856),
        _ => unreachable!(),
    }
    assert_eq!(suggest(&link, 3, "see you tomo").as_deref(), Some("rrow"));
    link.send(Job::Shutdown);
    engine.join().unwrap();
}

#[test]
fn a_wrong_secret_or_version_is_refused() {
    let _s = Scene::new("auth");
    let (port, token, _engine) = start_in_process(Which::K0);
    let try_hello = |h: &Hello| -> Option<Welcome> {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(format!("{}\n", serde_json::to_string(h).unwrap()).as_bytes()).unwrap();
        let mut line = String::new();
        BufReader::new(s.try_clone().unwrap()).read_line(&mut line).ok()?;
        let w: Welcome = serde_json::from_str(&line).ok()?;
        // a refused client is disconnected, and even a job it sends is not answered
        if !w.ok {
            let _ = s.write_all(b"\"Status\"\n");
            let mut rest = String::new();
            assert_eq!(BufReader::new(s).read_line(&mut rest).unwrap_or(0), 0, "no answer for a refused client");
        }
        Some(w)
    };
    assert!(try_hello(&Hello { token: token.clone(), version: VERSION }).unwrap().ok);
    let w = try_hello(&Hello { token: "0".repeat(32), version: VERSION }).unwrap();
    assert!(!w.ok && w.error.as_deref() == Some("denied"));
    let w = try_hello(&Hello { token: token.clone(), version: VERSION + 1 }).unwrap();
    assert!(!w.ok && w.error.as_deref() == Some("version"));
    // garbage instead of a hello
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).unwrap();
    assert!(line.contains("\"ok\":false"), "{line}");
}

#[test]
fn two_windows_share_one_engine_and_get_their_own_answers() {
    let _s = Scene::new("two");
    let (_, _, _engine) = start_in_process(Which::K5);
    let a = Link::remote(no_wake(), RemoteOptions { start_if_missing: false, daemon_path: None });
    let b = Link::remote(no_wake(), RemoteOptions { start_if_missing: false, daemon_path: None });
    open(&a);
    open(&b);
    a.send(Job::Suggest { seq: 7, ctx: "see you tomo".into(), want_all: false, words: false });
    b.send(Job::Suggest { seq: 7, ctx: "thank you very mu".into(), want_all: false, words: false });
    let qa = wait_for(&a, "a's answer", |r| matches!(r, Reply::Quick { .. }));
    let qb = wait_for(&b, "b's answer", |r| matches!(r, Reply::Quick { .. }));
    match (qa, qb) {
        (Reply::Quick { complete: ca, .. }, Reply::Quick { complete: cb, .. }) => {
            assert_eq!(ca.as_deref(), Some("rrow"));
            assert!(cb.as_deref().is_some_and(|c| c.starts_with("ch")), "{cb:?}");
        }
        _ => unreachable!(),
    }
}

#[test]
fn only_the_newest_suggestion_of_a_burst_is_answered() {
    let _s = Scene::new("burst");
    let (_, _, _engine) = start_in_process(Which::K5);
    let link = Link::remote(no_wake(), RemoteOptions { start_if_missing: false, daemon_path: None });
    open(&link);
    let text = "i hope you are doing well and that everything is going fine with the new project";
    for (i, end) in (20..text.len()).enumerate() {
        link.send(Job::Suggest { seq: i as u64 + 1, ctx: text[..end].into(), want_all: false, words: false });
    }
    let last = (text.len() - 20) as u64;
    let mut quick = Vec::new();
    wait_for(&link, "the last answer", |r| {
        if let Reply::Quick { seq, .. } = r {
            quick.push(*seq);
        }
        matches!(r, Reply::Options { seq, .. } if *seq == last)
    });
    assert_eq!(*quick.last().unwrap(), last);
    assert!(quick.len() < (text.len() - 20) / 2, "most of the burst should have been skipped, but {} were answered", quick.len());
}

#[test]
fn a_link_finds_the_engine_again_after_the_host_is_restarted_on_another_word_file() {
    use kb_service::{Host, HostOptions};
    let scene = Scene::new("restart");
    let start = |file: &str| Host::start(HostOptions { which: Which::K0, lexicon: scene.dir.join(file), hinglish: true }).unwrap();
    let host = start("a.txt");
    let link = Link::remote(no_wake(), RemoteOptions { start_if_missing: false, daemon_path: None });
    open(&link);
    assert_eq!(suggest(&link, 1, "see you tomo").as_deref(), Some("rrow"));
    // the engine goes away (the tray restarts it after the learned-words file was changed): the link says so
    host.stop();
    wait_for(&link, "the loss of the engine", |r| matches!(r, Reply::Gone));
    // and the link comes back by itself when it is there again
    let host = start("b.txt");
    open(&link);
    assert_eq!(suggest(&link, 2, "see you tomo").as_deref(), Some("rrow"));
    drop(link);
    host.stop();
}

#[test]
fn a_dropped_link_closes_its_connection() {
    use kb_service::{Host, HostOptions};
    let scene = Scene::new("drop");
    let host = Host::start(HostOptions { which: Which::K0, lexicon: scene.dir.join("w.txt"), hinglish: true }).unwrap();
    let link = Link::remote(no_wake(), RemoteOptions { start_if_missing: false, daemon_path: None });
    open(&link);
    drop(link);
    // stopping the host joins its threads: it only returns if the dropped link's connection really ended
    let t = Instant::now();
    host.stop();
    assert!(t.elapsed() < Duration::from_secs(5), "stopping took {:?}", t.elapsed());
}

#[test]
fn start_at_login_can_be_switched_on_and_off() {
    use kb_service::autostart;
    let _s = Scene::new("login");
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = autostart::disable();
        }
    }
    let _c = Cleanup;
    let dir = std::env::temp_dir().join(format!("kb_service_test_login_{}", std::process::id()));
    // SAFETY: tests take turns (TURN), and nothing else in this process reads the environment meanwhile.
    unsafe {
        std::env::set_var("KB_AUTOSTART_NAME", format!("KeymindTest{}", std::process::id()));
        std::env::set_var("KB_AUTOSTART_DIR", &dir);
    }
    let exe = std::path::Path::new("C:\\Program Files\\Keymind\\keymind.exe");
    assert_eq!(autostart::status(), None);
    autostart::enable(exe).unwrap();
    assert!(autostart::status().is_some_and(|c| c.contains("keymind.exe")));
    // registering again, now with the argument the tray uses, replaces it
    autostart::enable_with_args(exe, &["--background"]).unwrap();
    assert!(autostart::status().is_some_and(|c| c.contains("keymind.exe") && c.contains("--background")));
    autostart::disable().unwrap();
    autostart::disable().unwrap(); // removing what is not there is fine
    assert_eq!(autostart::status(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_host_runs_the_engine_inside_this_process_and_leaves_nothing_behind() {
    use kb_service::{Host, HostOptions};
    let _scene = Scene::new("host");
    let host = Host::start(HostOptions { which: Which::K0, lexicon: paths::lexicon_path(), hinglish: false }).unwrap();
    let link = Link::remote(no_wake(), RemoteOptions { start_if_missing: false, daemon_path: None });
    link.send(Job::Status);
    match wait_for(&link, "the engine's greeting", |r| matches!(r, Reply::Ready { .. })) {
        Reply::Ready { which, seed, .. } => assert!(which == Which::K0 && !seed, "the starting choices are kept"),
        _ => unreachable!(),
    }
    link.send(Job::Suggest { seq: 1, ctx: "see you tomo".into(), want_all: false, words: false });
    wait_for(&link, "an answer", |r| matches!(r, Reply::Quick { seq: 1, .. }));
    host.stop();
    assert!(paths::read_discovery().is_none(), "the discovery note is removed");
    assert!(kb_service::link::connect_once().is_err(), "nobody is listening any more");
}

#[test]
fn quick_suggestions_never_compute_or_send_alternatives() {
    let _s = Scene::new("quick");
    let (_, _, _engine) = start_in_process(Which::K5);
    let link = Link::remote(no_wake(), RemoteOptions { start_if_missing: false, daemon_path: None });
    open(&link);
    link.send(Job::SuggestQuick { seq: 1, ctx: "see you tomo".into(), words: false });
    match wait_for(&link, "a quick suggestion", |r| matches!(r, Reply::Quick { seq: 1, .. })) {
        Reply::Quick { complete, .. } => assert_eq!(complete.as_deref(), Some("rrow")),
        _ => unreachable!(),
    }
    // and no alternatives follow after a pause: the typing path never pays for the beam search
    assert!(link.recv_timeout(Duration::from_millis(250)).is_none(), "unexpected reply after a quick suggestion");
}

#[test]
fn a_fix_the_user_already_typed_past_is_answered_cheaply_and_not_applied() {
    let _s = Scene::new("stale_fix");
    let (_, _, _engine) = start_in_process(Which::K5);
    let link = Link::remote(no_wake(), RemoteOptions { start_if_missing: false, daemon_path: None });
    open(&link);
    link.send(Job::SuggestQuick { seq: 5, ctx: "I will be there direcly ".into(), words: false });
    wait_for(&link, "the space suggestion", |r| matches!(r, Reply::Quick { seq: 5, .. }));
    link.send(Job::Fix { ctx: "I will be there direcly ".into(), complete: true, seq: 4 });
    match wait_for(&link, "the stale fix", |r| matches!(r, Reply::Fixed { .. })) {
        Reply::Fixed { fix: Some(f), ms, .. } => {
            assert!(!f.fixed, "a fix behind a newer request must not be applied");
            assert_eq!(f.typed, "direcly");
            assert_eq!(f.applied, "direcly");
            assert_eq!(ms, 0.0);
        }
        r => panic!("{r:?}"),
    }
    link.send(Job::Fix { ctx: "I will be there direcly ".into(), complete: true, seq: 5 });
    match wait_for(&link, "the current fix", |r| matches!(r, Reply::Fixed { .. })) {
        Reply::Fixed { fix: Some(f), ms, .. } => {
            assert!(f.fixed && f.applied == "directly", "{f:?}");
            assert!(ms < 50.0, "the unique-candidate fix should not run the model: {ms:.1} ms");
        }
        r => panic!("{r:?}"),
    }
}
