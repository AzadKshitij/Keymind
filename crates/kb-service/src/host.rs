//! The engine inside a program of ours: what the tray process runs so that windows (other processes of the same
//! program) and the system-wide module reach it over the loopback connection, over a local socket.
//!
//! Starting one writes the discovery note (port and secret) in the data folder; stopping removes it again. Nothing
//! stays behind: `stop` ends the engine thread and the listener thread.

use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::engine::{self, Msg, Sink};
use crate::paths::{self, Discovery};
use crate::proto::{Job, Reply, Which};

pub struct HostOptions {
    pub which: Which,
    /// the personal word list
    pub lexicon: PathBuf,
    /// the Hinglish word list starts on or off
    pub hinglish: bool,
}

pub struct Host {
    port: u16,
    pid: u32,
    stop: Arc<AtomicBool>,
    tx: Sender<Msg>,
    engine: Option<JoinHandle<()>>,
    accept: Option<JoinHandle<()>>,
}

/// a client that wants no answers: used to send the engine its last order
struct Nobody(AtomicU64);

impl Sink for Nobody {
    fn send(&self, _r: Reply) {}
    fn latest(&self) -> &AtomicU64 {
        &self.0
    }
}

impl Host {
    /// Starts the engine and the listener (on a free loopback port, or `KB_PORT`).
    pub fn start(o: HostOptions) -> io::Result<Host> {
        let port: u16 = std::env::var("KB_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(0);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let port = listener.local_addr()?.port();
        let token = paths::random_token();
        let pid = std::process::id();
        paths::write_discovery(&Discovery { port, token: token.clone(), pid })?;

        let (tx, rx) = channel::<Msg>();
        let stop = Arc::new(AtomicBool::new(false));
        let accept = {
            let (tx, stop) = (tx.clone(), stop.clone());
            std::thread::Builder::new().name("accept".into()).spawn(move || crate::server::serve_until(listener, token, tx, stop))?
        };
        let engine = std::thread::Builder::new().name("engine".into()).spawn(move || engine::run_with(rx, o.which, o.lexicon, o.hinglish))?;
        Ok(Host { port, pid, stop, tx, engine: Some(engine), accept: Some(accept) })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Ends the engine and the listener and removes the discovery note. Clients see their connection close.
    pub fn stop(mut self) {
        self.shut();
    }

    fn shut(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.tx.send((Arc::new(Nobody(AtomicU64::new(0))), Job::Shutdown));
        // the listener is blocked in accept: one connection wakes it so it sees the flag
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        if let Some(h) = self.engine.take() {
            let _ = h.join();
        }
        if let Some(h) = self.accept.take() {
            let _ = h.join();
        }
        paths::remove_discovery_if_mine(self.pid);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if self.engine.is_some() {
            self.shut();
        }
    }
}
