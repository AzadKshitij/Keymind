//! The keyboard's decisions on top of the language model: when to complete and how far, when a typed word is
//! worth replacing, which letters come next. A port of the authors' reference `predict.py` (makes-sense, Apache-2.0,
//! `--mode lm`) with a KV cache instead of re-reading the whole context for every step.
use crate::lexicon::Lexicon;
use crate::model::{Config, Loaded, Model, Out, Rules, State, softmax};
use crate::rules::RuleLayer;
use crate::tok::{self, EOS, NSPECIAL, SYMBOLS, ZERO, decode, encode, is_in_word_id};
use crate::words::{WordList, WordSet};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

pub const MAX_ANSWER: usize = 16;
pub const MAX_LISTED: usize = 32;
/// Longest context the keyboard engine uses, even when a model was trained with a longer window.
pub const MAX_CONTEXT: usize = 192;
/// Recently parked prefix states kept for context switches (freed oldest first).
const PREFIX_HISTORY: usize = 2;
const PENALTY: f64 = 2.0;
/// how sure the model must be of a whole phrase (the typed word's ending and the words after it) before the words
/// after the first are offered; measured: about half of such phrases are exactly right
pub const PHRASE_CHANCE: f64 = 0.4;

const LIKELY: [Kind; 5] = [Kind::NearKey, Kind::Swapped, Kind::Missing, Kind::Doubled, Kind::ExtraNear];
const KINDS: [Kind; 7] = [Kind::NearKey, Kind::FarKey, Kind::Swapped, Kind::Missing, Kind::Doubled, Kind::ExtraNear, Kind::ExtraFar];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NearKey,
    FarKey,
    Swapped,
    Missing,
    Doubled,
    ExtraNear,
    ExtraFar,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::NearKey => "near-key",
            Kind::FarKey => "far-key",
            Kind::Swapped => "swapped",
            Kind::Missing => "missing",
            Kind::Doubled => "doubled",
            Kind::ExtraNear => "extra-near",
            Kind::ExtraFar => "extra-far",
        }
    }
}

// ---- small text helpers (all by Unicode scalar, like the Python reference) -------------------------------------

fn is_in_word(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '\''
}

fn clean(t: &str) -> String {
    t.chars().filter(|&c| c != '<' && c != '>').collect()
}

fn tail_of(t: &[char], room: usize) -> &[char] {
    if t.len() <= room {
        return t;
    }
    let cut = &t[t.len() - room..];
    match cut.iter().position(|&c| c == ' ') {
        Some(i) => &cut[i + 1..],
        None => cut,
    }
}

/// (starts with BOS, text) exactly as the reference's `window`
fn window(text: &str, room: usize) -> (bool, Vec<char>) {
    let t: Vec<char> = clean(text).chars().collect();
    if t.len() + 1 <= room { (true, t) } else { (false, tail_of(&t, room).to_vec()) }
}

fn ids_for(text: &str, room: usize) -> Vec<u8> {
    let (bos, t) = window(text, room);
    encode(&t.iter().collect::<String>(), bos)
}

fn recase(word: &str, like: &str) -> String {
    let n = like.chars().count();
    let has_up = like.chars().any(char::is_uppercase);
    let has_low = like.chars().any(char::is_lowercase);
    if n > 1 && has_up && !has_low {
        return word.to_uppercase();
    }
    if like.chars().next().is_some_and(char::is_uppercase) {
        let mut cs = word.chars();
        return match cs.next() {
            Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
            None => String::new(),
        };
    }
    word.to_string()
}

fn last_word(ctx: &str) -> &str {
    let t = ctx.trim_end_matches(' ');
    t.rsplit(' ').next().unwrap_or("")
}

/// replace the final word of `s` (which has no trailing spaces) with `word`
fn replace_last_word(s: &str, word: &str) -> String {
    let t = s.trim_end_matches(' ');
    let cut = t.rfind(' ').map_or(0, |i| i + 1);
    format!("{}{}", &t[..cut], word)
}

fn argmax(p: &[f32]) -> usize {
    let mut best = 0;
    for (i, &v) in p.iter().enumerate() {
        if v > p[best] {
            best = i;
        }
    }
    best
}

// ---- keyboard geometry and edit classification ------------------------------------------------------------

/// are two keys neighbours on a QWERTY layout (rows staggered by 0, 0.25 and 0.75 of a key)?
fn near_keys(a: char, b: char) -> bool {
    fn spot(c: char) -> Option<(f64, f64)> {
        const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
        const SHIFT: [f64; 3] = [0.0, 0.25, 0.75];
        ROWS.iter().enumerate().find_map(|(r, row)| row.find(c).map(|i| (r as f64, i as f64 + SHIFT[r])))
    }
    match (spot(a), spot(b)) {
        (Some((ra, xa)), Some((rb, xb))) => a != b && (ra - rb).abs() <= 1.0 && (xa - xb).abs() <= 1.1,
        _ => false,
    }
}

fn from(s: &[char], i: usize) -> &[char] {
    if i >= s.len() { &[] } else { &s[i..] }
}

