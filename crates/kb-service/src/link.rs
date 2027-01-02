//! The client side: what a window (or any program) holds to talk to the engine.
//!
//! * [`Link::remote`] connects to the engine hosted by the tray process and reconnects if it goes away (a dropped `Link` ends its thread).
//! * [`Link::local`] runs the same engine on a thread inside the caller (tests).
//!
//! Both give the same thing: `send` a [`Job`], `try_recv` a [`Reply`]. `wake` is called from a background thread each
//! time a reply is waiting, so a window can sleep until it has something to show.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::engine::{self, Msg, Sink};
use crate::paths;
use crate::proto::{Hello, Job, Reply, VERSION, Welcome, Which};

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Link {
    rx: Receiver<Reply>,
    kind: Kind,
}

enum Kind {
    Local { tx: Sender<Msg>, sink: Arc<LocalSink> },
    Remote { writer: Arc<Mutex<Option<TcpStream>>>, latest: Arc<AtomicU64>, auto_start: Arc<AtomicBool>, closed: Arc<AtomicBool> },
}

struct LocalSink {
    tx: Sender<Reply>,
    wake: Wake,
    latest: AtomicU64,
}

impl Sink for LocalSink {
    fn send(&self, r: Reply) {
        let _ = self.tx.send(r);
        (self.wake)();
    }
    fn latest(&self) -> &AtomicU64 {
        &self.latest
    }
}

#[derive(Clone, Default)]
pub struct RemoteOptions {
    /// start `kbd` when it is not running (default true)
    pub start_if_missing: bool,
    /// where `kbd` is; by default `KBD_PATH`, else next to the running program, else the search path
    pub daemon_path: Option<PathBuf>,
}

impl RemoteOptions {
    pub fn new() -> RemoteOptions {
        RemoteOptions { start_if_missing: true, daemon_path: None }
    }
}

impl Link {
    /// the engine on a thread of this process
    pub fn local(which: Which, lex_path: PathBuf, wake: Wake) -> Link {
        let (etx, erx) = channel::<Msg>();
        let (rtx, rrx) = channel();
        let sink = Arc::new(LocalSink { tx: rtx, wake, latest: AtomicU64::new(0) });
        std::thread::Builder::new().name("engine".into()).spawn(move || engine::run(erx, which, lex_path)).expect("start the engine thread");
        let link = Link { rx: rrx, kind: Kind::Local { tx: etx, sink } };
        link.send(Job::Status);
        link
    }

    /// the engine in the `kbd` program; returns at once, the connection is made (and `kbd` started) in the background
    pub fn remote(wake: Wake, opts: RemoteOptions) -> Link {
        let (tx, rx) = channel();
        let writer = Arc::new(Mutex::new(None));
        let latest = Arc::new(AtomicU64::new(0));
        let w = writer.clone();
        let auto_start = Arc::new(AtomicBool::new(opts.start_if_missing));
        let a = auto_start.clone();
        let closed = Arc::new(AtomicBool::new(false));
        let c = closed.clone();
        std::thread::Builder::new().name("engine-link".into()).spawn(move || manage(tx, wake, w, opts, a, c)).expect("start the link thread");
        Link { rx, kind: Kind::Remote { writer, latest, auto_start, closed } }
    }

    /// whether a lost or missing `kbd` is started again (a tray's "Stop engine" turns this off, "Start" turns it on)
    pub fn set_auto_start(&self, on: bool) {
        if let Kind::Remote { auto_start, .. } = &self.kind {
            auto_start.store(on, Ordering::Relaxed);
        }
    }

    pub fn is_remote(&self) -> bool {
        matches!(self.kind, Kind::Remote { .. })
    }

    pub fn send(&self, job: Job) {
        match &self.kind {
            Kind::Local { tx, sink } => {
                if let Job::Suggest { seq, .. } | Job::SuggestQuick { seq, .. } | Job::Cancel { seq } = &job {
                    sink.latest.fetch_max(*seq, Ordering::Relaxed);
                } else if let Job::Fix { seq, .. } = &job {
                    if *seq > 0 {
                        sink.latest.fetch_max(*seq, Ordering::Relaxed);
                    }
                }
                let s: Arc<dyn Sink> = sink.clone();
                let _ = tx.send((s, job));
            }
            Kind::Remote { writer, latest, .. } => {
                if let Job::Suggest { seq, .. } | Job::SuggestQuick { seq, .. } | Job::Cancel { seq } = &job {
                    latest.fetch_max(*seq, Ordering::Relaxed);
                } else if let Job::Fix { seq, .. } = &job {
                    if *seq > 0 {
                        latest.fetch_max(*seq, Ordering::Relaxed);
                    }
                }
                let Ok(mut line) = serde_json::to_string(&job) else { return };
                line.push('\n');
                if let Ok(mut w) = writer.lock() {
                    if let Some(s) = w.as_mut() {
                        if s.write_all(line.as_bytes()).is_err() {
                            *w = None; // the link thread sees the connection end and reconnects
                        }
                    }
                }
            }
        }
    }

