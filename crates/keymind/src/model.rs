//! What the tray knows and decides, with no window system in it (so it is tested directly): the engine's state as it
//! last reported it, the words on the menu, and what a changed settings file asks the tray to do.

use kb_service::{Config, Reply, Which};

/// the engine as last heard from
#[derive(Clone, Debug)]
pub struct State {
    pub online: bool,
    pub which: Which,
    pub learned: usize,
    /// the engine could not be started at all
    pub failed: Option<String>,
}

impl State {
    pub fn new() -> State {
        State { online: false, which: Which::K5, learned: 0, failed: None }
    }

    /// takes in a reply; true if something the menu shows changed
    pub fn apply(&mut self, r: &Reply) -> bool {
        let before = (self.online, self.which, self.learned);
        match r {
            Reply::Ready { which, learned, .. } => {
                self.online = true;
                self.which = *which;
                self.learned = *learned;
            }
            Reply::Learned { count, .. } => self.learned = *count,
            Reply::Gone => self.online = false,
            _ => {}
        }
        before != (self.online, self.which, self.learned)
    }

    pub fn status_line(&self) -> String {
        if let Some(e) = &self.failed {
            return format!("The engine did not start: {e}");
        }
        if !self.online {
            return "Starting...".into();
        }
        let model = match self.which {
            Which::K0 => "Small model",
            Which::K4 => "Medium model",
            Which::K5 => "Large model",
        };
        match self.learned {
            1 => format!("Ready: {model}, 1 learned word"),
            n => format!("Ready: {model}, {n} learned words"),
        }
    }

    pub fn tooltip(&self) -> String {
        format!("Keymind - {}", self.status_line())
    }
}

/// what the tray has to do after the settings file changed
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Model(Which),
    Hinglish(bool),
    Autocorrect(bool),
    AllApps(bool),
    /// up to three suggestions in the popup, or one
    MoreSuggestions(bool),
    /// the grey text after the caret in other programs, or not
    GhostText(bool),
    /// suggestions that run on over a few words, or only the word being typed
    MoreWords(bool),
    /// another learned-words file: the engine is started again on it
    LearnedFile,
}

/// the differences between the settings the tray runs on and the ones now on disk
pub fn changes(old: &Config, new: &Config) -> Vec<Change> {
    let mut v = Vec::new();
    if old.model != new.model {
        v.push(Change::Model(new.which()));
    }
    if old.hinglish != new.hinglish {
        v.push(Change::Hinglish(new.hinglish));
    }
    if old.autocorrect != new.autocorrect {
        v.push(Change::Autocorrect(new.autocorrect));
    }
    if old.all_apps != new.all_apps {
        v.push(Change::AllApps(new.all_apps));
    }
    if old.more_suggestions != new.more_suggestions {
        v.push(Change::MoreSuggestions(new.more_suggestions));
    }
    if old.ghost_text != new.ghost_text {
        v.push(Change::GhostText(new.ghost_text));
    }
    if old.more_words != new.more_words {
        v.push(Change::MoreWords(new.more_words));
    }
    if old.lexicon() != new.lexicon() {
        v.push(Change::LearnedFile);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(which: Which, learned: usize) -> Reply {
        Reply::Ready { which, params: 6_831_104, learned, seed: true }
    }

    #[test]
    fn the_state_follows_what_the_engine_says() {
        let mut s = State::new();
        assert_eq!(s.status_line(), "Starting...");
        assert!(s.apply(&ready(Which::K5, 3)));
        assert_eq!(s.status_line(), "Ready: Large model, 3 learned words");
        assert!(!s.apply(&ready(Which::K5, 3)), "nothing changed");
        assert!(s.apply(&ready(Which::K4, 1)));
        assert_eq!(s.status_line(), "Ready: Medium model, 1 learned word");
        assert!(s.apply(&ready(Which::K0, 1)));
        assert_eq!(s.status_line(), "Ready: Small model, 1 learned word");
        assert!(s.apply(&Reply::Learned { word: "zorp".into(), count: 4 }));
        assert!(s.status_line().ends_with("4 learned words"));
        assert!(s.apply(&Reply::Gone) && !s.online);
        assert_eq!(s.status_line(), "Starting...");
        s.failed = Some("port in use".into());
        assert!(s.tooltip().contains("did not start"));
        assert!(!s.apply(&Reply::Quick { seq: 1, complete: None, ms: 0.0 }));
    }

    #[test]
    fn a_changed_settings_file_turns_into_the_right_jobs() {
        let a = Config::default();
        assert!(changes(&a, &a).is_empty());
        let b = Config { model: kb_service::Model::Small, all_apps: false, ..a.clone() };
        assert_eq!(changes(&a, &b), vec![Change::Model(Which::K0), Change::AllApps(false)]);
        let m = Config { model: kb_service::Model::Medium, ..a.clone() };
        assert_eq!(changes(&a, &m), vec![Change::Model(Which::K4)]);
        let c = Config { hinglish: false, autocorrect: false, show_all: true, ..a.clone() };
        assert_eq!(changes(&a, &c), vec![Change::Hinglish(false), Change::Autocorrect(false)], "show_all is the window's own business");
        let e = Config { more_suggestions: true, ..a.clone() };
        assert_eq!(changes(&a, &e), vec![Change::MoreSuggestions(true)]);
        let g = Config { ghost_text: false, ..a.clone() };
        assert_eq!(changes(&a, &g), vec![Change::GhostText(false)]);
        let w = Config { more_words: false, ..a.clone() };
        assert_eq!(changes(&a, &w), vec![Change::MoreWords(false)]);
        let d = Config { learned_file: Some("D:\\words.txt".into()), ..a.clone() };
        assert_eq!(changes(&a, &d), vec![Change::LearnedFile]);
        let blank = Config { learned_file: Some(" ".into()), ..a.clone() };
        assert!(changes(&a, &blank).is_empty(), "a blank file name is the default file");
    }
}