/// What kind of slip turns `meant` into `typed`?
fn edit_kind(meant: &[char], typed: &[char]) -> Option<Kind> {
    let at = meant.iter().zip(typed).position(|(a, b)| a != b).unwrap_or(meant.len().min(typed.len()));
    if typed.len() == meant.len() && at < meant.len() {
        if from(typed, at + 1) == from(meant, at + 1) {
            return Some(if near_keys(meant[at], typed[at]) { Kind::NearKey } else { Kind::FarKey });
        }
        let ts = &typed[at..(at + 2).min(typed.len())];
        let ms: Vec<char> = meant[at..(at + 2).min(meant.len())].iter().rev().cloned().collect();
        if ts == ms.as_slice() && from(typed, at + 2) == from(meant, at + 2) {
            return Some(Kind::Swapped);
        }
    }
    if typed.len() + 1 == meant.len() && from(typed, at) == from(meant, at + 1) {
        return Some(Kind::Missing);
    }
    if typed.len() == meant.len() + 1 && from(typed, at + 1) == from(meant, at) {
        let extra = typed[at];
        if at > 0 && extra == typed[at - 1] {
            return Some(Kind::Doubled);
        }
        let mut beside = Vec::new();
        if at > 0 {
            beside.push(typed[at - 1]);
        }
        if at + 1 < typed.len() {
            beside.push(typed[at + 1]);
        }
        return Some(if beside.iter().any(|&c| near_keys(c, extra)) { Kind::ExtraNear } else { Kind::ExtraFar });
    }
    None
}

/// every string one deletion, transposition, replacement or insertion away from `w` (a-z and the apostrophe)
fn one_edit(w: &[char]) -> Vec<String> {
    const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz'";
    let mut out = Vec::with_capacity(w.len() * 56 + 30);
    let mk = |v: &[char]| v.iter().collect::<String>();
    let mut buf: Vec<char> = Vec::with_capacity(w.len() + 1);
    for i in 0..w.len() {
        buf.clear();
        buf.extend_from_slice(&w[..i]);
        buf.extend_from_slice(&w[i + 1..]);
        out.push(mk(&buf));
    }
    for i in 0..w.len().saturating_sub(1) {
        buf.clear();
        buf.extend_from_slice(w);
        buf.swap(i, i + 1);
        out.push(mk(&buf));
    }
    for i in 0..w.len() {
        for c in LETTERS.chars() {
            buf.clear();
            buf.extend_from_slice(w);
            buf[i] = c;
            out.push(mk(&buf));
        }
    }
    for i in 0..=w.len() {
        for c in LETTERS.chars() {
            buf.clear();
            buf.extend_from_slice(&w[..i]);
            buf.push(c);
            buf.extend_from_slice(&w[i..]);
            out.push(mk(&buf));
        }
    }
    out
}

// ---- results ------------------------------------------------------------------------------------------------

/// one prefix of the greedy continuation: the text so far, the chance the whole text is what the model would write,
/// and whether the next character would end the word
#[derive(Clone, Debug)]
pub struct Step {
    pub text: String,
    pub chance: f64,
    pub at_word_end: bool,
}

#[derive(Clone, Debug)]
pub struct Opt {
    pub text: String,
    pub chance: f64,
    pub value: f64,
}

#[derive(Clone, Debug)]
pub struct FixRow {
    pub word: String,
    pub share: f64,
    pub logp: f64,
    pub kind: Option<Kind>,
    pub keep: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixStatus {
    Listed,
    NotAWord,
    NoCandidates,
    Kept,
    Fixed,
}

#[derive(Clone, Debug)]
pub struct Fix {
    pub typed: String,
    pub status: FixStatus,
    /// "english", "learned" or "seed" for a listed word
    pub source: Option<&'static str>,
    pub options: Vec<FixRow>,
    pub applied: String,
}

// ---- the keyboard -------------------------------------------------------------------------------------------

struct Prefix {
    ids: Vec<u8>,
    state: State,
    logits: Vec<f32>, // at the last position of `ids`; empty if unknown
}

fn blank_prefix(cfg: &Config, context: usize) -> Prefix {
    Prefix { ids: Vec::new(), state: State::new(cfg, context.max(1)), logits: Vec::new() }
}

fn common_prefix(p: &Prefix, ids: &[u8]) -> usize {
    p.ids.iter().zip(ids).take_while(|(a, b)| a == b).count().min(p.state.len)
}

pub struct Keyboard {
    pub model: Model,
    pub rules: Rules,
    text_rules: RuleLayer,
    words: WordSet,
    pub lex: Lexicon,
    synced: u64,
    prefix: Prefix,
    history: Vec<Prefix>,
    in_word: [bool; tok::VOCAB],
}

impl Keyboard {
    pub fn from_loaded(l: Loaded) -> Keyboard {
        let base = WordList::new(l.words.lines());
        let text_rules = RuleLayer::new(l.words.lines());
        let cfg: &Config = &l.model.cfg;
        let context = cfg.ctx.min(MAX_CONTEXT);
        let prefix = blank_prefix(cfg, context);
        let mut in_word = [false; tok::VOCAB];
        for (i, v) in in_word.iter_mut().enumerate() {
            *v = is_in_word_id(i as u8);
        }
        Keyboard { model: l.model, rules: l.rules, text_rules, words: WordSet { base, extra: WordList::default() }, lex: Lexicon::default(), synced: u64::MAX, prefix, history: Vec::new(), in_word }
    }

    fn context(&self) -> usize {
        self.model.cfg.ctx.min(MAX_CONTEXT)
    }

    /// Drop every cached prefix state (used when the model or session changes).
    pub fn clear_prefix_cache(&mut self) {
        let context = self.context();
        self.history.clear();
        self.prefix = blank_prefix(&self.model.cfg, context);
    }

