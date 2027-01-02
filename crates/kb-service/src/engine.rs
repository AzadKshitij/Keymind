//! The engine loop: suggestions, autocorrect and word learning for any number of clients, one request at a time.
//! It runs on a thread inside the tray process (see `host.rs`), or inside a test (`Link::local`).
//!
//! Typing in another app only needs the quick completion, and it needs it before the next key arrives. The beam
//! search for alternatives runs on a short idle pause instead, and stops as soon as a newer key cancels it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use kb_core::{FixStatus, Keyboard, Lexicon};

use crate::proto::{Choice, Fixed, Job, Reply, Which};

static K0: &[u8] = include_bytes!("../../../models/k0.kbm");
static K4: &[u8] = include_bytes!("../../../models/k4.kbm");
static K5: &[u8] = include_bytes!("../../../models/k5.kbm");
const SEED: &str = include_str!("../../../models/hinglish_seed.txt");

/// how long the engine waits after a key before spending time on alternatives and next letters
const OPTIONS_DELAY: Duration = Duration::from_millis(60);

/// where answers for one client go, and the newest request number it has made (older ones are not worth computing)
pub trait Sink: Send + Sync {
    fn send(&self, r: Reply);
    fn latest(&self) -> &AtomicU64;
}

pub type Msg = (Arc<dyn Sink>, Job);

struct Pending {
    due: Instant,
    seq: u64,
    ctx: String,
    sink: Arc<dyn Sink>,
}

fn make_keyboard(which: Which, carry: Option<Lexicon>, lex_path: &PathBuf, seed_on: bool) -> Keyboard {
    let bytes = match which {
        Which::K0 => K0,
        Which::K4 => K4,
        Which::K5 => K5,
    };
    let mut kb = Keyboard::from_bytes(bytes).expect("the compiled-in model is valid");
    let mut lex = match carry {
        Some(l) => l,
        None => {
            let mut l = Lexicon::with_seed(SEED.lines());
            if let Ok(t) = std::fs::read_to_string(lex_path) {
                l.load_text(&t);
            }
            l.use_seed = seed_on;
            l
        }
    };
    lex.version += 1;
    kb.lex = lex;
    kb
}

fn key(s: &Arc<dyn Sink>) -> usize {
    Arc::as_ptr(s) as *const () as usize
}

/// compute the alternatives and next letters that were deferred after a quick answer
fn send_options(kb: &mut Keyboard, p: Pending) {
    let Pending { seq, ctx, sink, .. } = p;
    if sink.latest().load(Ordering::Relaxed) != seq {
        return;
    }
    let check = {
        let sink = sink.clone();
        move || sink.latest().load(Ordering::Relaxed) != seq
    };
    let t = Instant::now();
    let opts = catch_unwind(AssertUnwindSafe(|| kb.complete_options_only_cancellable(&ctx, 6, &check))).unwrap_or_default();
    if check() {
        return;
    }
    let opts = opts.into_iter().map(|o| Choice { text: o.text, chance: o.chance, value: o.value }).collect();
    let letters = catch_unwind(AssertUnwindSafe(|| kb.next_letters(&ctx, 3))).unwrap_or_default();
    sink.send(Reply::Options { seq, opts, letters, ms: t.elapsed().as_secs_f64() * 1000.0 });
}

/// run every pending options job whose pause has elapsed
fn fire_due(pending: &mut HashMap<usize, Pending>, kb: &mut Keyboard) {
    let now = Instant::now();
    let due: Vec<usize> = pending.iter().filter(|(_, p)| p.due <= now).map(|(&k, _)| k).collect();
    for k in due {
        if let Some(p) = pending.remove(&k) {
            send_options(kb, p);
        }
    }
}

/// Runs until every sender is gone or a `Shutdown` arrives.
pub fn run(rx: Receiver<Msg>, which: Which, lex_path: PathBuf) {
    run_with(rx, which, lex_path, true)
}

