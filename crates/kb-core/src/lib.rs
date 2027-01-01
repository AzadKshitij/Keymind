//! kb-core: the keyboard's suggestion engine. A character-level Llama LM with int8 weights, a KV cache, and the
//! decision rules (when to complete, how far, when to autocorrect) on top.
pub mod keyboard;
pub mod lexicon;
pub mod model;
pub mod rules;
pub mod tok;
pub mod words;

pub use keyboard::{Fix, FixRow, FixStatus, Keyboard, Kind, Opt, Step};
pub use lexicon::Lexicon;
pub use model::{Config, Model, Rules};
pub use rules::RuleLayer;