    /// Keep the current prefix for a possible quick return, compacting its K/V to the positions actually used.
    fn park_prefix(&mut self) {
        if self.prefix.ids.is_empty() || self.prefix.state.len == 0 {
            return;
        }
        let context = self.context();
        let old = std::mem::replace(&mut self.prefix, blank_prefix(&self.model.cfg, context));
        let Prefix { ids, state, logits } = old;
        let compact = state.fork(state.len.max(1));
        self.history.insert(0, Prefix { ids, state: compact, logits });
        self.history.truncate(PREFIX_HISTORY);
    }

    pub fn from_bytes(bytes: impl Into<Cow<'static, [u8]>>) -> Result<Keyboard, String> {
        Ok(Self::from_loaded(Model::load(bytes)?))
    }

    pub fn load_file(path: impl AsRef<std::path::Path>) -> Result<Keyboard, String> {
        let bytes = std::fs::read(path.as_ref()).map_err(|e| format!("{}: {e}", path.as_ref().display()))?;
        Self::from_bytes(bytes)
    }

    fn sync(&mut self) {
        if self.synced != self.lex.version {
            self.synced = self.lex.version;
            self.words.extra = WordList::new(self.lex.extra());
        }
    }

    pub fn is_english(&self, w: &str) -> bool {
        self.words.base.contains(w)
    }

    /// Count a committed word for the personal lexicon; true if it was just learned.
    pub fn observe(&mut self, word: &str) -> bool {
        let base = &self.words.base;
        self.lex.observe(word, |w| base.contains(w))
    }

    fn word_source(&self, low: &str) -> &'static str {
        if self.words.base.contains(low) {
            "english"
        } else if self.lex.learned.contains(low) {
            "learned"
        } else {
            "seed"
        }
    }

    /// Make the cached prefix hold exactly `ids` (reusing whatever leading part is already computed) and leave the
    /// logits at its last position.
    fn ensure_prefix(&mut self, ids: &[u8]) {
        let active_same = common_prefix(&self.prefix, ids);
        let active_exact = active_same == ids.len() && active_same == self.prefix.ids.len() && !self.prefix.logits.is_empty();
        if active_exact {
            return;
        }
        // Look through parked states (other windows/input boxes) for a longer matching prefix.
        let mut best: Option<(usize, usize)> = None; // (history index, common prefix)
        for (i, p) in self.history.iter().enumerate() {
            let same = common_prefix(p, ids);
            if same > active_same && best.is_none_or(|(_, b)| same > b) {
                best = Some((i, same));
            }
        }
        if let Some((i, _)) = best {
            let chosen = self.history.remove(i);
            self.park_prefix();
            self.prefix = chosen;
            let context = self.context();
            if self.prefix.state.cap() < context {
                let grown = self.prefix.state.fork(context);
                self.prefix.state = grown;
            }
            if common_prefix(&self.prefix, ids) == ids.len() && self.prefix.ids.len() == ids.len() && !self.prefix.logits.is_empty() {
                return;
            }
        } else if active_same == 0 && !self.prefix.ids.is_empty() {
            // a different box/context: keep the old prefix around, start a fresh one
            self.park_prefix();
        }
        let same = common_prefix(&self.prefix, ids);
        // keep at most ids.len()-1 positions so the last token is always run (it yields the logits)
        let keep = same.min(ids.len().saturating_sub(1));
        self.prefix.state.truncate(keep);
        self.prefix.logits = self.model.forward(None, &mut self.prefix.state, &ids[keep..], Out::Last);
        self.prefix.ids = ids.to_vec();
    }

    fn only_listed(&self, probs: &[f32], word: &str, listed: &[String]) -> Vec<f32> {
        let mut keep = [false; tok::VOCAB];
        if listed.iter().any(|w| w == word) {
            for (i, k) in keep.iter_mut().enumerate() {
                *k = !self.in_word[i];
            }
        }
        let n = word.chars().count();
        for w in listed {
            if w.chars().count() > n && w.starts_with(word) {
                if let Some(c) = w.chars().nth(n).and_then(tok::stoi) {
                    keep[c as usize] = true;
                }
            }
        }
        let mut kept: Vec<f32> = probs.iter().zip(keep).map(|(&p, k)| if k { p } else { 0.0 }).collect();
        let s: f32 = kept.iter().sum();
        if s > 0.0 {
            for v in &mut kept {
                *v /= s;
            }
        }
        kept
    }

    fn word_in_progress(ctx: &str) -> String {
        let t: Vec<char> = clean(ctx).chars().collect();
        let mut i = t.len();
        while i > 0 && is_in_word(t[i - 1]) {
            i -= 1;
        }
        let w: String = t[i..].iter().collect();
        w.trim_start_matches('\'').to_lowercase()
    }

    fn ends_word(text: &str, after: &str) -> bool {
        !text.chars().next_back().is_some_and(is_in_word) || !after.chars().next().is_some_and(is_in_word)
    }

    fn stops(tok: usize) -> bool {
        tok == EOS as usize || tok < NSPECIAL as usize || tok == ZERO as usize
    }

    /// no suggestion before anything is typed or right after a sentence end
    fn no_context(ctx: &str) -> bool {
        let before = ctx.trim_end();
        before.is_empty() || (ctx.ends_with(' ') && before.ends_with(['.', '?', '!']))
    }

    // ---- complete: greedy continuation --------------------------------------------------------------------

