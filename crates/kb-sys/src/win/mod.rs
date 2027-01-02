//! Suggestions in every text box of Windows, started and stopped inside the main program's process.
//!
//! Threads, each blocked until it has something to do (so an idle system costs nothing):
//! * **hook**: the keyboard and mouse hooks and the focus events. Does almost nothing, see [`hook`].
//! * **inspector**: looks at the focused box (password? excluded program?), see [`focus`].
//! * **caret**: finds where the caret really is, so the box follows it.
//! * **worker**: owns the [`Brain`], talks to the engine, and carries out what the brain decides.
//! * **overlay**: the suggestion box, see [`overlay`].
//!
//! [`start`] starts them; dropping the returned [`Running`] ends every one of them (see [`Running`]'s `Drop`).

pub mod focus;
pub mod hook;
pub mod inject;
pub mod overlay;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use kb_service::{Fixed, Job, Link, RemoteOptions, Reply, Wake, Which, paths};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};

use crate::Options;
use crate::brain::{Brain, Key, Out};
use focus::Verdict;

pub enum Ev {
    /// a key from the hook; the number is the user-input counter right after that key
    Key(Key, u64),
    /// the focus may have moved: follow nothing until the verdict arrives (the number counts these events)
    Pending(u64),
    /// the verdict, and the number of the newest `Pending` it is good for
    Focus(Verdict, u64),
    /// the engine has an answer
    Wake,
    /// corrections on or off
    Autocorrect(bool),
    /// one suggestion or up to three in the box
    More(bool),
    /// suggestions that run on over several words, or only the word being typed
    Words(bool),
    /// end the worker thread
    Stop,
}

/// where things stood when a fix was asked for: a fix may only be applied while the user has not typed, clicked or
/// switched windows since, and the same window still has the focus
struct FixGuard {
    ctx: String,
    mark: u64,
    window: isize,
}

/// carry out what the brain decided; returns false when a correction had to be dropped and everything should be
/// forgotten (the text in the program no longer matches what the brain recorded)
#[allow(clippy::too_many_arguments)]
fn perform(outs: Vec<Out>, link: &Link, brain: &mut Brain, guards: &mut Vec<FixGuard>, inject_guard: &mut Option<(u64, isize)>, key_mark: u64) -> bool {
    for o in outs {
        match o {
            Out::Send(job) => {
                if let Job::Fix { ref ctx, .. } = job {
                    guards.push(FixGuard { ctx: ctx.clone(), mark: key_mark, window: inject::foreground_window() });
                }
                link.send(job);
            }
            Out::Show { prefix, items, sel } => overlay::show(&prefix, &items, sel),
            Out::Arrow { down } => inject::arrow(down),
            Out::Hide => overlay::hide(),
            Out::Type(s) => inject::replace(0, &s),
            Out::Replace { delete, insert } => {
                let (mark, window) = inject_guard.take().unwrap_or_else(|| (hook::input_seq(), inject::foreground_window()));
                if !inject::replace_checked(delete, &insert, mark, window) {
                    // the user typed, clicked or switched away while this was being applied: forget the text and
                    // wait for the next box/key so nothing later is corrected against a wrong record
                    guards.clear();
                    for o in brain.reset() {
                        match o {
                            Out::Send(j) => link.send(j),
                            Out::Hide => overlay::hide(),
                            _ => {}
                        }
                    }
                    return false;
                }
            }
        }
    }
    true
}

