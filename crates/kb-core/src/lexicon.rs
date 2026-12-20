//! A personal word list layered on top of the English list: an optional seed list (for example romanised Hindi) plus
//! words learned from what the user commits. A word is learned once it has been committed `threshold` times without
//! being a listed word. Listed words are never autocorrected and can be completed. Everything stays local.
use std::collections::{BTreeMap, BTreeSet};

pub struct Lexicon {
    pub seed: BTreeSet<String>,
    pub use_seed: bool,
    pub threshold: u32,
    pub counts: BTreeMap<String, u32>,
    pub learned: BTreeSet<String>,
    /// bumped on every change; the keyboard rebuilds its word set when it differs from the one it last saw
    pub version: u64,
}

impl Default for Lexicon {
    fn default() -> Self {
        Lexicon { seed: BTreeSet::new(), use_seed: true, threshold: 2, counts: BTreeMap::new(), learned: BTreeSet::new(), version: 0 }
    }
}

impl Lexicon {
    pub fn with_seed<'a>(words: impl IntoIterator<Item = &'a str>) -> Lexicon {
        Lexicon { seed: words.into_iter().map(str::to_string).collect(), ..Default::default() }
    }

    /// seed (if on) + learned
    pub fn extra(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.learned.iter().map(String::as_str).collect();
        if self.use_seed {
            v.extend(self.seed.iter().map(String::as_str));
        }
        v
    }

    /// lowercase, apostrophes trimmed; None unless 2-20 characters of a-z and apostrophes
    pub fn clean(word: &str) -> Option<String> {
        let w = word.to_lowercase();
        let w = w.trim_matches('\'');
        let n = w.chars().count();
        (2..=20).contains(&n).then_some(()).filter(|_| w.chars().all(|c| c.is_ascii_lowercase() || c == '\''))?;
        Some(w.to_string())
    }

    /// Count one committed word; true if it just became learned. `is_base` says whether the English list has it.
    pub fn observe(&mut self, word: &str, is_base: impl Fn(&str) -> bool) -> bool {
        let Some(w) = Self::clean(word) else { return false };
        if is_base(&w) || self.learned.contains(&w) || (self.use_seed && self.seed.contains(&w)) {
            return false;
        }
        let c = self.counts.entry(w.clone()).or_insert(0);
        *c += 1;
        if *c >= self.threshold {
            self.learned.insert(w);
            self.version += 1;
            return true;
        }
        false
    }

    pub fn teach(&mut self, word: &str) -> bool {
        let Some(w) = Self::clean(word) else { return false };
        if self.learned.contains(&w) {
            return false;
        }
        let t = self.threshold;
        let c = self.counts.entry(w.clone()).or_insert(0);
        *c = (*c).max(t);
        self.learned.insert(w);
        self.version += 1;
        true
    }

    pub fn forget(&mut self, word: &str) {
        self.learned.remove(word);
        self.counts.remove(word);
        self.version += 1;
    }

    pub fn set_seed(&mut self, on: bool) {
        if on != self.use_seed {
            self.use_seed = on;
            self.version += 1;
        }
    }

    pub fn reset(&mut self) {
        self.counts.clear();
        self.learned.clear();
        self.version += 1;
    }

    /// Plain-text form for saving: `use_seed`, `threshold`, `learned` and `count` lines, tab separated.
    pub fn to_text(&self) -> String {
        let mut s = format!("use_seed\t{}\nthreshold\t{}\n", self.use_seed as u8, self.threshold);
        for w in &self.learned {
            s.push_str(&format!("learned\t{w}\n"));
        }
        for (w, c) in &self.counts {
            s.push_str(&format!("count\t{w}\t{c}\n"));
        }
        s
    }

    pub fn load_text(&mut self, text: &str) {
        self.counts.clear();
        self.learned.clear();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["use_seed", v] => self.use_seed = *v != "0",
                ["threshold", v] => self.threshold = v.parse().unwrap_or(2),
                ["learned", w] => {
                    self.learned.insert(w.to_string());
                }
                ["count", w, c] => {
                    self.counts.insert(w.to_string(), c.parse().unwrap_or(0));
                }
                _ => {}
            }
        }
        self.version += 1;
    }
}
