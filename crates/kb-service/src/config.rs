//! The user's settings, in one small file (`settings.json` in the data folder) that every part of the program reads:
//! the tray process applies them, the window changes them.

use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::paths;
use crate::proto::Which;

/// which model to run: names only the size, not the internal "K0"/"K4"/"K5" names
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    Small,
    Medium,
    #[default]
    Large,
}

impl Model {
    pub fn which(self) -> Which {
        match self {
            Model::Small => Which::K0,
            Model::Medium => Which::K4,
            Model::Large => Which::K5,
        }
    }
}

impl From<Which> for Model {
    fn from(w: Which) -> Model {
        match w {
            Which::K0 => Model::Small,
            Which::K4 => Model::Medium,
            Which::K5 => Model::Large,
        }
    }
}

/// Accepts both the current names (`"large"`, `"medium"`, `"small"`) and the old boolean setting
/// (`large_model: true/false`), so an existing settings file keeps its choice.
impl<'de> Deserialize<'de> for Model {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Model, D::Error> {
        struct ModelVisitor;
        impl Visitor<'_> for ModelVisitor {
            type Value = Model;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a model size (small, medium or large) or an old true/false value")
            }
            fn visit_bool<E: de::Error>(self, large: bool) -> Result<Model, E> {
                Ok(if large { Model::Large } else { Model::Small })
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Model, E> {
                match v {
                    "small" => Ok(Model::Small),
                    "medium" => Ok(Model::Medium),
                    "large" => Ok(Model::Large),
                    _ => Err(E::unknown_variant(v, &["small", "medium", "large"])),
                }
            }
        }
        d.deserialize_any(ModelVisitor)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// the model to run (large 6.8 MB, medium 3.5 MB or small 36 KB); old files say `large_model`
    #[serde(alias = "large_model")]
    pub model: Model,
    /// the Hinglish word list
    pub hinglish: bool,
    pub autocorrect: bool,
    /// list the less likely completions too
    pub show_all: bool,
    /// suggestions in every text box of the system (Windows)
    pub all_apps: bool,
    /// the box next to the caret lists up to three completions instead of one (Up and Down choose, Tab accepts)
    pub more_suggestions: bool,
    /// the chosen suggestion also appears in grey right after the caret, inside the other program's text box
    pub ghost_text: bool,
    /// the suggestion may run on over several words when the engine is quite sure of them; Tab takes one word at a time
    pub more_words: bool,
    /// where learned words are kept; `None` is the default file in the data folder
    pub learned_file: Option<String>,
}

impl Default for Config {
    fn default() -> Config {
        Config { model: Model::Large, hinglish: true, autocorrect: true, show_all: false, all_apps: true, more_suggestions: false, ghost_text: true, more_words: true, learned_file: None }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        paths::data_dir().join("settings.json")
    }

    /// the saved settings; anything missing or unreadable is the default
    pub fn load() -> Config {
        std::fs::read_to_string(Config::path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// saves them (written aside and renamed, so a reader never sees half a file)
    pub fn save(&self) -> io::Result<()> {
        let path = Config::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).map_err(io::Error::other)?)?;
        std::fs::rename(&tmp, &path)
    }

    /// when the file last changed (to notice a change made by the window)
    pub fn stamp() -> Option<SystemTime> {
        std::fs::metadata(Config::path()).and_then(|m| m.modified()).ok()
    }

    pub fn which(&self) -> Which {
        self.model.which()
    }

    /// the learned-words file in use
    pub fn lexicon(&self) -> PathBuf {
        self.learned_file.as_ref().filter(|f| !f.trim().is_empty()).map(PathBuf::from).unwrap_or_else(paths::lexicon_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_have_suggest_in_all_apps_on_and_the_large_model() {
        let c = Config::default();
        assert!(c.all_apps && c.model == Model::Large && c.hinglish && c.autocorrect && !c.show_all && !c.more_suggestions && c.ghost_text && c.more_words);
        assert_eq!(c.which(), Which::K5);
    }

    #[test]
    fn a_partial_or_unknown_file_still_loads_with_defaults_for_the_rest() {
        let c: Config = serde_json::from_str(r#"{"hinglish": false, "something_new": 1}"#).unwrap();
        assert!(!c.hinglish && c.all_apps && c.model == Model::Large);
        let c: Config = serde_json::from_str(r#"{"large_model": false, "learned_file": "D:\\w.txt"}"#).unwrap();
        assert_eq!(c.model, Model::Small);
        assert_eq!(c.which(), Which::K0);
        assert_eq!(c.lexicon(), PathBuf::from("D:\\w.txt"));
    }

    #[test]
    fn all_three_models_load_and_save_by_name() {
        for (name, model, which) in [("small", Model::Small, Which::K0), ("medium", Model::Medium, Which::K4), ("large", Model::Large, Which::K5)] {
            let c: Config = serde_json::from_str(&format!(r#"{{"model": "{name}"}}"#)).unwrap();
            assert_eq!(c.model, model);
            assert_eq!(c.which(), which);
            assert_eq!(serde_json::from_str::<Config>(&serde_json::to_string(&c).unwrap()).unwrap().model, model);
        }
        let old_true: Config = serde_json::from_str(r#"{"large_model": true}"#).unwrap();
        assert_eq!(old_true.model, Model::Large);
    }

    #[test]
    fn the_default_word_file_is_used_when_none_or_blank_is_chosen() {
        let c = Config { learned_file: Some("  ".into()), ..Config::default() };
        assert_eq!(c.lexicon(), paths::lexicon_path());
    }
}
