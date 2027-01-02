//! The listening side: accepts clients on the loopback interface, checks their secret, and passes their requests to the
//! engine loop. One thread per connection; all of them are blocked (zero CPU) until a client says something.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::engine::{Msg, Sink};
use crate::proto::{Hello, Job, Reply, VERSION, Welcome};

/// a request line is small; anything bigger is not a client of ours
const MAX_LINE: u64 = 1 << 20;
/// answers queued for one client before newer ones are dropped: a client that stops reading must never hold up the
/// engine or the other clients
const OUT_QUEUE: usize = 64;

struct Conn {
    out: Mutex<Option<SyncSender<String>>>,
    latest: AtomicU64,
}

impl Sink for Conn {
    fn send(&self, r: Reply) {
        let Ok(mut line) = serde_json::to_string(&r) else { return };
        line.push('\n');
        let Ok(out) = self.out.lock() else { return };
        if let Some(tx) = out.as_ref() {
            match tx.try_send(line) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {}
            }
        }
    }
    fn latest(&self) -> &AtomicU64 {
        &self.latest
    }
}

impl Conn {
    /// stop accepting answers for this connection (the writer thread ends after the queued ones)
    fn close(&self) {
        if let Ok(mut out) = self.out.lock() {
            out.take();
        }
    }
}

/// a line of at most MAX_LINE bytes; None at the end of the stream, an error for an over-long line
fn read_line(r: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut s = String::new();
    let n = r.by_ref().take(MAX_LINE).read_line(&mut s)?;
    if n == 0 {
        return Ok(None);
    }
    if !s.ends_with('\n') && n as u64 >= MAX_LINE {
        return Err(std::io::Error::other("line too long"));
    }
    Ok(Some(s))
}

fn same(a: &str, b: &str) -> bool {
    // compare without stopping at the first difference
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn handle(stream: TcpStream, token: &str, engine: &Sender<Msg>) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?; // a client must say hello promptly
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut out = stream.try_clone()?;
    let welcome = |out: &mut TcpStream, ok: bool, error: Option<&str>| {
        let w = Welcome { ok, version: VERSION, error: error.map(str::to_string) };
        let _ = out.write_all(format!("{}\n", serde_json::to_string(&w).unwrap_or_default()).as_bytes());
    };
    let hello: Option<Hello> = read_line(&mut reader)?.and_then(|l| serde_json::from_str(&l).ok());
    match hello {
        Some(h) if same(&h.token, token) && h.version == VERSION => welcome(&mut out, true, None),
        Some(h) if h.version != VERSION => return Ok(welcome(&mut out, false, Some("version"))),
        _ => return Ok(welcome(&mut out, false, Some("denied"))),
    }
    reader.get_ref().set_read_timeout(None)?;
    // answers are written on their own thread: a client that stops reading can fill its small queue, never the engine
    let (tx, orx) = sync_channel::<String>(OUT_QUEUE);
    let mut writer_stream = stream.try_clone()?;
    let writer = std::thread::Builder::new().name("client-writer".into()).spawn(move || {
        while let Ok(line) = orx.recv() {
            if writer_stream.write_all(line.as_bytes()).is_err() {
                let _ = writer_stream.shutdown(Shutdown::Both);
                break;
            }
        }
    })?;
    let conn = Arc::new(Conn { out: Mutex::new(Some(tx)), latest: AtomicU64::new(0) });
    let sink: Arc<dyn Sink> = conn.clone();
    let result = (|| -> std::io::Result<()> {
        while let Some(line) = read_line(&mut reader)? {
            let Ok(job) = serde_json::from_str::<Job>(&line) else { continue };
            match &job {
                // acted on at once, even while the engine is busy with an older request: that is what lets it skip the old one
                Job::Suggest { seq, .. } | Job::SuggestQuick { seq, .. } | Job::Cancel { seq } => {
                    conn.latest.fetch_max(*seq, Ordering::Relaxed);
                }
                Job::Fix { seq, .. } if *seq > 0 => {
                    conn.latest.fetch_max(*seq, Ordering::Relaxed);
                }
                _ => {}
            }
            if engine.send((sink.clone(), job)).is_err() {
                break; // the engine has stopped
            }
        }
        Ok(())
    })();
    conn.close();
    let _ = writer.join();
    result
}

/// Accepts clients for as long as the listener lives.
pub fn serve(listener: TcpListener, token: String, engine: Sender<Msg>) {
    serve_until(listener, token, engine, Arc::new(AtomicBool::new(false)))
}

/// Accepts clients until `stop` is set (the caller then makes one more connection to wake it). When it stops it also
/// closes every connection still open, so each client sees the engine go and can look for the next one.
pub fn serve_until(listener: TcpListener, token: String, engine: Sender<Msg>, stop: Arc<AtomicBool>) {
    let open: Arc<Mutex<Vec<(u64, TcpStream)>>> = Arc::new(Mutex::new(Vec::new()));
    let mut next = 0u64;
    for stream in listener.incoming() {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let Ok(stream) = stream else { continue };
        let id = next;
        next += 1;
        if let (Ok(copy), Ok(mut list)) = (stream.try_clone(), open.lock()) {
            list.push((id, copy));
        }
        let (token, engine, open) = (token.clone(), engine.clone(), open.clone());
        let _ = std::thread::Builder::new().name("client".into()).spawn(move || {
            let _ = handle(stream, &token, &engine);
            if let Ok(mut list) = open.lock() {
                list.retain(|(i, _)| *i != id);
            }
        });
    }
    if let Ok(list) = open.lock() {
        for (_, s) in list.iter() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}