    /// The greedy continuation, one entry per prefix length. Empty when there is nothing to offer.
    pub fn rollout(&mut self, ctx: &str) -> Vec<Step> {
        self.sync();
        if Self::no_context(ctx) {
            return Vec::new();
        }
        let mut word = Self::word_in_progress(ctx);
        let mut listed: Option<Vec<String>> = if self.rules.listed_words && !word.is_empty() { self.words.completions(&word, MAX_LISTED) } else { None };
        if matches!(&listed, Some(l) if l.is_empty()) {
            return Vec::new();
        }
        let context = self.context();
        let ids = ids_for(ctx, context - 1 - MAX_ANSWER);
        if ids.is_empty() {
            return Vec::new();
        }
        self.ensure_prefix(&ids);
        let mut tail = State::new(&self.model.cfg, MAX_ANSWER);
        let mut probs = softmax(&self.prefix.logits);
        let mut out: Vec<u8> = Vec::new();
        let mut chances = vec![1.0f64];
        let mut best_value = self.rules.min_gain;
        let mut tok;
        loop {
            let p = match &listed {
                Some(l) => self.only_listed(&probs, &word, l),
                None => probs.clone(),
            };
            tok = argmax(&p);
            if Self::stops(tok) || out.len() == MAX_ANSWER {
                break;
            }
            let chance = chances.last().unwrap() * p[tok] as f64;
            chances.push(chance);
            out.push(tok as u8);
            let value = chance * (out.len() as f64 - 1.0) - (1.0 - chance) * PENALTY;
            if value > best_value {
                best_value = value;
            }
            if listed.is_some() && self.in_word[tok] {
                word.push_str(SYMBOLS[tok]);
            } else {
                listed = None;
            }
            let lg = self.model.forward(Some(&self.prefix.state), &mut tail, &[tok as u8], Out::Last);
            probs = softmax(&lg);
            // Once the total chance falls below the phrase threshold, no later step can extend a phrase; if even the
            // best possible length at this chance cannot beat what we have, the remaining decode steps are wasted.
            if !self.rules.whole_words && chance < PHRASE_CHANCE {
                let future_max = chance * ((MAX_ANSWER as f64 - 1.0) + PENALTY) - PENALTY;
                if future_max <= best_value {
                    // Record the same next symbol the next loop iteration would have chosen, so the last step's
                    // word-boundary flag stays faithful.
                    let p = match &listed {
                        Some(l) => self.only_listed(&probs, &word, l),
                        None => probs.clone(),
                    };
                    tok = argmax(&p);
                    break;
                }
            }
        }
        let mut steps = Vec::with_capacity(out.len());
        for k in 1..=out.len() {
            let text = decode(&out[..k]);
            let nxt_id = if k < out.len() { out[k] as usize } else { tok };
            let nxt = if nxt_id >= NSPECIAL as usize { SYMBOLS[nxt_id] } else { "<" };
            let at_word_end = Self::ends_word(&text, nxt);
            steps.push(Step { text, chance: chances[k], at_word_end });
        }
        steps
    }

    fn choose_completion(&self, steps: &[Step]) -> Option<String> {
        let mut best: Option<&Step> = None;
        let mut bv = self.rules.min_gain;
        for s in steps {
            if self.rules.whole_words && !s.at_word_end {
                continue;
            }
            let v = s.chance * (s.text.chars().count() as f64 - 1.0) - (1.0 - s.chance) * PENALTY;
            if v > bv {
                best = Some(s);
                bv = v;
            }
        }
        best.map(|s| s.text.clone())
    }

    /// The text to offer after `ctx`, or None.
    pub fn complete(&mut self, ctx: &str) -> Option<String> {
        let steps = self.rollout(ctx);
        self.choose_completion(&steps)
    }

    /// Like [`Keyboard::complete`], but when the model is also quite sure of the words that follow the completed word
    /// (at least [`PHRASE_CHANCE`] for the whole text), those are offered too: "rrow and then" after "see you tomo".
    pub fn complete_words(&mut self, ctx: &str) -> Option<String> {
        let steps = self.rollout(ctx);
        let base = self.choose_completion(&steps)?;
        Some(extend_phrase(&steps, base, PHRASE_CHANCE))
    }

    // ---- complete: beam search -> alternatives ---------------------------------------------------------------

    /// Beam search under the same listed-word constraint as the greedy rollout. Each finished hypothesis is reduced
    /// to its best-value prefix. Returns options by falling probability; the app's Quick reply already has the
    /// greedy choice, so this path does not run a second greedy rollout.
    pub fn complete_options_only(&mut self, ctx: &str, beam: usize) -> Vec<Opt> {
        self.complete_options_only_cancellable(ctx, beam, &|| false)
    }

