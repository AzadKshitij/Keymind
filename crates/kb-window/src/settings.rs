//! The settings page's data: `kb_ui::Settings` (what the page shows) from and into `kb_service::Config` (what is saved),
//! and the small file chores behind its buttons.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use kb_service::{Config, Model, paths};
use kb_ui::{ModelChoice, Settings};

/// the file of programs where the system-wide suggestions stay off (read by the system-wide module)
pub(crate) fn exclusions_path() -> PathBuf {
    paths::data_dir().join("excluded_programs.txt")
}

pub(crate) const EXCLUSIONS_HEADER: &str = "# Programs where Keymind stays off. One program name per line, for example:\n# notepad.exe\n";

/// the service's model choice as the settings page shows it
pub(crate) fn model_choice(model: Model) -> ModelChoice {
    match model {
        Model::Large => ModelChoice::Large,
        Model::Medium => ModelChoice::Medium,
        Model::Small => ModelChoice::Small,
    }
}

/// the settings page's choice as the service saves it
pub(crate) fn config_model(choice: ModelChoice) -> Model {
    match choice {
        ModelChoice::Large => Model::Large,
        ModelChoice::Medium => Model::Medium,
        ModelChoice::Small => Model::Small,
    }
}

/// what the settings page shows
pub(crate) fn settings_from(cfg: &Config, start_at_login: bool, learned_count: usize) -> Settings {
    Settings {
        model: model_choice(cfg.model),
        hinglish: cfg.hinglish,
        autocorrect: cfg.autocorrect,
        show_all: cfg.show_all,
        all_apps: cfg.all_apps,
        more_suggestions: cfg.more_suggestions,
        ghost_text: cfg.ghost_text,
        more_words: cfg.more_words,
        start_at_login,
        learned_file: cfg.lexicon().display().to_string(),
        learned_count,
        exclusions_file: exclusions_path().display().to_string(),
    }
}

/// Puts what the user changed on the page (`after` against `before`) into `cfg`, leaving everything else as it is, so a
/// change made elsewhere in the meantime (the tray menu) is not undone by a stale copy.
pub(crate) fn apply_diff(cfg: &mut Config, before: &Settings, after: &Settings) {
    if after.model != before.model {
        cfg.model = config_model(after.model);
    }
    if after.hinglish != before.hinglish {
        cfg.hinglish = after.hinglish;
    }
    if after.autocorrect != before.autocorrect {
        cfg.autocorrect = after.autocorrect;
    }
    if after.show_all != before.show_all {
        cfg.show_all = after.show_all;
    }
    if after.all_apps != before.all_apps {
        cfg.all_apps = after.all_apps;
    }
    if after.more_suggestions != before.more_suggestions {
        cfg.more_suggestions = after.more_suggestions;
    }
    if after.ghost_text != before.ghost_text {
        cfg.ghost_text = after.ghost_text;
    }
    if after.more_words != before.more_words {
        cfg.more_words = after.more_words;
    }
}

pub(crate) use kb_service::open::{ensure_file, open_path};

/// Shows the system's file dialog on its own thread (the window keeps drawing); the answer comes through the channel,
/// `None` when it was cancelled. `done` is called when the dialog has closed, to wake the window.
pub(crate) fn pick_file(start: Option<PathBuf>, done: impl FnOnce() + Send + 'static) -> Receiver<Option<PathBuf>> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("file-dialog".into())
        .spawn(move || {
            let mut d = rfd::FileDialog::new().set_title("Choose the learned-words file").add_filter("Text", &["txt"]).add_filter("All files", &["*"]);
            if let Some(dir) = start.filter(|d| d.is_dir()) {
                d = d.set_directory(dir);
            }
            let _ = tx.send(d.pick_file());
            done();
        })
        .expect("start the file dialog thread");
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_changed_fields_go_into_the_config() {
        let mut cfg = Config { autocorrect: false, all_apps: false, ..Config::default() };
        let before = settings_from(&Config::default(), false, 0);
        let mut after = before.clone();
        after.model = ModelChoice::Small;
        after.hinglish = false;
        apply_diff(&mut cfg, &before, &after);
        assert!(cfg.model == Model::Small && !cfg.hinglish);
        // not touched on the page, so what the tray set in the meantime stays
        assert!(!cfg.autocorrect && !cfg.all_apps);
    }

    #[test]
    fn ensure_file_creates_it_once_and_keeps_what_is_in_it() {
        let dir = std::env::temp_dir().join(format!("kb_window_ensure_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = dir.join("sub").join("x.txt");
        ensure_file(&f, "# hi\n").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "# hi\n");
        std::fs::write(&f, "mine\n").unwrap();
        ensure_file(&f, "# hi\n").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "mine\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
