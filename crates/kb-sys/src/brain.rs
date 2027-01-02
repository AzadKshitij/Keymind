//! What to do about each key typed anywhere in the system, with no operating system in it (so it is tested directly).
//!
//! Other programs' text boxes cannot be asked what they contain, so the brain keeps its own record of what has been
//! typed since it last lost track (a click, an arrow key, a shortcut, another window): the text before the caret, with
//! the caret taken to be at its end. From that it asks the engine for a suggestion, decides what to show, and what to
//! type when the user accepts or when a word should be corrected.
//!
//! The brain only ever *returns* what should happen ([`Out`]); the Windows layer does it.

use kb_service::{Choice, Job, Reply};

/// how much text before the caret is sent to the engine
const CONTEXT: usize = 300;
/// how much the brain remembers at most
const KEEP: usize = 600;
/// how many suggestions the box lists when more than one is wanted
const MOST: usize = 3;

/// what happened on the keyboard (or around it)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// a character was typed
    Char(char),
    /// Backspace; `swallowed` means the hook kept it from reaching the program (it was an "undo autocorrect")
    Backspace { swallowed: bool },
    /// Tab; `swallowed` means the hook kept it from reaching the program (it was an "accept")
    Tab { swallowed: bool },
    Escape,
    /// Up or Down; `swallowed` means the hook kept it from the program (it chooses among the listed suggestions)
    Nav { down: bool, swallowed: bool },
    /// the caret may have moved or the text changed in a way we cannot follow: arrows, Home, End, Delete, shortcuts,
    /// a click, another window, Enter
    Reset,
}

/// what the Windows layer should do
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Send(Job),
    /// show the suggestion box: `prefix` is the part of the word already typed, `items` what each suggestion would add,
    /// `sel` the one Tab takes
    Show { prefix: String, items: Vec<String>, sel: usize },
    Hide,
    /// type this text into the program
    Type(String),
    /// press Backspace `delete` times, then type `insert`
    Replace { delete: usize, insert: String },
    /// press Up or Down for the program (the hook kept the key, but it turned out not to be a choice)
    Arrow { down: bool },
}

struct Undo {
    /// what was there before the correction (the word as typed, and the spaces after it)
    before: String,
    /// what the correction left (the new word, and the same spaces)
    after: String,
    typed: String,
}

pub struct Brain {
    text: String,
    ghost: String,
    seq: u64,
    /// suggestions are wanted in the focused box (not a password box, not an excluded program, switched on)
    allowed: bool,
    /// typed words may be counted for the personal word list (only when the box is known not to be a password box)
    learn: bool,
    hidden: bool,
    undo: Option<Undo>,
    /// corrections are applied at the space (off: the word is still counted as typed, nothing is rewritten)
    autocorrect: bool,
    /// list up to [`MOST`] suggestions instead of one
    more: bool,
    /// every suggestion on offer (what each would add), when more than one is wanted; the chosen one is `alts[sel]` and
    /// is also `ghost`
    alts: Vec<String>,
    sel: usize,
    /// the engine's own first choice for the text as it is now
    greedy: String,
    /// the first choice may run on over several words; Tab then takes one word at a time
    words: bool,
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '\''
}

/// where the first word of a suggestion ends: after its leading spaces and the letters that follow. A suggestion with
/// no space after its first word is taken whole (it may end in punctuation)
fn first_word_end(s: &str) -> usize {
    let lead = s.len() - s.trim_start_matches(' ').len();
    s[lead..].find(' ').map_or(s.len(), |i| lead + i)
}

fn tail(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}

impl Brain {
    pub fn new() -> Brain {
        Brain { text: String::new(), ghost: String::new(), seq: 0, allowed: false, learn: false, hidden: false, undo: None, autocorrect: true, more: false, alts: Vec::new(), sel: 0, greedy: String::new(), words: false }
    }

    /// switch applying corrections on or off; learning and suggesting are not affected
    pub fn set_autocorrect(&mut self, on: bool) {
        self.autocorrect = on;
    }

    /// list up to three suggestions (Up and Down choose) or only one
    pub fn set_more(&mut self, on: bool) -> Vec<Out> {
        if self.more == on {
            return Vec::new();
        }
        self.more = on;
        if !on && self.alts.len() > 1 {
            self.alts = vec![self.ghost.clone()];
            self.sel = 0;
            return vec![self.show()];
        }
        Vec::new()
    }

    /// let the suggestion run on over several words (Tab takes one word at a time) or keep it to the word being typed
    pub fn set_words(&mut self, on: bool) -> Vec<Out> {
        if self.words == on {
            return Vec::new();
        }
        self.words = on;
        if !on && !self.ghost.is_empty() {
            // only the first word stays on offer
            let keep = |t: &str| t[..first_word_end(t)].to_string();
            self.ghost = keep(&self.ghost);
            self.alts = self.alts.iter().map(|a| keep(a)).fold(Vec::new(), |mut v, a| {
                if !v.contains(&a) {
                    v.push(a);
                }
                v
            });
            self.sel = self.alts.iter().position(|a| *a == self.ghost).unwrap_or(0);
            return vec![self.show()];
        }
        Vec::new()
    }

    /// the text the brain believes is before the caret
    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Tab would be taken as "accept": the hook should keep it from reaching the program
    pub fn tab_is_accept(&self) -> bool {
        self.allowed && !self.hidden && !self.ghost.is_empty()
    }

    /// Up and Down would be taken as "choose another suggestion"
    pub fn nav_is_choice(&self) -> bool {
        self.allowed && !self.hidden && self.alts.len() > 1
    }