    /// Like [`Keyboard::complete_options_only`], but stops as soon as `cancel` says the answer is no longer wanted
    /// (a newer key arrived). The partial work is discarded; the next request reuses the cached prefix.
    pub fn complete_options_only_cancellable(&mut self, ctx: &str, beam: usize, cancel: &dyn Fn() -> bool) -> Vec<Opt> {
        if cancel() {
            return Vec::new();
        }
        self.sync();
        if Self::no_context(ctx) {
            return Vec::new();
        }
        let word0 = Self::word_in_progress(ctx);
        let listed0: Option<Vec<String>> = if self.rules.listed_words && !word0.is_empty() { self.words.completions(&word0, MAX_LISTED) } else { None };
        if matches!(&listed0, Some(l) if l.is_empty()) {
            return Vec::new();
        }
        let context = self.context();
        let ids = ids_for(ctx, context - 1 - MAX_ANSWER);
        if ids.is_empty() {
            return Vec::new();
        }
        self.ensure_prefix(&ids);

        struct Hyp {
            out: Vec<u8>,
            ch: Vec<f64>,
            listed: Option<Vec<String>>,
            word: String,
            state: State,
            probs: Vec<f32>,
        }
        let mut raw: HashMap<Vec<u8>, Vec<f32>> = HashMap::new(); // next-symbol probabilities after each prefix
        let mut done: Vec<(Vec<u8>, String)> = Vec::new();
        let mut done_seen: HashSet<Vec<u8>> = HashSet::new();
        let mut live = vec![Hyp {
            out: Vec::new(),
            ch: Vec::new(),
            listed: listed0.clone(),
            word: word0.clone(),
            state: State::new(&self.model.cfg, MAX_ANSWER),
            probs: softmax(&self.prefix.logits),
        }];
        for _ in 0..=MAX_ANSWER {
            if live.is_empty() || cancel() {
                return Vec::new();
            }
            // candidates: (parent index, token, chance of the extended prefix)
            let mut cand: Vec<(usize, usize, f64)> = Vec::new();
            for (hi, h) in live.iter().enumerate() {
                raw.insert(h.out.clone(), h.probs.clone());
                let p = match &h.listed {
                    Some(l) => self.only_listed(&h.probs, &h.word, l),
                    None => h.probs.clone(),
                };
                let mut order: Vec<usize> = (0..p.len()).collect();
                order.sort_by(|&a, &b| p[b].partial_cmp(&p[a]).unwrap_or(std::cmp::Ordering::Equal));
                for &t in order.iter().take(beam) {
                    if p[t] <= 0.0 {
                        continue;
                    }
                    if Self::stops(t) || h.out.len() == MAX_ANSWER {
                        if !h.out.is_empty() && done_seen.insert(h.out.clone()) {
                            done.push((h.out.clone(), if t >= NSPECIAL as usize { SYMBOLS[t].to_string() } else { "<".to_string() }));
                        }
                        continue;
                    }
                    let prev = h.ch.last().copied().unwrap_or(1.0);
                    cand.push((hi, t, prev * p[t] as f64));
                }
            }
            cand.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal)); // stable
            cand.truncate(beam);
            let mut next = Vec::with_capacity(cand.len());
            for (hi, t, chance) in cand {
                if cancel() {
                    return Vec::new();
                }
                let h = &live[hi];
                let mut state = h.state.fork(MAX_ANSWER);
                let lg = self.model.forward(Some(&self.prefix.state), &mut state, &[t as u8], Out::Last);
                let (mut listed, mut word) = (h.listed.clone(), h.word.clone());
                if listed.is_some() && self.in_word[t] {
                    word.push_str(SYMBOLS[t]);
                } else {
                    listed = None;
                }
                let mut out = h.out.clone();
                out.push(t as u8);
                let mut ch = h.ch.clone();
                ch.push(chance);
                next.push(Hyp { out, ch, listed, word, state, probs: softmax(&lg) });
            }
            live = next;
        }
        for h in &live {
            if done_seen.insert(h.out.clone()) {
                done.push((h.out.clone(), String::new()));
            }
            raw.insert(h.out.clone(), h.probs.clone());
        }

        // reduce every finished hypothesis to its best-value prefix
        let mut opts: Vec<Opt> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for (out, follow) in &done {
            let (mut listed, mut word, mut chance) = (listed0.clone(), word0.clone(), 1.0f64);
            let mut best: Option<Opt> = None;
            for k in 0..out.len() {
                let Some(raw_p) = raw.get(&out[..k]) else { continue };
                let p = match &listed {
                    Some(l) => self.only_listed(raw_p, &word, l),
                    None => raw_p.clone(),
                };
                let tk = out[k] as usize;
                chance *= p[tk] as f64;
                if listed.is_some() && self.in_word[tk] {
                    word.push_str(SYMBOLS[tk]);
                } else {
                    listed = None;
                }
                let text = decode(&out[..k + 1]);
                let nxt = if k + 1 < out.len() { SYMBOLS[out[k + 1] as usize] } else if follow.is_empty() { "<" } else { follow.as_str() };
                if self.rules.whole_words && !Self::ends_word(&text, nxt) {
                    continue;
                }
                let v = chance * (text.chars().count() as f64 - 1.0) - (1.0 - chance) * PENALTY;
                if best.as_ref().is_none_or(|b| v > b.value) {
                    best = Some(Opt { text, chance, value: v });
                }
            }
            if let Some(b) = best {
                match index.get(&b.text) {
                    Some(&i) => {
                        if b.chance > opts[i].chance {
                            opts[i] = b;
                        }
                    }
                    None => {
                        index.insert(b.text.clone(), opts.len());
                        opts.push(b);
                    }
                }
            }
        }
        opts.sort_by(|a, b| b.chance.partial_cmp(&a.chance).unwrap_or(std::cmp::Ordering::Equal));
        opts
    }

    /// Alternatives plus the keyboard's own greedy choice (used by parity checks and tools that need both).
    pub fn complete_options(&mut self, ctx: &str, beam: usize) -> (Vec<Opt>, Option<String>) {
        let opts = self.complete_options_only(ctx, beam);
        let greedy = self.complete(ctx);
        (opts, greedy)
    }

    // ---- fix ----------------------------------------------------------------------------------------------------

    /// log P(tail | the cached prefix) for one tail, in f32 like the reference
    fn tail_logp(&self, t: &[u8]) -> f32 {
        let cfg = &self.model.cfg;
        let context = self.context();
        let nb = self.prefix.state.len;
        // every token of the tail is predicted from the logits one position earlier; the last token is never fed
        let fed = &t[..t.len() - 1];
        let mut logits = self.prefix.logits.clone();
        if nb + t.len() <= context {
            let mut st = State::new(cfg, fed.len().max(1));
            logits.extend(self.model.forward(Some(&self.prefix.state), &mut st, fed, Out::All));
        } else {
            // longer than the context: the reference cuts the front off, so run the cut sequence on its own
            let mut seq: Vec<u8> = self.prefix.ids.clone();
            seq.extend_from_slice(t);
            let seq = &seq[seq.len() - context..];
            let mut st = State::new(cfg, context);
            let all = self.model.forward(None, &mut st, seq, Out::All);
            let v = cfg.vocab;
            logits = all[(seq.len() - t.len() - 1) * v..(seq.len() - 1) * v].to_vec();
        }
        let v = cfg.vocab;
        let mut s = 0f32;
        for (j, &tk) in t.iter().enumerate() {
            let lg = &logits[j * v..(j + 1) * v];
            let m = lg.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
            let z: f32 = lg.iter().map(|x| (x - m).exp()).sum();
            s += (lg[tk as usize] - m) - z.ln();
        }
        s
    }

    /// log P(tail | the cached prefix) for each tail. Every tail is independent, so when there is more than one (the
    /// typed word and its one-edit candidates) they run on different cores. Each tail's arithmetic is unchanged, so
    /// the answers stay bit-identical to the sequential version.
    fn tails_logp(&self, tails: &[Vec<u8>]) -> Vec<f32> {
        let n = tails.len();
        if n <= 1 {
            return tails.iter().map(|t| self.tail_logp(t)).collect();
        }
        let workers = std::thread::available_parallelism().map_or(1, |p| p.get()).min(n);
        if workers <= 1 {
            return tails.iter().map(|t| self.tail_logp(t)).collect();
        }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let out: Vec<std::sync::Mutex<f32>> = (0..n).map(|_| std::sync::Mutex::new(0.0)).collect();
        std::thread::scope(|s| {
            for _ in 0..workers {
                let _ = std::thread::Builder::new().name("kb-fix".into()).spawn_scoped(s, || loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    let v = self.tail_logp(&tails[i]);
                    if let Ok(mut slot) = out[i].lock() {
                        *slot = v;
                    }
                });
            }
        });
        out.into_iter().map(|m| m.into_inner().unwrap_or_else(|mut e| *e.get_mut())).collect()
    }

    /// Noisy-channel posterior over {keep the typed word, each listed word one slip away}. None if not applicable.
    pub fn fix_options(&mut self, ctx: &str) -> Option<Fix> {
        self.fix_options_full(ctx, true)
    }

    /// Like [`Keyboard::fix_options`], with `complete` saying whether `ctx` is the whole text before the caret
    /// (rather than a trailing slice cut in the middle of a sentence).
    pub fn fix_options_full(&mut self, ctx: &str, complete: bool) -> Option<Fix> {
        self.sync();
        let context = self.context();
        let typed = last_word(ctx);
        if typed.is_empty() {
            return None;
        }
        // A rule change that touches only earlier words (usually the first letter of the sentence) must not stop
        // the last word from being checked by the typo rules or the model; remember it and merge it into the answer.
        let mut rule_pending: Option<(String, String)> = None;
        if ctx.ends_with(' ') && typed.chars().all(|c| c.is_ascii_alphabetic() || c == '\'') {
            if let Some((typed_span, applied_span)) = self.text_rules.fix_last_word(ctx, complete) {
                if typed_span != applied_span {
                    let last = |s: &str| s.trim_end_matches(' ').rsplit(' ').next().unwrap_or("").to_string();
                    if last(&typed_span) != last(&applied_span) {
                        return Some(Fix {
                            typed: typed_span,
                            status: FixStatus::Fixed,
                            source: None,
                            options: vec![FixRow { word: applied_span.clone(), share: 1.0, logp: 0.0, kind: None, keep: false }],
                            applied: applied_span,
                        });
                    }
                    rule_pending = Some((typed_span, applied_span));
                }
            }
        }
        let low = typed.to_lowercase();
        let mk = |status, source, options, applied: &str| Fix { typed: typed.to_string(), status, source, options, applied: applied.to_string() };
        if self.words.contains(&low) {
            return Some(mk(FixStatus::Listed, Some(self.word_source(&low)), Vec::new(), typed));
        }
        if !low.chars().all(char::is_alphabetic) {
            return Some(mk(FixStatus::NotAWord, None, Vec::new(), typed));
        }
        let low_c: Vec<char> = low.chars().collect();
        let r = self.rules.clone();
        let first = low_c[0];
        let mut cands: Vec<String> = one_edit(&low_c)
            .into_iter()
            .filter(|w| w.chars().next() == Some(first) && w.chars().count() >= r.min_fix_letters && self.words.contains(w))
            .collect();
        cands.sort();
        cands.dedup();
        if cands.is_empty() {
            if let Some((t, a)) = rule_pending {
                return Some(Fix {
                    typed: t,
                    status: FixStatus::Fixed,
                    source: None,
                    options: vec![FixRow { word: a.clone(), share: 1.0, logp: 0.0, kind: None, keep: false }],
                    applied: a,
                });
            }
            return Some(mk(FixStatus::NoCandidates, None, Vec::new(), typed));
        }
        // One listed word one likely slip away and nothing else close: no model pass needed. The misspelt word is not
        // in the dictionary (that was checked above), so there is nothing to weigh against it except the rare far slip.
        if cands.len() == 1 {
            let wc: Vec<char> = cands[0].chars().collect();
            if let Some(k) = edit_kind(&wc, &low_c).filter(|k| LIKELY.contains(k)) {
                let word = recase(&cands[0], typed);
                let decision = match &rule_pending {
                    Some((_, a)) => replace_last_word(a, &word),
                    None => word.clone(),
                };
                let typed_out = rule_pending.as_ref().map_or_else(|| typed.to_string(), |(t, _)| t.clone());
                let rows = vec![
                    FixRow { word: typed.to_string(), share: 0.01, logp: 0.0, kind: None, keep: true },
                    FixRow { word: word.clone(), share: 0.99, logp: 0.0, kind: Some(k), keep: false },
                ];
                return Some(Fix { typed: typed_out, status: FixStatus::Fixed, source: None, options: rows, applied: decision });
            }
        }
        let ctx_trim_len = ctx.trim_end_matches(' ').chars().count();
        let before: String = ctx.chars().take(ctx_trim_len - typed.chars().count()).collect();
        let mut words: Vec<String> = vec![low.clone()];
        words.extend(cands.iter().cloned());
        let maxlen = words.iter().map(|w| w.chars().count()).max().unwrap_or(0);
        if maxlen + 2 >= context - 1 {
            return Some(mk(FixStatus::Kept, None, Vec::new(), typed)); // absurdly long word: leave it alone
        }
        let ids = ids_for(&before, context - 2 - maxlen);
        self.ensure_prefix(&ids);
        let tails: Vec<Vec<u8>> = words.iter().map(|w| encode(&format!("{w} "), false)).collect();
        let lps = self.tails_logp(&tails);

        let tot: f64 = KINDS.iter().map(|k| if LIKELY.contains(k) { 1.0 } else { r.far_odds }).sum();
        let odds = |k: Kind| if LIKELY.contains(&k) { 1.0 } else { r.far_odds };
        let mut scores = vec![lps[0] as f64 + (-r.slip_rate).ln_1p()];
        let mut kinds: Vec<Option<Kind>> = vec![None];
        for (w, &lp) in cands.iter().zip(&lps[1..]) {
            let wc: Vec<char> = w.chars().collect();
            let k = edit_kind(&wc, &low_c);
            kinds.push(k);
            scores.push(lp as f64 + (r.slip_rate * k.map_or(r.far_odds, odds) / tot).ln());
        }
        let top = scores.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let sh: Vec<f64> = scores.iter().map(|s| (s - top).exp()).collect();
        let z: f64 = sh.iter().sum();
        let mut rows: Vec<FixRow> = (0..words.len())
            .map(|i| FixRow {
                word: if i == 0 { typed.to_string() } else { recase(&words[i], typed) },
                share: sh[i] / z,
                logp: lps[i] as f64,
                kind: kinds[i],
                keep: i == 0,
            })
            .collect();
        rows.sort_by(|a, b| b.share.partial_cmp(&a.share).unwrap_or(std::cmp::Ordering::Equal));
        let mut best = 0;
        for i in 0..sh.len() {
            if sh[i] > sh[best] {
                best = i;
            }
        }
        let fixed = best != 0 && sh[best] / z >= r.fix_at;
        if fixed {
            let word = recase(&words[best], typed);
            match rule_pending {
                Some((t, a)) => {
                    let applied = replace_last_word(&a, &word);
                    Some(Fix { typed: t, status: FixStatus::Fixed, source: None, options: rows, applied })
                }
                None => Some(Fix { typed: typed.to_string(), status: FixStatus::Fixed, source: None, options: rows, applied: word }),
            }
        } else if let Some((t, a)) = rule_pending {
            Some(Fix {
                typed: t,
                status: FixStatus::Fixed,
                source: None,
                options: vec![FixRow { word: a.clone(), share: 1.0, logp: 0.0, kind: None, keep: false }],
                applied: a,
            })
        } else {
            Some(Fix { typed: typed.to_string(), status: FixStatus::Kept, source: None, options: rows, applied: typed.to_string() })
        }
    }

    /// The word to type instead of the last word of `ctx` (or the word itself).
    pub fn fix(&mut self, ctx: &str) -> String {
        match self.fix_options(ctx) {
            Some(f) => f.applied,
            None => last_word(ctx).to_string(),
        }
    }

    // ---- backlight: the most likely next letters ---------------------------------------------------------------

    pub fn next_letters(&mut self, ctx: &str, k: usize) -> Vec<(char, f32)> {
        let context = self.context();
        let ids = ids_for(ctx, context - 1);
        if ids.is_empty() {
            return Vec::new();
        }
        self.ensure_prefix(&ids);
        let p = softmax(&self.prefix.logits);
        let mut order: Vec<usize> = (0..p.len()).filter(|&i| SYMBOLS[i].len() == 1 && SYMBOLS[i].as_bytes()[0].is_ascii_lowercase()).collect();
        order.sort_by(|&a, &b| p[b].partial_cmp(&p[a]).unwrap_or(std::cmp::Ordering::Equal));
        order.into_iter().take(k).map(|i| (SYMBOLS[i].chars().next().unwrap(), p[i])).collect()
    }
}