/// Like [`run`], but starting with the Hinglish word list on or off (so the choice survives a restart).
pub fn run_with(rx: Receiver<Msg>, which: Which, lex_path: PathBuf, seed_on: bool) {
    let mut seed_on = seed_on;
    let mut kb = make_keyboard(which, None, &lex_path, seed_on);
    let mut which = which;
    let save = |kb: &Keyboard| {
        if let Some(dir) = lex_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // write beside the file and rename over it, so a crash or full disk never leaves a half-written word list
        let mut tmp = lex_path.clone().into_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        if std::fs::write(&tmp, kb.lex.to_text()).is_ok() {
            let _ = std::fs::rename(&tmp, &lex_path);
        }
    };
    let mut pending: HashMap<usize, Pending> = HashMap::new();
    loop {
        fire_due(&mut pending, &mut kb);
        let first = if pending.is_empty() {
            match rx.recv() {
                Ok(m) => m,
                Err(_) => break,
            }
        } else {
            let wait = pending.values().map(|p| p.due.saturating_duration_since(Instant::now())).min().unwrap_or(OPTIONS_DELAY);
            match rx.recv_timeout(wait) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        };
        let mut msgs = vec![first];
        while let Ok(m) = rx.try_recv() {
            msgs.push(m);
        }
        // per client only its newest suggestion is worth computing; fixes and word counts all run, in order (every
        // typed word must be seen so it can be learned, and a fix is cheap)
        let mut last_suggest: HashMap<usize, usize> = HashMap::new();
        for (i, (s, j)) in msgs.iter().enumerate() {
            if matches!(j, Job::Suggest { .. } | Job::SuggestQuick { .. }) {
                last_suggest.insert(key(s), i);
            }
        }
        for (i, (sink, job)) in msgs.into_iter().enumerate() {
            match job {
                Job::Suggest { seq, ctx, want_all, words } => {
                    if last_suggest.get(&key(&sink)) != Some(&i) || sink.latest().load(Ordering::Relaxed) != seq {
                        continue;
                    }
                    pending.remove(&key(&sink));
                    let t = Instant::now();
                    let complete = catch_unwind(AssertUnwindSafe(|| if words { kb.complete_words(&ctx) } else { kb.complete(&ctx) })).unwrap_or(None);
                    sink.send(Reply::Quick { seq, complete, ms: t.elapsed().as_secs_f64() * 1000.0 });
                    if sink.latest().load(Ordering::Relaxed) != seq {
                        continue;
                    }
                    // alternatives and next letters wait for a short pause so fast typing is never blocked by them
                    pending.insert(key(&sink), Pending { due: Instant::now() + OPTIONS_DELAY, seq, ctx, sink: sink.clone() });
                    let _ = want_all;
                }
                Job::SuggestQuick { seq, ctx, words } => {
                    if last_suggest.get(&key(&sink)) != Some(&i) || sink.latest().load(Ordering::Relaxed) != seq {
                        continue;
                    }
                    pending.remove(&key(&sink));
                    let t = Instant::now();
                    let complete = catch_unwind(AssertUnwindSafe(|| if words { kb.complete_words(&ctx) } else { kb.complete(&ctx) })).unwrap_or(None);
                    sink.send(Reply::Quick { seq, complete, ms: t.elapsed().as_secs_f64() * 1000.0 });
                }
                Job::Cancel { .. } => {
                    // the connection already acted on it; drop any deferred work for this client
                    pending.remove(&key(&sink));
                }
                Job::Fix { ctx, complete, seq } => {
                    if seq > 0 && sink.latest().load(Ordering::Relaxed) != seq {
                        // the user already typed past this space: do not spend model time on a replacement that
                        // cannot be applied, but still report the typed word so learning can count it
                        let word = ctx.trim_end_matches(' ').rsplit(' ').next().unwrap_or("").to_string();
                        let fix = Some(Fixed { fixed: false, typed: word.clone(), applied: word });
                        sink.send(Reply::Fixed { ctx, fix, ms: 0.0 });
                        continue;
                    }
                    let t = Instant::now();
                    let fix = catch_unwind(AssertUnwindSafe(|| kb.fix_options_full(&ctx, complete))).unwrap_or(None).map(|f| Fixed { fixed: f.status == FixStatus::Fixed, typed: f.typed, applied: f.applied });
                    sink.send(Reply::Fixed { ctx, fix, ms: t.elapsed().as_secs_f64() * 1000.0 });
                }
                Job::Observe(w) => {
                    if kb.observe(&w) {
                        save(&kb);
                        sink.send(Reply::Learned { word: w, count: kb.lex.learned.len() });
                    }
                }
                Job::SeedOn(on) => {
                    seed_on = on;
                    kb.lex.set_seed(on);
                }
                Job::ForgetAll => {
                    kb.lex.reset();
                    save(&kb);
                    sink.send(Reply::Learned { word: String::new(), count: 0 });
                }
                Job::Switch(w) => {
                    pending.clear();
                    if w != which {
                        let carry = std::mem::take(&mut kb.lex);
                        kb = make_keyboard(w, Some(carry), &lex_path, seed_on);
                        which = w;
                    }
                    sink.send(Reply::Ready { which, params: kb.model.n_params(), learned: kb.lex.learned.len(), seed: seed_on });
                }
                Job::Status => sink.send(Reply::Ready { which, params: kb.model.n_params(), learned: kb.lex.learned.len(), seed: seed_on }),
                Job::Shutdown => return,
            }
        }
    }
}
