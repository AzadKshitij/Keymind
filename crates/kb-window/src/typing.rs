//! The "Try it" box: a real text box with ghost text after the caret and a ranked list under it.
//!
//! * Tab accepts, Up/Down choose, Esc hides
//! * a space after a misspelt word retypes it when the engine is confident; Backspace right after undoes that
//! * words typed twice that are not English are learned (the engine keeps them in the learned-words file)
//! * answers that arrive late (their `seq` is not the newest) are dropped, and the engine is told when none is wanted

use eframe::egui::{self, Align2, EventFilter, FontId, Frame, Id, Key, Margin, Modifiers, Order, RichText, Stroke, TextEdit, Ui, vec2};
use kb_service::{Choice, Fixed, Job, Link, Reply};
use kb_ui::{Entry, Palette, Tokens};

/// what Backspace restores right after an autocorrect
pub(crate) struct Undo {
    pub before_text: String,
    pub before_caret: usize,
    pub after_text: String,
    pub word: String,
}

pub(crate) struct Typing {
    pub text: String,
    pub prev_text: String,
    /// Tab has just inserted a suggestion: the change it causes must not ask for a new one
    just_accepted: bool,
    pub caret: usize,
    /// ask the box for keyboard focus on the next frame (at the start and when the page is shown again)
    pub focus: bool,

    pub seq: u64,
    pub entries: Vec<Entry>,
    pub sel: usize,
    pub hidden: bool,
    pub letters: Vec<(char, f32)>,
    pub undo: Option<Undo>,
    pub note: String,

    /// follow the settings
    pub autocorrect: bool,
    pub show_all: bool,

    pub ms_quick: f64,
    pub ms_opts: f64,
    pub ms_fix: f64,
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '\''
}

fn char_to_byte(s: &str, idx: usize) -> usize {
    s.char_indices().nth(idx).map_or(s.len(), |(b, _)| b)
}

/// the one character inserted at `caret` (char index just after it), if `new` is `old` plus that character
fn single_insert(old: &str, new: &str, caret: usize) -> Option<char> {
    let n: Vec<char> = new.chars().collect();
    if n.len() != old.chars().count() + 1 || caret == 0 || caret > n.len() {
        return None;
    }
    let c = n[caret - 1];
    let mut m = n;
    m.remove(caret - 1);
    m.into_iter().eq(old.chars()).then_some(c)
}

fn input_id() -> Id {
    Id::unique("kb_window_input")
}

impl Typing {
    pub fn new(autocorrect: bool, show_all: bool) -> Typing {
        Typing {
            text: String::new(),
            prev_text: String::new(),
            just_accepted: false,
            caret: 0,
            focus: true,
            seq: 0,
            entries: Vec::new(),
            sel: 0,
            hidden: false,
            letters: Vec::new(),
            undo: None,
            note: String::new(),
            autocorrect,
            show_all,
            ms_quick: 0.0,
            ms_opts: 0.0,
            ms_fix: 0.0,
        }
    }

    fn chars_before_caret(&self, max: usize) -> String {
        let all: Vec<char> = self.text.chars().take(self.caret).collect();
        all[all.len().saturating_sub(max)..].iter().collect()
    }

    fn rest_of_line_is_empty(&self) -> bool {
        self.text.chars().skip(self.caret).next().is_none_or(|c| c == '\n')
    }