    /// Backspace would be taken as "undo the correction"
    pub fn backspace_is_undo(&self) -> bool {
        self.allowed && self.undo.as_ref().is_some_and(|u| self.text.ends_with(&u.after))
    }

    fn word_prefix(&self) -> String {
        let before: Vec<char> = self.text.chars().collect();
        let start = before.iter().rposition(|c| !is_word_char(*c)).map_or(0, |p| p + 1);
        before[start..].iter().collect()
    }

    fn show(&self) -> Out {
        if self.ghost.is_empty() || self.hidden || !self.allowed {
            return Out::Hide;
        }
        let one = |t: &str| t.replace('\n', " ");
        let (items, sel) = if self.alts.len() > 1 { (self.alts.iter().map(|a| one(a)).collect(), self.sel) } else { (vec![one(&self.ghost)], 0) };
        Out::Show { prefix: self.word_prefix(), items, sel }
    }

    /// nothing is on offer
    fn clear_ghost(&mut self) {
        self.ghost.clear();
        self.alts.clear();
        self.sel = 0;
    }

    /// offer `list`, with the suggestion `keep` chosen if it is among them (the first otherwise)
    fn offer(&mut self, list: Vec<String>, keep: &str) {
        self.sel = list.iter().position(|a| a == keep).unwrap_or(0);
        self.ghost = list.get(self.sel).cloned().unwrap_or_default();
        self.alts = list;
    }

    fn ask(&mut self) -> Out {
        self.seq += 1;
        self.greedy.clear();
        let ctx = tail(&self.text, CONTEXT);
        if self.more {
            Out::Send(Job::Suggest { seq: self.seq, ctx, want_all: true, words: self.words })
        } else {
            Out::Send(Job::SuggestQuick { seq: self.seq, ctx, words: self.words })
        }
    }

    fn push(&mut self, s: &str) {
        self.text.push_str(s);
        let n = self.text.chars().count();
        if n > KEEP {
            // cut at a word boundary so the engine never sees half a word at the start
            let cut: String = self.text.chars().skip(n - KEEP).collect();
            self.text = cut.split_once(' ').map_or(cut.clone(), |(_, rest)| rest.to_string());
        }
    }

    /// everything about the old place is stale: the focus moved to another box, or the caret may have
    pub fn reset(&mut self) -> Vec<Out> {
        let had = !self.ghost.is_empty() || !self.text.is_empty();
        self.text.clear();
        self.clear_ghost();
        self.undo = None;
        self.hidden = false;
        if !had {
            return Vec::new();
        }
        self.seq += 1; // an answer still on its way no longer matches
        vec![Out::Send(Job::Cancel { seq: self.seq }), Out::Hide]
    }

    /// the focus moved: forget everything, and set what is allowed in the new box
    pub fn set_focus(&mut self, allowed: bool, learn: bool) -> Vec<Out> {
        let out = self.reset();
        self.allowed = allowed;
        self.learn = allowed && learn;
        out
    }

    /// the allowed flags change while typing in the same box
    #[cfg(test)]
    pub fn set_allowed(&mut self, allowed: bool, learn: bool) -> Vec<Out> {
        if allowed == self.allowed && (allowed && learn) == self.learn {
            return Vec::new();
        }
        let out = self.reset();
        self.allowed = allowed;
        self.learn = allowed && learn;
        out
    }

    pub fn key(&mut self, k: Key) -> Vec<Out> {
        if !self.allowed {
            // nothing is followed in a box where suggestions are not wanted, but a swallowed key must still reach it
            return match k {
                Key::Tab { swallowed: true } => vec![Out::Type("\t".into())],
                Key::Backspace { swallowed: true } => vec![Out::Replace { delete: 1, insert: String::new() }],
                Key::Nav { down, swallowed: true } => vec![Out::Arrow { down }],
                _ => Vec::new(),
            };
        }
        match k {
            Key::Char(c) => self.typed(c),
            Key::Backspace { swallowed } => {
                if swallowed {
                    if let Some(u) = self.undo.take().filter(|u| self.text.ends_with(&u.after)) {
                        // put the word back as it was typed, and keep it for the word list
                        let n = self.text.chars().count() - u.after.chars().count();
                        let head: String = self.text.chars().take(n).collect();
                        self.text = format!("{head}{}", u.before);
                        self.clear_ghost();
                        let mut out = vec![Out::Replace { delete: u.after.chars().count(), insert: u.before.clone() }, Out::Hide];
                        if self.learn {
                            out.push(Out::Send(Job::Observe(u.typed)));
                        }
                        out.push(self.ask());
                        return out;
                    }
                    // the hook kept a Backspace that turned out not to be an undo: let it do its ordinary work
                    self.text.pop();
                    self.clear_ghost();
                    self.undo = None;
                    return vec![Out::Replace { delete: 1, insert: String::new() }, Out::Hide, self.ask()];
                }
                self.undo = None;
                if self.text.is_empty() {
                    return Vec::new(); // deleting text we never saw: nothing to follow
                }
                self.text.pop();
                self.clear_ghost();
                self.hidden = false;
                vec![Out::Hide, self.ask()]
            }
            Key::Tab { swallowed } => {
                if !swallowed {
                    return self.reset();
                }
                if self.ghost.is_empty() || self.hidden {
                    return vec![Out::Type("\t".into())]; // the answer changed while the key was on its way: do not lose the Tab
                }
                let mut g = std::mem::take(&mut self.ghost);
                self.alts.clear();
                self.sel = 0;
                self.undo = None;
                // a suggestion of several words is taken one word at a time; the rest stays on offer
                let rest = if self.words { g.split_off(first_word_end(&g)) } else { String::new() };
                self.push(&g);
                // the word is done: nothing is asked (and an answer still on its way is dropped) until the next key,
                // so the box does not pop up again for the word that was just taken
                self.seq += 1;
                let cancel = Out::Send(Job::Cancel { seq: self.seq });
                if rest.is_empty() {
                    return vec![Out::Hide, Out::Type(g), cancel];
                }
                self.ghost = rest;
                vec![Out::Type(g), self.show(), cancel]
            }
            Key::Nav { down, swallowed } => {
                if !swallowed {
                    return self.reset();
                }
                if self.alts.len() > 1 && !self.hidden {
                    let n = self.alts.len();
                    self.sel = if down { (self.sel + 1) % n } else { (self.sel + n - 1) % n };
                    self.ghost = self.alts[self.sel].clone();
                    return vec![self.show()];
                }
                // the list changed while the key was on its way: it moves the caret as usual
                let mut out = vec![Out::Arrow { down }];
                out.extend(self.reset());
                out
            }
            Key::Escape => {
                if self.ghost.is_empty() {
                    return Vec::new();
                }
                self.hidden = true;
                vec![Out::Hide]
            }
            Key::Reset => self.reset(),
        }
    }