/// `base` (a completion that ends a word) followed by the longest run of whole further words that the rollout says is
/// at least `min` likely as a whole; `base` itself when there is no such run
fn extend_phrase(steps: &[Step], base: String, min: f64) -> String {
    // a completion that already runs on over words may end in the space after its last word
    let head = base.trim_end_matches(' ');
    if !steps.iter().any(|s| s.text == base && s.at_word_end) {
        return base;
    }
    let n = head.len();
    let more_words = |rest: &str| rest.starts_with(' ') && rest.split(' ').skip(1).all(|w| !w.is_empty() && w.chars().all(is_in_word));
    steps
        .iter()
        .rev()
        .find(|s| s.text.len() > base.len() && s.text.starts_with(head) && s.at_word_end && s.chance >= min && more_words(&s.text[n..]))
        .map_or(base, |s| s.text.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(text: &str, chance: f64, at_word_end: bool) -> Step {
        Step { text: text.into(), chance, at_word_end }
    }

    #[test]
    fn a_phrase_is_offered_only_as_far_as_the_model_is_sure() {
        // "see you tomo" -> "rrow", then " and", then " then"
        let steps = [
            step("r", 0.99, false),
            step("rr", 0.99, false),
            step("rrow", 0.9, true),
            step("rrow ", 0.85, true),
            step("rrow a", 0.6, false),
            step("rrow and", 0.55, true),
            step("rrow and ", 0.5, true),
            step("rrow and t", 0.3, false),
            step("rrow and then", 0.2, true),
        ];
        // a base that already has words ends in a space: it grows from there
        let spaced = [step("ch", 0.9, true), step("ch ", 0.8, true), step("ch for", 0.7, true), step("ch for ", 0.6, true), step("ch for yo", 0.5, false), step("ch for you", 0.45, true)];
        assert_eq!(extend_phrase(&spaced, "ch ".into(), 0.4), "ch for you");
        assert_eq!(extend_phrase(&spaced, "ch for ".into(), 0.5), "ch for ", "nothing sure enough to add");
        assert_eq!(extend_phrase(&steps, "rrow".into(), 0.4), "rrow and");
        assert_eq!(extend_phrase(&steps, "rrow".into(), 0.6), "rrow", "not sure enough of the second word");
        assert_eq!(extend_phrase(&steps, "rrow".into(), 0.1), "rrow and then", "as far as the rollout goes");
        // a completion that stops in the middle of a word is never extended
        assert_eq!(extend_phrase(&steps, "rr".into(), 0.0), "rr");
        // nothing but letters, apostrophes and single spaces make a phrase
        let odd = [step("it", 0.9, true), step("it, and", 0.8, true), step("it  and", 0.8, true), step("it 4", 0.8, true)];
        assert_eq!(extend_phrase(&odd, "it".into(), 0.4), "it");
    }

    fn cs(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn classifies_slips() {
        assert_eq!(edit_kind(&cs("the"), &cs("teh")), Some(Kind::Swapped));
        assert_eq!(edit_kind(&cs("tomorrow"), &cs("tomorow")), Some(Kind::Missing));
        assert_eq!(edit_kind(&cs("hello"), &cs("helllo")), Some(Kind::Doubled));
        assert_eq!(edit_kind(&cs("cat"), &cs("cst")), Some(Kind::NearKey)); // s is next to a
        assert_eq!(edit_kind(&cs("cat"), &cs("cpt")), Some(Kind::FarKey));
        assert_eq!(edit_kind(&cs("cat"), &cs("cart")), Some(Kind::ExtraNear)); // r is next to t
        assert_eq!(edit_kind(&cs("cat"), &cs("cmat")), Some(Kind::ExtraFar));
        assert_eq!(edit_kind(&cs("cat"), &cs("dog")), None);
    }

    #[test]
    fn neighbours() {
        assert!(near_keys('a', 's') && near_keys('s', 'a') && near_keys('g', 'h') && near_keys('g', 't'));
        assert!(!near_keys('a', 'p') && !near_keys('a', 'a') && !near_keys('a', '\''));
    }

    #[test]
    fn one_edit_covers_the_four_kinds() {
        let e = one_edit(&cs("ab"));
        for w in ["b", "a", "ba", "xb", "ax", "xab", "axb", "abx", "ab'"] {
            assert!(e.iter().any(|x| x == w), "missing {w}");
        }
        assert!(!e.iter().any(|x| x == "abcd"));
    }

    #[test]
    fn casing_and_words() {
        assert_eq!(recase("hello", "Hullo"), "Hello");
        assert_eq!(recase("hello", "HULLO"), "HELLO");
        assert_eq!(recase("hello", "hullo"), "hello");
        assert_eq!(recase("hello", "H"), "Hello");
        assert_eq!(last_word("see you tomo  "), "tomo");
        assert_eq!(last_word(""), "");
        assert_eq!(Keyboard::word_in_progress("see 'you tomo"), "tomo");
        assert_eq!(Keyboard::word_in_progress("see you "), "");
        assert_eq!(Keyboard::word_in_progress("it's Don'"), "don'");
    }

    #[test]
    fn window_cuts_at_a_word_boundary() {
        assert_eq!(window("abc", 10), (true, cs("abc")));
        // the cut lands inside "world" ("orld of text"), so the partial word is dropped
        let (bos, t) = window("hello big world of text", 12);
        assert!(!bos);
        assert_eq!(t.iter().collect::<String>(), "of text");
        // it cannot tell a word start from a word middle, so a cut that begins on the word drops it too;
        // a cut that begins with the space before the word keeps the whole word
        assert_eq!(window("hello big world of text", 13).1.iter().collect::<String>(), "of text");
        assert_eq!(window("hello big world of text", 14).1.iter().collect::<String>(), "world of text");
        assert_eq!(window("a<b>c", 10).1.iter().collect::<String>(), "abc");
    }
}