    fn set_caret(&mut self, ctx: &egui::Context, idx: usize) {
        let id = input_id();
        let mut st = TextEdit::load_state(ctx, id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(idx))));
        st.store(ctx, id);
        self.caret = idx;
    }

    pub fn popup_visible(&self) -> bool {
        !self.hidden && !self.entries.is_empty()
    }

    /// Backspace would put back the word that autocorrect just changed
    pub fn can_undo(&self) -> bool {
        self.undo.as_ref().is_some_and(|u| u.after_text == self.text)
    }

    pub fn request_suggestions(&mut self, link: &Link) {
        self.seq += 1;
        link.send(Job::Suggest { seq: self.seq, ctx: self.chars_before_caret(300), want_all: self.show_all, words: false });
    }

    /// the engine (re)connected: what is on screen came from the old one
    pub fn on_ready(&mut self, link: &Link) {
        self.entries.clear();
        if !self.text.is_empty() {
            self.request_suggestions(link);
        }
    }

    pub fn on_gone(&mut self) {
        self.entries.clear();
    }

    /// the answers that belong to the box (`Ready` and `Gone` are the window's business, see [`Typing::on_ready`])
    pub fn on_reply(&mut self, ctx: &egui::Context, link: &Link, r: &Reply) {
        match r {
            Reply::Quick { seq, complete, ms } => {
                if *seq == self.seq {
                    self.ms_quick = *ms;
                    self.entries = complete.iter().map(|t| Entry { text: t.clone(), chance: None, low: false }).collect();
                    self.sel = 0;
                    self.hidden = false;
                }
            }
            Reply::Options { seq, opts, letters, ms } => {
                if *seq == self.seq {
                    self.ms_opts = *ms;
                    self.letters = letters.clone();
                    self.merge_options(opts);
                }
            }
            Reply::Learned { word, .. } => {
                if !word.is_empty() {
                    self.note = format!("learned \u{201c}{word}\u{201d}");
                }
            }
            Reply::Fixed { ctx: fctx, fix, ms } => {
                self.ms_fix = *ms;
                self.apply_fix(ctx, link, fctx, fix.clone());
            }
            Reply::Ready { .. } | Reply::Gone => {}
        }
    }

    /// the keyboard's own choice first, then the other beam options that are worth offering
    fn merge_options(&mut self, opts: &[Choice]) {
        let greedy = self.entries.first().map(|e| e.text.clone());
        let keep_sel = self.entries.get(self.sel).map(|e| e.text.clone());
        let chance_of = |t: &str| opts.iter().find(|o| o.text == t).map(|o| o.chance as f32);
        let mut list: Vec<Entry> = Vec::new();
        if let Some(g) = greedy {
            list.push(Entry { chance: chance_of(&g), text: g, low: false });
        }
        let mut rest: Vec<&Choice> = opts.iter().filter(|o| !list.iter().any(|e| e.text == o.text)).filter(|o| o.value > 0.0 || self.show_all).collect();
        rest.sort_by(|a, b| b.value.partial_cmp(&a.value).unwrap_or(std::cmp::Ordering::Equal));
        for o in rest {
            list.push(Entry { text: o.text.clone(), chance: Some(o.chance as f32), low: o.value <= 0.0 });
        }
        self.sel = keep_sel.and_then(|t| list.iter().position(|e| e.text == t)).unwrap_or(0);
        self.entries = list;
    }

    fn apply_fix(&mut self, ctx: &egui::Context, link: &Link, fctx: &str, fix: Option<Fixed>) {
        let Some(f) = fix else { return };
        let fresh = self.chars_before_caret(300) == fctx; // nothing typed since the space
        let mut committed = f.typed.clone();
        if self.autocorrect && fresh && f.fixed && f.applied != f.typed {
            let before: Vec<char> = self.text.chars().take(self.caret).collect();
            let spaces = before.iter().rev().take_while(|c| **c == ' ').count();
            let word_end = before.len() - spaces;
            let word_len = f.typed.chars().count();
            if word_end >= word_len && before[word_end - word_len..word_end].iter().collect::<String>() == f.typed {
                let head: String = before[..word_end - word_len].iter().collect();
                let rest: String = self.text.chars().skip(self.caret).collect();
                let new_before = format!("{head}{}{}", f.applied, " ".repeat(spaces));
                let new_caret = new_before.chars().count();
                let old = std::mem::replace(&mut self.text, format!("{new_before}{rest}"));
                self.undo = Some(Undo { before_text: old, before_caret: self.caret, after_text: self.text.clone(), word: f.typed.clone() });
                self.note = format!("{}  ->  {}", f.typed, f.applied);
                committed = f.applied.clone();
                self.set_caret(ctx, new_caret);
            }
        }
        // a rule fix can span earlier words; only the word just finished is learned
        let word = committed.split_whitespace().last().unwrap_or("").to_string();
        link.send(Job::Observe(word));
    }

    fn accept(&mut self, ctx: &egui::Context) {
        let Some(e) = self.entries.get(self.sel) else { return };
        let ins = e.text.clone();
        let at = char_to_byte(&self.text, self.caret);
        self.text.insert_str(at, &ins);
        let to = self.caret + ins.chars().count();
        self.set_caret(ctx, to);
        self.entries.clear();
        self.undo = None;
        self.just_accepted = true;
    }

    pub fn undo_fix(&mut self, ctx: &egui::Context, link: &Link) {
        if let Some(u) = self.undo.take() {
            self.text = u.before_text;
            self.set_caret(ctx, u.before_caret);
            self.note = format!("kept \u{201c}{}\u{201d}", u.word);
            link.send(Job::Observe(u.word));
        }
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.note.clear();
        self.focus = true;
    }

    /// react to a change of the text (typed, pasted, accepted, corrected)
    fn on_change(&mut self, link: &Link) {
        let inserted = single_insert(&self.prev_text, &self.text, self.caret);
        let word_ended = inserted == Some(' ') && self.text.chars().take(self.caret.saturating_sub(1)).last().is_some_and(is_word_char);
        // keep what is still valid: typing the next character of a suggestion shortens it instead of dropping it
        match inserted {
            Some(c) => {
                self.entries.retain_mut(|e| {
                    if e.text.starts_with(c) {
                        e.text.remove(0);
                        !e.text.is_empty()
                    } else {
                        false
                    }
                });
                self.sel = self.sel.min(self.entries.len().saturating_sub(1));
            }
            None => self.entries.clear(),
        }
        self.hidden = false;
        if self.undo.as_ref().is_some_and(|u| u.after_text != self.text) {
            self.undo = None;
        }
        if word_ended {
            // request_suggestions below takes this number for the space's `Suggest`, so the engine can tell when
            // this fix has already been typed past
            let seq = self.seq + 1;
            link.send(Job::Fix { ctx: self.chars_before_caret(300), complete: self.caret <= 300, seq });
        } else if inserted.is_some() && self.text.chars().take(self.caret).last().is_some_and(|c| !is_word_char(c)) {
            // punctuation or a newline also ends a word: count it for the personal list
            let words: Vec<String> = self.chars_before_caret(60).rsplit(|c: char| !is_word_char(c)).filter(|w| !w.is_empty()).take(1).map(str::to_string).collect();
            for w in words {
                link.send(Job::Observe(w));
            }
        }
        if self.just_accepted {
            // the word was just taken with Tab: nothing is asked until the next key, so the list does not come back
            self.just_accepted = false;
            self.seq += 1;
            link.cancel(self.seq);
            self.entries.clear();
        } else if self.rest_of_line_is_empty() {
            self.request_suggestions(link);
        } else {
            self.seq += 1; // an answer still on its way no longer matches the text
            link.cancel(self.seq);
            self.entries.clear();
        }
    }

    /// keys that belong to the suggestion list are taken before the text box sees them
    fn take_keys(&mut self, ctx: &egui::Context, link: &Link) {
        let mut accept = false;
        let mut undo = false;
        let n = self.entries.len();
        let visible = self.popup_visible();
        let can_undo = self.can_undo();
        ctx.input_mut(|i| {
            if visible {
                accept = i.consume_key(Modifiers::NONE, Key::Tab);
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    self.sel = (self.sel + 1) % n;
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    self.sel = (self.sel + n - 1) % n;
                }
                if i.consume_key(Modifiers::NONE, Key::Escape) {
                    self.hidden = true;
                }
            }
            if can_undo {
                undo = i.consume_key(Modifiers::NONE, Key::Backspace);
            }
        });
        if accept {
            self.accept(ctx);
        }
        if undo {
            self.undo_fix(ctx, link);
        }
    }

    /// the word being typed, which the list shows dimmed in front of each completion
    fn prefix(&self) -> String {
        let before: Vec<char> = self.text.chars().take(self.caret).collect();
        let start = before.iter().rposition(|c| !is_word_char(*c)).map_or(0, |p| p + 1);
        before[start..].iter().collect()
    }

    /// draws the box and, over it, the ghost text and the list; handles the keys
    pub fn show(&mut self, ui: &mut Ui, p: &Palette, t: &Tokens, link: &Link) {
        let ctx = ui.ctx().clone();
        self.take_keys(&ctx, link);

        let font = FontId::proportional(22.0);
        let frame = Frame::new().fill(p.card).stroke(Stroke::new(1.5, p.accent)).corner_radius(t.radius).inner_margin(Margin::same(14));
        let out = TextEdit::multiline(&mut self.text)
            .id(input_id())
            .font(font.clone())
            .text_color(p.text)
            .frame(frame)
            .desired_width(f32::INFINITY)
            .desired_rows(6)
            .hint_text(RichText::new("Type here. Try: see you tomo   or   I will be there tomorow ").font(font.clone()).color(p.weak))
            .event_filter(EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
            .show(ui);
        let box_rect = out.response.response.rect;
        if self.focus {
            out.response.response.request_focus();
            self.focus = false;
        }
        let selection_empty = out.cursor_range.is_none_or(|r| r.primary == r.secondary);
        self.caret = out.cursor_range.map_or(self.text.chars().count(), |r| r.primary.index.0);
        let caret_rect = out.cursor_range.map(|r| out.galley.pos_from_cursor(r.primary).translate(out.galley_pos.to_vec2()));
        if self.text != self.prev_text {
            if selection_empty {
                self.on_change(link);
            } else {
                self.entries.clear();
            }
            self.prev_text = self.text.clone();
        }

        // ghost text: the chosen suggestion, dimmed, right after the caret
        if let (true, Some(r), Some(e)) = (self.popup_visible(), caret_rect, self.entries.get(self.sel)) {
            let ghost = e.text.replace('\n', " ");
            ui.painter().with_clip_rect(box_rect).text(r.left_top() + vec2(1.0, 0.0), Align2::LEFT_TOP, ghost, font, p.weak);
        }

        // the ranked list, just under the caret (above it when there is no room below)
        if self.popup_visible() && self.entries.len() > 1 {
            if let Some(r) = caret_rect {
                let height = 28.0 * self.entries.len() as f32 + 12.0 + 30.0;
                let below = r.left_bottom() + vec2(0.0, 6.0);
                let pos = if below.y + height > ctx.content_rect().bottom() && r.top() - 6.0 - height > ctx.content_rect().top() { egui::pos2(below.x, r.top() - 6.0 - height) } else { below };
                let prefix = self.prefix();
                egui::Area::new(Id::unique("kb_window_list")).order(Order::Foreground).fixed_pos(pos).interactable(false).show(&ctx, |ui| {
                    kb_ui::widgets::suggestion_list(ui, p, t, &prefix, &self.entries, self.sel);
                });
            }
        }
    }
}