    fn typed(&mut self, c: char) -> Vec<Out> {
        let ended_word = !is_word_char(c) && self.text.chars().last().is_some_and(is_word_char);
        let word = if ended_word { self.word_before_end() } else { String::new() };
        self.undo = None;
        self.hidden = false;
        // typing the next letter of the suggestion shortens it at once, before the engine has answered
        if self.alts.len() > 1 {
            // the listed suggestions that go on with this letter stay, shortened; the chosen one stays chosen
            let keep = self.ghost.strip_prefix(c).unwrap_or_default().to_string();
            let mut list: Vec<String> = Vec::new();
            for a in &self.alts {
                if let Some(rest) = a.strip_prefix(c).filter(|r| !r.is_empty()) {
                    if !list.iter().any(|x| x == rest) {
                        list.push(rest.to_string());
                    }
                }
            }
            self.offer(list, &keep);
        } else if let Some(rest) = self.ghost.strip_prefix(c) {
            self.ghost = rest.to_string();
            self.alts.clear();
        } else {
            self.clear_ghost();
        }
        self.push(&c.to_string());
        let mut out = Vec::new();
        if c == ' ' && ended_word {
            // the suggestion asked for just below takes number `self.seq + 1`; the engine checks the fix against it
            let seq = self.seq + 1;
            out.push(Out::Send(Job::Fix { ctx: tail(&self.text, CONTEXT), complete: self.text.chars().count() <= CONTEXT, seq }));
        } else if ended_word && self.learn && !word.is_empty() {
            out.push(Out::Send(Job::Observe(word)));
        }
        out.push(self.show());
        out.push(self.ask());
        out
    }

    /// the word that the text (before the character just typed was added) ends with
    fn word_before_end(&self) -> String {
        let chars: Vec<char> = self.text.chars().collect();
        let start = chars.iter().rposition(|c| !is_word_char(*c)).map_or(0, |p| p + 1);
        chars[start..].iter().collect()
    }

    /// the suggestions to list: the engine's first choice, then the others worth offering, best first; when there is
    /// something to offer at all, the list is filled up to [`MOST`] with the best of the rest
    fn listing(&self, opts: &[Choice]) -> Vec<String> {
        let mut list: Vec<String> = Vec::new();
        if !self.greedy.is_empty() {
            list.push(self.greedy.clone());
        }
        let mut rest: Vec<&Choice> = opts.iter().filter(|o| !o.text.is_empty() && !list.contains(&o.text)).collect();
        rest.sort_by(|a, b| b.value.partial_cmp(&a.value).unwrap_or(std::cmp::Ordering::Equal));
        if list.is_empty() && !rest.first().is_some_and(|o| o.value > 0.0) {
            return list; // nothing is worth offering
        }
        for o in rest {
            if list.len() >= MOST {
                break;
            }
            list.push(o.text.clone());
        }
        list
    }