fn worker(rx: Receiver<Ev>, link: Link, track: Sender<()>, autocorrect: bool, more: bool, words: bool) {
    let mut brain = Brain::new();
    brain.set_autocorrect(autocorrect);
    brain.set_more(more);
    brain.set_words(words);
    // After a click or a change of focus nothing is followed until the inspector has looked at the box, which can take a
    // good while in a browser. Keys typed in the meantime are kept and replayed once the box is known to be a text box,
    // or the first letters of a word would be missing from what is followed (and a correction would leave them behind).
    let mut newest = 0u64;
    let mut waiting = false;
    let mut held: Vec<(Key, u64)> = Vec::new();
    let mut guards: Vec<FixGuard> = Vec::new();
    let mut inject_guard: Option<(u64, isize)> = None;
    let mut key_mark = hook::input_seq();
    while let Ok(ev) = rx.recv() {
        let mut outs = match ev {
            Ev::Stop => break,
            Ev::Autocorrect(on) => {
                brain.set_autocorrect(on);
                continue;
            }
            Ev::More(on) => brain.set_more(on),
            Ev::Words(on) => brain.set_words(on),
            Ev::Key(k, mark) if waiting => {
                if held.len() < 256 {
                    held.push((k, mark));
                }
                continue;
            }
            Ev::Key(k, mark) => {
                // remember the input counter of the key being handled, so a fix started by it can tell whether
                // anything was typed after it (even before the next key event is processed here)
                key_mark = mark;
                brain.key(k)
            }
            Ev::Pending(n) => {
                newest = n;
                waiting = true;
                guards.clear();
                focus::forget_caret();
                brain.set_focus(false, false)
            }
            Ev::Focus(_, n) if n < newest => continue, // an answer for a look that is out of date; a newer one is coming
            Ev::Focus(v, _) => {
                waiting = false;
                let mut o = brain.set_focus(v.allowed, v.learn);
                for (k, m) in held.drain(..) {
                    key_mark = m;
                    o.extend(brain.key(k));
                }
                o
            }
            Ev::Wake => {
                let mut all = Vec::new();
                while let Ok(r) = link.try_recv() {
                    match r {
                        Reply::Fixed { ctx, fix: Some(f), ms } => {
                            let guard = guards.iter().position(|g| g.ctx == ctx).map(|i| guards.remove(i));
                            let ok = guard.as_ref().is_some_and(|g| hook::input_seq() == g.mark && inject::foreground_window() == g.window);
                            let reply = if ok {
                                Reply::Fixed { ctx, fix: Some(f), ms }
                            } else {
                                // stale, or for a window that lost the focus: never type it, but still count the word
                                let word = f.typed;
                                Reply::Fixed { ctx, fix: Some(Fixed { fixed: false, typed: word.clone(), applied: word }), ms }
                            };
                            let got = brain.reply(&reply);
                            if ok && got.iter().any(|o| matches!(o, Out::Replace { .. })) {
                                if let Some(g) = guard {
                                    inject_guard = Some((g.mark, g.window));
                                }
                            }
                            all.extend(got);
                        }
                        Reply::Fixed { ctx, fix: None, ms } => {
                            guards.retain(|g| g.ctx != ctx);
                            all.extend(brain.reply(&Reply::Fixed { ctx, fix: None, ms }));
                        }
                        r => all.extend(brain.reply(&r)),
                    }
                }
                all
            }
        };
        // a burst of keys: the hook may already have sent more, so do not let the box flicker for each one
        outs.dedup_by(|a, b| matches!((&*a, &*b), (Out::Hide, Out::Hide)));
        if outs.iter().any(|o| matches!(o, Out::Show { .. })) {
            let _ = track.send(()); // find the caret again, so the box follows it
        }
        let _ = perform(outs, &link, &mut brain, &mut guards, &mut inject_guard, key_mark);
        hook::TAB_SWALLOW.store(brain.tab_is_accept(), Ordering::Release);
        hook::NAV_SWALLOW.store(brain.nav_is_choice(), Ordering::Release);
        hook::UNDO_SWALLOW.store(brain.backspace_is_undo(), Ordering::Release);
    }
    // dropping the link ends an embedded engine's thread
}

/// one copy at a time per process: the hooks and the suggestion box are process-wide
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Everything that is running. Dropping it (or `SystemWide::stop`) uninstalls the hooks, closes the box and joins every
/// thread, in this order: hook (no more keys), worker (drops the engine link), inspector and caret (their channels
/// closed), overlay (destroys its window). Then it is safe to [`start`] again.
pub struct Running {
    tx: Sender<Ev>,
    hook_tid: u32,
    overlay_tid: u32,
    hook: Option<JoinHandle<()>>,
    worker: Option<JoinHandle<()>>,
    inspector: Option<JoinHandle<()>>,
    caret: Option<JoinHandle<()>>,
    overlay: Option<JoinHandle<()>>,
}

