//! What a window and the engine program say to each other: one JSON object per line over a local socket.
//!
//! A client opens a connection and sends a [`Hello`] with the secret from the discovery file; the engine program
//! answers `{"ok":true,...}` and from then on the client sends [`Job`] lines and receives [`Reply`] lines.

use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Which {
    K0,
    K4,
    K5,
}

/// first line of a connection, client to engine
#[derive(Debug, Serialize, Deserialize)]
pub struct Hello {
    pub token: String,
    pub version: u32,
}

/// first line of a connection, engine to client
#[derive(Debug, Serialize, Deserialize)]
pub struct Welcome {
    pub ok: bool,
    pub version: u32,
    pub error: Option<String>,
}

/// client to engine
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Job {
    /// complete + alternatives + next letters for the text before the caret
    /// `words`: the first choice may run on over several words when the engine is sure of them
    Suggest { seq: u64, ctx: String, want_all: bool, #[serde(default)] words: bool },
    /// like `Suggest`, but only the immediate completion is wanted (no alternatives, no next letters): the hot path
    /// of typing in other apps, where the box only shows one ghost suggestion
    SuggestQuick { seq: u64, ctx: String, #[serde(default)] words: bool },
    /// "answers for requests up to `seq` are no longer wanted" (the text changed and nothing new is asked)
    Cancel { seq: u64 },
    /// the text before the caret ends with a space that just ended a word; `seq` is the suggestion number the
    /// accompanying `Suggest`/`SuggestQuick` uses, so the engine can skip a fix the user has already typed past
    Fix { ctx: String, #[serde(default)] complete: bool, #[serde(default)] seq: u64 },
    /// a word was typed (counted for the personal word list)
    Observe(String),
    SeedOn(bool),
    ForgetAll,
    Switch(Which),
    /// asks for a `Ready` reply
    Status,
    /// stop the engine program
    Shutdown,
}

/// one alternative completion
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Choice {
    pub text: String,
    pub chance: f64,
    pub value: f64,
}

/// the verdict on a word that was just finished
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Fixed {
    pub typed: String,
    /// the engine is confident enough to retype it
    pub fixed: bool,
    pub applied: String,
}

/// engine to client
#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    Ready { which: Which, params: usize, learned: usize, seed: bool },
    Quick { seq: u64, complete: Option<String>, ms: f64 },
    Options { seq: u64, opts: Vec<Choice>, letters: Vec<(char, f32)>, ms: f64 },
    Fixed { ctx: String, fix: Option<Fixed>, ms: f64 },
    Learned { word: String, count: usize },
    /// made up by the client side when the connection to the engine program is lost (it keeps trying to reconnect)
    Gone,
}