    /// "answers up to request `seq` are no longer wanted"
    pub fn cancel(&self, seq: u64) {
        self.send(Job::Cancel { seq });
    }

    pub fn try_recv(&self) -> Result<Reply, TryRecvError> {
        self.rx.try_recv()
    }

    /// waits up to `d` for a reply (for programs with no window)
    pub fn recv_timeout(&self, d: Duration) -> Option<Reply> {
        self.rx.recv_timeout(d).ok()
    }
}

impl Drop for Link {
    /// a dropped link ends its thread and closes its connection, so nothing of it is left running
    fn drop(&mut self) {
        if let Kind::Remote { writer, closed, .. } = &self.kind {
            closed.store(true, Ordering::Release);
            if let Ok(mut w) = writer.lock() {
                if let Some(s) = w.take() {
                    let _ = s.shutdown(std::net::Shutdown::Both);
                }
            }
        }
    }
}

// ---- connecting ---------------------------------------------------------------------------------------------------------

/// One connection attempt using the discovery file. The stream is ready for jobs.
pub fn connect_once() -> std::io::Result<TcpStream> {
    let d = paths::read_discovery().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "kbd is not running"))?;
    let mut s = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, d.port)), Duration::from_millis(500))?;
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    s.set_write_timeout(Some(Duration::from_secs(2)))?;
    let hello = serde_json::to_string(&Hello { token: d.token, version: VERSION }).map_err(std::io::Error::other)?;
    s.write_all(format!("{hello}\n").as_bytes())?;
    // read the answer byte by byte so nothing after it is swallowed by a buffer
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    loop {
        if std::io::Read::read(&mut s, &mut b)? == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "closed during hello"));
        }
        if b[0] == b'\n' {
            break;
        }
        line.push(b[0]);
        if line.len() > 4096 {
            return Err(std::io::Error::other("bad hello answer"));
        }
    }
    let w: Welcome = serde_json::from_slice(&line).map_err(std::io::Error::other)?;
    if !w.ok {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, w.error.unwrap_or_else(|| "refused".into())));
    }
    s.set_read_timeout(None)?;
    Ok(s)
}

fn daemon_exe(opts: &RemoteOptions) -> PathBuf {
    if let Some(p) = &opts.daemon_path {
        return p.clone();
    }
    if let Some(p) = std::env::var_os("KBD_PATH") {
        return PathBuf::from(p);
    }
    let name = if cfg!(windows) { "kbd.exe" } else { "kbd" };
    if let Some(p) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(name))).filter(|p| p.exists()) {
        return p;
    }
    PathBuf::from(name)
}

/// Starts `kbd` in the background, detached from this program (it keeps running when this one closes).
pub fn start_daemon(opts: &RemoteOptions) -> std::io::Result<()> {
    let exe = daemon_exe(opts);
    let attempt = |flags: u32| {
        let mut c = Command::new(&exe);
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(flags);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let _ = flags;
            c.process_group(0);
        }
        #[cfg(not(any(windows, unix)))]
        let _ = flags;
        c.spawn().map(|_| ())
    };
    // DETACHED_PROCESS | CREATE_NO_WINDOW, and out of the caller's job object if that is allowed
    attempt(0x0800_0008 | 0x0100_0000).or_else(|_| attempt(0x0800_0008))
}

/// the link thread: connect, read replies, and start over when the connection is lost
fn manage(tx: Sender<Reply>, wake: Wake, writer: Arc<Mutex<Option<TcpStream>>>, opts: RemoteOptions, auto_start: Arc<AtomicBool>, closed: Arc<AtomicBool>) {
    let mut last_start: Option<Instant> = None;
    let mut delay = Duration::from_millis(100);
    while !closed.load(Ordering::Acquire) {
        match connect_once() {
            Ok(stream) => {
                delay = Duration::from_millis(100);
                let Ok(read_half) = stream.try_clone() else { continue };
                if let Ok(mut w) = writer.lock() {
                    if closed.load(Ordering::Acquire) {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        return; // the Link was dropped while we were connecting
                    }
                    *w = Some(stream);
                    if let Some(s) = w.as_mut() {
                        let _ = s.write_all(b"\"Status\"\n");
                    }
                }
                let mut reader = BufReader::new(read_half);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if let Ok(r) = serde_json::from_str::<Reply>(&line) {
                                if tx.send(r).is_err() {
                                    return; // the Link was dropped
                                }
                                wake();
                            }
                        }
                    }
                }
                if let Ok(mut w) = writer.lock() {
                    *w = None;
                }
                if closed.load(Ordering::Acquire) {
                    return;
                }
                if tx.send(Reply::Gone).is_err() {
                    return;
                }
                wake();
            }
            Err(_) => {
                if auto_start.load(Ordering::Relaxed) && last_start.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
                    let _ = start_daemon(&opts);
                    last_start = Some(Instant::now());
                }
                std::thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_secs(2));
            }
        }
    }
}