pub fn start(opts: Options) -> Result<Running, String> {
    if ACTIVE.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return Err("system-wide suggestions are already running in this process".into());
    }
    let (tx, rx) = channel::<Ev>();
    let mut r = Running { tx, hook_tid: 0, overlay_tid: 0, hook: None, worker: None, inspector: None, caret: None, overlay: None };
    // on an error `r` is dropped, which stops whatever was started and clears ACTIVE
    r.launch(opts, rx)?;
    Ok(r)
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>, String> {
    std::thread::Builder::new().name(name.into()).spawn(f).map_err(|e| format!("could not start the {name} thread: {e}"))
}

/// ask a thread with a message queue to leave its message loop
fn quit_thread(tid: u32) {
    for _ in 0..50 {
        // SAFETY: posting WM_QUIT to a thread of this process
        if unsafe { PostThreadMessageW(tid, WM_QUIT, Default::default(), Default::default()) }.is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl Running {
    fn launch(&mut self, opts: Options, rx: Receiver<Ev>) -> Result<(), String> {
        // SAFETY: a process-wide setting; it fails harmlessly when the program has set it already
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        hook::reset();
        focus::reset();
        overlay::reset();
        overlay::set_ghost(opts.ghost_text);

        let (otx, orx) = channel();
        self.overlay = Some(spawn("kbsys-overlay", move || overlay::run(otx))?);
        self.overlay_tid = match orx.recv() {
            Ok(Ok(tid)) => tid,
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err("the suggestion box thread stopped".into()),
        };

        let wake_tx = self.tx.clone();
        let wake: Wake = Arc::new(move || {
            let _ = wake_tx.send(Ev::Wake);
        });
        let link = if opts.embedded {
            Link::local(Which::K5, paths::lexicon_path(), wake)
        } else {
            // the engine is hosted by this process (kb_service::Host); never start a separate program
            let mut o = RemoteOptions::new();
            o.start_if_missing = false;
            Link::remote(wake, o)
        };

        let (itx, irx) = channel::<()>();
        let ins_tx = self.tx.clone();
        let excluded = focus::Excluded::load();
        self.inspector = Some(spawn("kbsys-inspector", move || focus::run(irx, ins_tx, excluded))?);
        let (ttx, trx) = channel::<()>();
        self.caret = Some(spawn("kbsys-caret", move || focus::track(trx))?);
        self.worker = Some(spawn("kbsys-worker", move || worker(rx, link, ttx, opts.autocorrect, opts.more_suggestions, opts.more_words))?);

        let (hready_tx, hready_rx) = channel();
        let hook_tx = self.tx.clone();
        let first = itx.clone();
        self.hook = Some(spawn("kbsys-hook", move || hook::run(hook_tx, itx, hready_tx))?);
        self.hook_tid = match hready_rx.recv() {
            Ok(Ok(tid)) => tid,
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err("the keyboard hook thread stopped".into()),
        };
        let _ = first.send(()); // find out about the box that has the focus right now
        Ok(())
    }

    pub fn set_autocorrect(&self, on: bool) {
        let _ = self.tx.send(Ev::Autocorrect(on));
    }

    pub fn set_ghost_text(&self, on: bool) {
        overlay::set_ghost(on);
    }

    pub fn set_more_words(&self, on: bool) {
        let _ = self.tx.send(Ev::Words(on));
    }

    pub fn set_more_suggestions(&self, on: bool) {
        let _ = self.tx.send(Ev::More(on));
    }

    fn shutdown(&mut self) {
        // 1. the hooks first: no more keys, and nothing is kept from the program any more
        if self.hook_tid != 0 {
            quit_thread(self.hook_tid);
            self.hook_tid = 0;
        }
        join(self.hook.take());
        // 2. the worker (its engine link goes with it, and the caret thread's channel closes)
        let _ = self.tx.send(Ev::Stop);
        join(self.worker.take());
        // 3. the inspector ends when the hook thread has dropped its sender, the caret thread when the worker has
        join(self.inspector.take());
        join(self.caret.take());
        // 4. the suggestion box last, as the others may still have been moving it
        if self.overlay_tid != 0 {
            quit_thread(self.overlay_tid);
            self.overlay_tid = 0;
        }
        join(self.overlay.take());
        hook::reset();
        focus::reset();
        overlay::reset();
        ACTIVE.store(false, Ordering::Release);
    }
}

fn join(h: Option<JoinHandle<()>>) {
    if let Some(h) = h {
        let _ = h.join();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.shutdown();
    }
}
