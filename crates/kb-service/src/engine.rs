//! The engine loop: suggestions, autocorrect and word learning for any number of clients, one request at a time.
//! It runs on a thread inside the tray process (see `host.rs`), or inside a test (`Link::local`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Instant;

use kb_core::{FixStatus, Keyboard, Lexicon};

use crate::proto::{Choice, Fixed, Job, Reply, Which};

static K0: &[u8] = include_bytes!("../../../models/k0.kbm");
static K4: &[u8] = include_bytes!("../../../models/k4.kbm");
static K5: &[u8] = include_bytes!("../../../models/k5.kbm");
const SEED: &str = include_str!("../../../models/hinglish_seed.txt");

/// where answers for one client go, and the newest request number it has made (older ones are not worth computing)
pub trait Sink: Send + Sync {
    fn send(&self, r: Reply);
    fn latest(&self) -> &AtomicU64;
}

pub type Msg = (Arc<dyn Sink>, Job);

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
        let _ = std::fs::write(&lex_path, kb.lex.to_text());
    };
    while let Ok(first) = rx.recv() {
        let mut msgs = vec![first];
        while let Ok(m) = rx.try_recv() {
            msgs.push(m);
        }
        // per client only its newest suggestion is worth computing; fixes and word counts all run, in order (every
        // typed word must be seen so it can be learned, and a fix is cheap)
        let mut last_suggest: HashMap<usize, usize> = HashMap::new();
        for (i, (s, j)) in msgs.iter().enumerate() {
            if matches!(j, Job::Suggest { .. }) {
                last_suggest.insert(key(s), i);
            }
        }
        for (i, (sink, job)) in msgs.into_iter().enumerate() {
            match job {
                Job::Suggest { seq, ctx, want_all, words } => {
                    if last_suggest.get(&key(&sink)) != Some(&i) || sink.latest().load(Ordering::Relaxed) != seq {
                        continue;
                    }
                    let t = Instant::now();
                    let complete = if words { kb.complete_words(&ctx) } else { kb.complete(&ctx) };
                    let quiet = complete.is_none();
                    sink.send(Reply::Quick { seq, complete, ms: t.elapsed().as_secs_f64() * 1000.0 });
                    if sink.latest().load(Ordering::Relaxed) != seq {
                        continue;
                    }
                    let t = Instant::now();
                    let opts = if quiet && !want_all { Vec::new() } else { kb.complete_options_only(&ctx, 6) };
                    let opts = opts.into_iter().map(|o| Choice { text: o.text, chance: o.chance, value: o.value }).collect();
                    let letters = kb.next_letters(&ctx, 3);
                    sink.send(Reply::Options { seq, opts, letters, ms: t.elapsed().as_secs_f64() * 1000.0 });
                }
                Job::Cancel { .. } => {} // the connection already acted on it
                Job::Fix { ctx, complete } => {
                    let t = Instant::now();
                    let fix = kb.fix_options_full(&ctx, complete).map(|f| Fixed { fixed: f.status == FixStatus::Fixed, typed: f.typed, applied: f.applied });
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