    pub fn reply(&mut self, r: &Reply) -> Vec<Out> {
        match r {
            Reply::Quick { seq, complete, .. } if *seq == self.seq && self.allowed => {
                if self.more {
                    // the options follow at once; until then what is listed (shortened as the user types) stays
                    self.greedy = complete.clone().unwrap_or_default();
                    if !self.greedy.is_empty() && !self.alts.contains(&self.greedy) {
                        let keep = self.ghost.clone();
                        self.offer(vec![self.greedy.clone()], &keep);
                    }
                } else {
                    self.ghost = complete.clone().unwrap_or_default();
                }
                vec![self.show()]
            }
            Reply::Options { seq, opts, .. } if *seq == self.seq && self.allowed && self.more => {
                let list = self.listing(opts);
                if list.is_empty() {
                    self.clear_ghost();
                    return vec![Out::Hide];
                }
                let keep = self.ghost.clone();
                self.offer(list, &keep);
                vec![self.show()]
            }
            Reply::Fixed { ctx, fix: Some(f), .. } => {
                let fresh = tail(&self.text, CONTEXT) == *ctx; // nothing typed since the space
                let mut committed = f.typed.clone();
                let mut out = Vec::new();
                if self.allowed && self.autocorrect && fresh && f.fixed && f.applied != f.typed {
                    let spaces = self.text.chars().rev().take_while(|c| *c == ' ').count();
                    let chars: Vec<char> = self.text.chars().collect();
                    let word_end = chars.len() - spaces;
                    let wl = f.typed.chars().count();
                    if word_end >= wl && chars[word_end - wl..word_end].iter().collect::<String>() == f.typed {
                        let sp = " ".repeat(spaces);
                        let head: String = chars[..word_end - wl].iter().collect();
                        self.text = format!("{head}{}{sp}", f.applied);
                        self.undo = Some(Undo { before: format!("{}{sp}", f.typed), after: format!("{}{sp}", f.applied), typed: f.typed.clone() });
                        self.clear_ghost();
                        committed = f.applied.clone();
                        out.push(Out::Replace { delete: wl + spaces, insert: format!("{}{sp}", f.applied) });
                        out.push(Out::Hide);
                    }
                }
                if self.learn {
                    // a rule fix can span earlier words; only the word just finished is learned
                    let word = committed.split_whitespace().last().unwrap_or("").to_string();
                    out.push(Out::Send(Job::Observe(word)));
                }
                out
            }
            Reply::Gone => {
                self.clear_ghost();
                vec![Out::Hide]
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kb_service::{Fixed, Link, Which};
    use std::time::{Duration, Instant};

    fn brain() -> Brain {
        let mut b = Brain::new();
        b.set_focus(true, true);
        b
    }

    fn type_str(b: &mut Brain, s: &str) -> Vec<Out> {
        s.chars().flat_map(|c| b.key(Key::Char(c))).collect()
    }

    fn quick(seq: u64, c: Option<&str>) -> Reply {
        Reply::Quick { seq, complete: c.map(String::from), ms: 0.0 }
    }

    fn last_seq(outs: &[Out]) -> u64 {
        outs.iter().rev().find_map(|o| if let Out::Send(Job::Suggest { seq, .. } | Job::SuggestQuick { seq, .. }) = o { Some(*seq) } else { None }).expect("a suggestion was asked for")
    }

    #[test]
    fn typing_asks_the_engine_with_the_text_before_the_caret() {
        let mut b = brain();
        let outs = type_str(&mut b, "see you tomo");
        assert_eq!(b.text(), "see you tomo");
        match outs.last().unwrap() {
            Out::Send(Job::SuggestQuick { ctx, words, .. }) => assert!(ctx == "see you tomo" && !words),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn an_answer_shows_the_box_with_the_typed_part_of_the_word_and_tab_takes_it() {
        let mut b = brain();
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        let outs = b.reply(&quick(seq, Some("rrow")));
        assert_eq!(outs, vec![Out::Show { prefix: "tomo".into(), items: vec!["rrow".into()], sel: 0 }]);
        assert!(b.tab_is_accept());
        let outs = b.key(Key::Tab { swallowed: true });
        assert_eq!(&outs[..2], &[Out::Hide, Out::Type("rrow".into())]);
        assert_eq!(b.text(), "see you tomorrow");
        assert!(!b.tab_is_accept());
    }

    #[test]
    fn after_tab_the_box_stays_closed_until_the_next_key() {
        let mut b = brain();
        let seq = last_seq(&type_str(&mut b, "have bee"));
        b.reply(&quick(seq, Some("n")));
        let outs = b.key(Key::Tab { swallowed: true });
        assert_eq!(b.text(), "have been");
        assert!(!outs.iter().any(|o| matches!(o, Out::Send(Job::Suggest { .. } | Job::SuggestQuick { .. }))), "nothing is asked for the finished word");
        // an answer that was already on its way (for the old text) must not bring the box back
        assert!(b.reply(&quick(seq, Some("s"))).is_empty());
        assert!(!b.tab_is_accept());
        // the next key starts asking again
        let outs = b.key(Key::Char('s'));
        assert!(outs.iter().any(|o| matches!(o, Out::Send(Job::Suggest { .. } | Job::SuggestQuick { .. }))));
    }

    fn words_brain() -> Brain {
        let mut b = brain();
        b.set_words(true);
        b
    }

    #[test]
    fn the_engine_is_told_whether_several_words_are_wanted() {
        let mut b = brain();
        assert!(matches!(type_str(&mut b, "a").last(), Some(Out::Send(Job::SuggestQuick { words: false, .. }))));
        b.set_words(true);
        assert!(matches!(type_str(&mut b, "b").last(), Some(Out::Send(Job::SuggestQuick { words: true, .. }))));
    }

    #[test]
    fn tab_takes_a_suggested_phrase_one_word_at_a_time() {
        let mut b = words_brain();
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        let outs = b.reply(&quick(seq, Some("rrow and then")));
        assert_eq!(outs, vec![Out::Show { prefix: "tomo".into(), items: vec!["rrow and then".into()], sel: 0 }]);
        // first Tab: the rest of the word being typed; the other words stay on offer
        let outs = b.key(Key::Tab { swallowed: true });
        assert_eq!(outs[0], Out::Type("rrow".into()));
        assert_eq!(outs[1], Out::Show { prefix: "tomorrow".into(), items: vec![" and then".into()], sel: 0 });
        assert_eq!(b.text(), "see you tomorrow");
        assert!(b.tab_is_accept());
        // second Tab: the next word, with the space before it
        let outs = b.key(Key::Tab { swallowed: true });
        assert_eq!(outs[0], Out::Type(" and".into()));
        assert_eq!(outs[1], Out::Show { prefix: "and".into(), items: vec![" then".into()], sel: 0 });
        // last Tab: nothing is left, the box closes
        let outs = b.key(Key::Tab { swallowed: true });
        assert_eq!(&outs[..2], &[Out::Hide, Out::Type(" then".into())]);
        assert_eq!(b.text(), "see you tomorrow and then");
        assert!(!b.tab_is_accept());
    }

    #[test]
    fn a_taken_word_asks_nothing_and_an_old_answer_does_not_replace_what_is_left() {
        let mut b = words_brain();
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        b.reply(&quick(seq, Some("rrow and")));
        let outs = b.key(Key::Tab { swallowed: true });
        assert!(!outs.iter().any(|o| matches!(o, Out::Send(Job::Suggest { .. } | Job::SuggestQuick { .. }))));
        assert!(b.reply(&quick(seq, Some("rrow"))).is_empty());
        assert!(b.tab_is_accept(), "the rest of the phrase is still on offer");
    }

    #[test]
    fn typing_along_a_phrase_shortens_it_across_the_spaces() {
        let mut b = words_brain();
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        b.reply(&quick(seq, Some("rrow and")));
        let outs = type_str(&mut b, "rrow ");
        assert!(outs.contains(&Out::Show { prefix: String::new(), items: vec!["and".into()], sel: 0 }), "{outs:?}");
        let outs = b.key(Key::Tab { swallowed: true });
        assert_eq!(&outs[..2], &[Out::Hide, Out::Type("and".into())], "{outs:?}");
        assert_eq!(b.text(), "see you tomorrow and");
    }

    #[test]
    fn without_the_setting_a_phrase_is_taken_whole() {
        let mut b = brain();
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        b.reply(&quick(seq, Some("rrow and")));
        let outs = b.key(Key::Tab { swallowed: true });
        assert_eq!(&outs[..2], &[Out::Hide, Out::Type("rrow and".into())]);
    }

    #[test]
    fn switching_the_setting_off_keeps_only_the_first_word() {
        let mut b = words_brain();
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        b.reply(&quick(seq, Some("rrow and then")));
        let outs = b.set_words(false);
        assert_eq!(outs, vec![Out::Show { prefix: "tomo".into(), items: vec!["rrow".into()], sel: 0 }]);
        let outs = b.key(Key::Tab { swallowed: true });
        assert_eq!(&outs[..2], &[Out::Hide, Out::Type("rrow".into())]);
    }

    #[test]
    fn an_old_answer_is_ignored() {
        let mut b = brain();
        let first = last_seq(&type_str(&mut b, "see you tomo"));
        type_str(&mut b, "r");
        assert!(b.reply(&quick(first, Some("rrow"))).is_empty());
        assert!(!b.tab_is_accept());
    }

    #[test]
    fn typing_the_next_letter_of_the_suggestion_shortens_it_at_once() {
        let mut b = brain();
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        b.reply(&quick(seq, Some("rrow")));
        let outs = b.key(Key::Char('r'));
        assert!(outs.contains(&Out::Show { prefix: "tomor".into(), items: vec!["row".into()], sel: 0 }), "{outs:?}");
        let outs = b.key(Key::Char('q')); // not what was suggested
        assert!(outs.contains(&Out::Hide) && !b.tab_is_accept());
    }

    #[test]
    fn escape_hides_it_and_typing_brings_it_back() {
        let mut b = brain();
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        b.reply(&quick(seq, Some("rrow")));
        assert_eq!(b.key(Key::Escape), vec![Out::Hide]);
        assert!(!b.tab_is_accept(), "a hidden suggestion must not take Tab");
        let outs = b.key(Key::Char('r'));
        assert!(outs.iter().any(|o| matches!(o, Out::Show { .. })));
    }

    #[test]
    fn backspace_follows_what_was_typed_but_not_what_was_never_seen() {
        let mut b = brain();
        type_str(&mut b, "helo");
        let outs = b.key(Key::Backspace { swallowed: false });
        assert_eq!(b.text(), "hel");
        assert!(matches!(outs.last(), Some(Out::Send(Job::Suggest { .. } | Job::SuggestQuick { .. }))));
        let mut b = brain();
        assert!(b.key(Key::Backspace { swallowed: false }).is_empty());
        assert_eq!(b.text(), "");
    }

    #[test]
    fn anything_that_moves_the_caret_makes_it_forget() {
        let mut b = brain();
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        b.reply(&quick(seq, Some("rrow")));
        let outs = b.key(Key::Reset);
        assert_eq!(b.text(), "");
        assert!(outs.contains(&Out::Hide) && outs.iter().any(|o| matches!(o, Out::Send(Job::Cancel { .. }))));
        assert!(!b.tab_is_accept());
        // an answer that was already on its way is dropped
        assert!(b.reply(&quick(seq, Some("rrow"))).is_empty());
        // a Tab that was not swallowed is just a Tab in the program (and a reason to forget)
        type_str(&mut b, "ab");
        b.key(Key::Tab { swallowed: false });
        assert_eq!(b.text(), "");
    }

    #[test]
    fn a_space_after_a_misspelt_word_corrects_it_and_backspace_undoes_it() {
        let mut b = brain();
        let outs = type_str(&mut b, "I will be there tomorow ");
        let ctx = match outs.iter().rev().find_map(|o| if let Out::Send(Job::Fix { ctx, .. }) = o { Some(ctx.clone()) } else { None }) {
            Some(c) => c,
            None => panic!("no fix asked for: {outs:?}"),
        };
        assert_eq!(ctx, "I will be there tomorow ");
        let fixed = Reply::Fixed { ctx, fix: Some(Fixed { typed: "tomorow".into(), fixed: true, applied: "tomorrow".into() }), ms: 0.0 };
        let outs = b.reply(&fixed);
        assert_eq!(outs[0], Out::Replace { delete: 8, insert: "tomorrow ".into() }); // the word and the space
        assert_eq!(b.text(), "I will be there tomorrow ");
        assert!(outs.contains(&Out::Send(Job::Observe("tomorrow".into()))));
        assert!(b.backspace_is_undo());
        let outs = b.key(Key::Backspace { swallowed: true });
        assert_eq!(outs[0], Out::Replace { delete: 9, insert: "tomorow ".into() });
        assert_eq!(b.text(), "I will be there tomorow ");
        assert!(outs.contains(&Out::Send(Job::Observe("tomorow".into()))));
        assert!(!b.backspace_is_undo(), "a second Backspace is an ordinary one");
    }

    #[test]
    fn a_correction_is_not_applied_if_the_user_has_typed_on() {
        let mut b = brain();
        let outs = type_str(&mut b, "see you tomorow ");
        let ctx = outs.iter().rev().find_map(|o| if let Out::Send(Job::Fix { ctx, .. }) = o { Some(ctx.clone()) } else { None }).unwrap();
        type_str(&mut b, "a");
        let outs = b.reply(&Reply::Fixed { ctx, fix: Some(Fixed { typed: "tomorow".into(), fixed: true, applied: "tomorrow".into() }), ms: 0.0 });
        assert!(!outs.iter().any(|o| matches!(o, Out::Replace { .. })));
        assert_eq!(b.text(), "see you tomorow a");
        // the word is still counted as typed
        assert!(outs.contains(&Out::Send(Job::Observe("tomorow".into()))));
    }

    #[test]
    fn a_phrase_fix_observes_only_the_last_word() {
        let mut b = brain();
        type_str(&mut b, "zorp zorp ");
        let ctx = "zorp zorp ".to_string();
        let outs = b.reply(&Reply::Fixed {
            ctx,
            fix: Some(Fixed { typed: "zorp zorp".into(), fixed: true, applied: "Zorp zorp".into() }),
            ms: 0.0,
        });
        assert!(outs.contains(&Out::Replace { delete: 10, insert: "Zorp zorp ".into() }), "{outs:?}");
        assert!(outs.contains(&Out::Send(Job::Observe("zorp".into()))), "{outs:?}");
        assert!(!outs.iter().any(|o| matches!(o, Out::Send(Job::Observe(w)) if w.contains(' '))), "{outs:?}");
    }

    fn fix_reply(b: &mut Brain) -> Vec<Out> {
        let outs = type_str(b, "I will be there tomorow ");
        let ctx = outs.iter().rev().find_map(|o| if let Out::Send(Job::Fix { ctx, .. }) = o { Some(ctx.clone()) } else { None }).unwrap();
        b.reply(&Reply::Fixed { ctx, fix: Some(Fixed { typed: "tomorow".into(), fixed: true, applied: "tomorrow".into() }), ms: 0.0 })
    }

    #[test]
    fn with_autocorrect_off_nothing_is_rewritten_but_the_typed_word_is_still_learned() {
        let mut b = brain();
        b.set_autocorrect(false);
        let outs = fix_reply(&mut b);
        assert!(!outs.iter().any(|o| matches!(o, Out::Replace { .. })), "{outs:?}");
        assert_eq!(outs, vec![Out::Send(Job::Observe("tomorow".into()))]);
        assert_eq!(b.text(), "I will be there tomorow ");
        assert!(!b.backspace_is_undo(), "there is nothing to undo");
    }

    #[test]
    fn autocorrect_can_be_switched_back_on_while_running() {
        let mut b = brain();
        b.set_autocorrect(false);
        fix_reply(&mut b);
        b.reset();
        b.set_autocorrect(true);
        let outs = fix_reply(&mut b);
        assert!(outs.contains(&Out::Replace { delete: 8, insert: "tomorrow ".into() }), "{outs:?}");
        assert!(b.backspace_is_undo());
    }

    #[test]
    fn autocorrect_off_does_not_stop_suggestions_or_a_box_that_forbids_learning() {
        let mut b = Brain::new();
        b.set_focus(true, false); // a box not known to be a text box: suggest, learn nothing
        b.set_autocorrect(false);
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        assert_eq!(b.reply(&quick(seq, Some("rrow"))), vec![Out::Show { prefix: "tomo".into(), items: vec!["rrow".into()], sel: 0 }]);
        b.reset();
        let outs = fix_reply(&mut b);
        assert!(outs.is_empty(), "{outs:?}");
    }

    #[test]
    fn punctuation_ends_a_word_for_the_word_list() {
        let mut b = brain();
        let outs = type_str(&mut b, "zorp.");
        assert!(outs.contains(&Out::Send(Job::Observe("zorp".into()))), "{outs:?}");
    }

    #[test]
    fn nothing_is_followed_or_learned_where_it_is_not_allowed() {
        // e.g. a password box
        let mut b = Brain::new();
        b.set_focus(false, false);
        assert!(type_str(&mut b, "hunter2 ").is_empty());
        assert_eq!(b.text(), "");
        assert!(!b.tab_is_accept());
        // a key the hook had already swallowed still reaches the program
        assert_eq!(b.key(Key::Tab { swallowed: true }), vec![Out::Type("\t".into())]);
        assert_eq!(b.key(Key::Backspace { swallowed: true }), vec![Out::Replace { delete: 1, insert: String::new() }]);
        // allowed but not sure it is not a password box: suggestions yes, learning no
        let mut b = Brain::new();
        b.set_focus(true, false);
        let outs = type_str(&mut b, "zorp. ");
        assert!(!outs.iter().any(|o| matches!(o, Out::Send(Job::Observe(_)))));
        let ctx = "zorp. ".to_string();
        let outs = b.reply(&Reply::Fixed { ctx, fix: Some(Fixed { typed: "zorp".into(), fixed: false, applied: "zorp".into() }), ms: 0.0 });
        assert!(outs.is_empty());
    }

    #[test]
    fn a_swallowed_key_that_no_longer_means_what_the_hook_thought_is_not_lost() {
        let mut b = brain();
        type_str(&mut b, "ab");
        // the hook swallowed a Tab because a suggestion was showing, but the answer has changed since
        assert_eq!(b.key(Key::Tab { swallowed: true }), vec![Out::Type("\t".into())]);
        // and a Backspace it kept for an undo that is no longer possible
        let outs = b.key(Key::Backspace { swallowed: true });
        assert_eq!(outs[0], Out::Replace { delete: 1, insert: String::new() });
        assert_eq!(b.text(), "a");
    }

    #[test]
    fn switching_focus_or_the_switch_off_forgets_and_hides() {
        let mut b = brain();
        let seq = last_seq(&type_str(&mut b, "see you tomo"));
        b.reply(&quick(seq, Some("rrow")));
        let outs = b.set_focus(true, true);
        assert!(outs.contains(&Out::Hide) && b.text().is_empty() && !b.tab_is_accept());
        type_str(&mut b, "x");
        let outs = b.set_allowed(false, false);
        assert!(outs.contains(&Out::Hide) && b.text().is_empty());
        assert!(b.set_allowed(false, false).is_empty(), "no change, no work");
    }

    #[test]
    fn long_text_is_kept_short_and_cut_at_a_word() {
        let mut b = brain();
        for _ in 0..200 {
            type_str(&mut b, "word ");
        }
        assert!(b.text().chars().count() <= KEEP && b.text().starts_with("word"));
        let outs = type_str(&mut b, "x");
        match outs.last().unwrap() {
            Out::Send(Job::Suggest { ctx, .. } | Job::SuggestQuick { ctx, .. }) => assert!(ctx.chars().count() <= CONTEXT),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn fix_says_whether_the_context_is_the_whole_text() {
        let mut b = brain();
        let outs = type_str(&mut b, "I will be there tomorow ");
        let fix = outs.iter().rev().find_map(|o| match o {
            Out::Send(Job::Fix { ctx, complete, .. }) => Some((ctx.clone(), *complete)),
            _ => None,
        });
        assert_eq!(fix, Some(("I will be there tomorow ".into(), true)));

        let mut b = brain();
        let long = format!("{}please send teh ", "the report to the team is ready ".repeat(10));
        assert!(long.chars().count() > CONTEXT && long.chars().count() <= KEEP);
        let outs = type_str(&mut b, &long);
        let (ctx, complete) = outs
            .iter()
            .rev()
            .find_map(|o| match o {
                Out::Send(Job::Fix { ctx, complete, .. }) => Some((ctx.clone(), *complete)),
                _ => None,
            })
            .unwrap();
        assert!(!complete);
        assert_eq!(ctx, tail(b.text(), CONTEXT));
        assert!(ctx.chars().count() <= CONTEXT);
    }

    /// the brain against the real engine, with replies fed back as the Windows layer would
    #[test]
    fn with_the_real_engine_typing_gives_a_suggestion_and_a_correction() {
        let path = std::env::temp_dir().join(format!("kb_sys_brain_test_{}.txt", std::process::id()));
        let link = Link::local(Which::K5, path, std::sync::Arc::new(|| {}));
        let mut b = brain();
        let run = |b: &mut Brain, outs: Vec<Out>| {
            for o in outs {
                if let Out::Send(j) = o {
                    link.send(j);
                }
            }
            let _ = b;
        };
        let pump = |b: &mut Brain, want: &dyn Fn(&Out) -> bool| -> Vec<Out> {
            let end = Instant::now() + Duration::from_secs(20);
            let mut all = Vec::new();
            while Instant::now() < end {
                if let Some(r) = link.recv_timeout(Duration::from_millis(50)) {
                    let outs = b.reply(&r);
                    let hit = outs.iter().any(want);
                    for o in &outs {
                        if let Out::Send(j) = o {
                            link.send(match j {
                                Job::Observe(w) => Job::Observe(w.clone()),
                                _ => continue,
                            });
                        }
                    }
                    all.extend(outs);
                    if hit {
                        return all;
                    }
                }
            }
            panic!("timed out; {all:?}");
        };
        let outs = type_str(&mut b, "see you tomo");
        run(&mut b, outs);
        let outs = pump(&mut b, &|o| matches!(o, Out::Show { items, .. } if items.len() == 1 && items[0] == "rrow"));
        assert!(outs.iter().any(|o| matches!(o, Out::Show { prefix, .. } if prefix == "tomo")));
        b.key(Key::Reset);
        let outs = type_str(&mut b, "I will be there tomorow ");
        run(&mut b, outs);
        let outs = pump(&mut b, &|o| matches!(o, Out::Replace { .. }));
        assert!(outs.contains(&Out::Replace { delete: 8, insert: "tomorrow ".into() }), "{outs:?}");
        assert_eq!(b.text(), "I will be there tomorrow ");
    }

    fn opt(text: &str, value: f64) -> Choice {
        Choice { text: text.into(), chance: 0.3, value }
    }

    fn options(seq: u64, opts: Vec<Choice>) -> Reply {
        Reply::Options { seq, opts, letters: Vec::new(), ms: 0.0 }
    }

    fn more_brain() -> (Brain, u64) {
        let mut b = brain();
        b.set_more(true);
        let outs = type_str(&mut b, "see you tomo");
        match outs.last().unwrap() {
            Out::Send(Job::Suggest { want_all, .. }) => assert!(*want_all, "the options are asked for"),
            o => panic!("{o:?}"),
        }
        let seq = last_seq(&outs);
        (b, seq)
    }

    fn shown(outs: &[Out]) -> (Vec<String>, usize) {
        match outs.last() {
            Some(Out::Show { items, sel, .. }) => (items.clone(), *sel),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn with_more_suggestions_the_box_lists_the_first_choice_then_the_best_others() {
        let (mut b, seq) = more_brain();
        assert_eq!(shown(&b.reply(&quick(seq, Some("rrow")))), (vec!["rrow".to_string()], 0));
        let outs = b.reply(&options(seq, vec![opt("rrow", 1.0), opt("rrows", 0.2), opt("w", 0.5), opt("x", -0.1)]));
        assert_eq!(shown(&outs), (vec!["rrow".to_string(), "w".to_string(), "rrows".to_string()], 0));
        assert!(b.nav_is_choice() && b.tab_is_accept());
    }

    #[test]
    fn with_one_suggestion_the_options_change_nothing() {
        let mut b = brain();
        let outs = type_str(&mut b, "tomo");
        let seq = last_seq(&outs);
        b.reply(&quick(seq, Some("rrow")));
        assert!(b.reply(&options(seq, vec![opt("rrow", 1.0), opt("w", 0.5)])).is_empty(), "options are only used when more are wanted");
        assert!(!b.nav_is_choice());
    }

    #[test]
    fn nothing_is_listed_when_nothing_is_worth_offering() {
        let (mut b, seq) = more_brain();
        b.reply(&quick(seq, None));
        assert_eq!(b.reply(&options(seq, vec![opt("a", -0.2), opt("b", -0.3)])), vec![Out::Hide]);
        assert!(!b.tab_is_accept());
        // an option worth offering is listed even when the engine's own first choice is quiet
        let outs = b.reply(&options(seq, vec![opt("a", 0.4), opt("b", -0.3)]));
        assert_eq!(shown(&outs).0, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn up_and_down_choose_and_tab_takes_the_chosen_one() {
        let (mut b, seq) = more_brain();
        b.reply(&quick(seq, Some("rrow")));
        b.reply(&options(seq, vec![opt("rrow", 1.0), opt("w", 0.5), opt("ws", 0.4)]));
        assert_eq!(shown(&b.key(Key::Nav { down: true, swallowed: true })), (vec!["rrow".to_string(), "w".to_string(), "ws".to_string()], 1));
        assert_eq!(shown(&b.key(Key::Nav { down: true, swallowed: true })).1, 2);
        assert_eq!(shown(&b.key(Key::Nav { down: true, swallowed: true })).1, 0, "it wraps round");
        assert_eq!(shown(&b.key(Key::Nav { down: false, swallowed: true })).1, 2);
        let outs = b.key(Key::Tab { swallowed: true });
        assert!(outs.contains(&Out::Type("ws".into())), "{outs:?}");
        assert_eq!(b.text(), "see you tomows");
        assert!(!b.nav_is_choice());
    }

    #[test]
    fn typing_on_shortens_the_list_and_keeps_the_chosen_suggestion() {
        let (mut b, seq) = more_brain();
        b.reply(&quick(seq, Some("rrow")));
        b.reply(&options(seq, vec![opt("rrow", 1.0), opt("w", 0.5), opt("ws", 0.4)]));
        b.key(Key::Nav { down: true, swallowed: true }); // "w"
        let outs = b.key(Key::Char('w'));
        let show = outs.iter().find(|o| matches!(o, Out::Show { .. })).expect("still shown");
        // "rrow" no longer fits; "w" became empty and goes, "ws" became "s"
        assert!(matches!(show, Out::Show { items, .. } if items == &vec!["s".to_string()]), "{show:?}");
        let outs = b.key(Key::Char('z'));
        assert!(outs.contains(&Out::Hide) || !outs.iter().any(|o| matches!(o, Out::Show { .. })), "{outs:?}");
        assert!(!b.tab_is_accept());
    }

    #[test]
    fn a_choice_key_that_arrives_late_still_moves_the_caret() {
        let (mut b, _) = more_brain();
        let outs = b.key(Key::Nav { down: false, swallowed: true });
        assert_eq!(outs.first(), Some(&Out::Arrow { down: false }));
        assert!(b.text().is_empty(), "the caret moved: nothing is followed any more");
        let mut b = Brain::new(); // a box where suggestions are not wanted
        assert_eq!(b.key(Key::Nav { down: true, swallowed: true }), vec![Out::Arrow { down: true }]);
        assert!(b.key(Key::Nav { down: true, swallowed: false }).is_empty());
    }

    #[test]
    fn switching_back_to_one_suggestion_keeps_the_chosen_one() {
        let (mut b, seq) = more_brain();
        b.reply(&quick(seq, Some("rrow")));
        b.reply(&options(seq, vec![opt("rrow", 1.0), opt("w", 0.5)]));
        b.key(Key::Nav { down: true, swallowed: true });
        let outs = b.set_more(false);
        assert_eq!(shown(&outs), (vec!["w".to_string()], 0));
        assert!(!b.nav_is_choice());
    }
}
