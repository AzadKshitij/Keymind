//! Suggestions in every text box of the system (Windows first), as a library the main program starts and stops inside
//! its own process. See the README, "Suggestions in every text box".
//!
//! ```no_run
//! let on = kb_sys::SystemWide::start(kb_sys::Options { autocorrect: true, more_suggestions: false, ghost_text: true, more_words: true, embedded: false }).unwrap();
//! on.set_autocorrect(false);
//! on.stop(); // the hooks are gone and every thread started has ended
//! ```

mod brain;
#[cfg(windows)]
mod win;

use std::path::PathBuf;

/// How to run.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// apply corrections when space is pressed (Backspace right after undoes one); learning and suggesting are not affected
    pub autocorrect: bool,
    /// list up to three suggestions in the box (Up and Down choose, Tab accepts) instead of one
    pub more_suggestions: bool,
    /// also draw the chosen suggestion in grey right after the caret, where the caret position is known exactly
    pub ghost_text: bool,
    /// let the suggestion run on over several words when the engine is sure of them (Tab takes one word at a time)
    pub more_words: bool,
    /// `true`: run an engine inside (for tests); `false`: use the engine hosted by this process (`kb_service::Host`),
    /// never starting a separate `kbd` program
    pub embedded: bool,
}

/// Suggestions in every text box, running. Dropping it stops it, like [`SystemWide::stop`].
pub struct SystemWide {
    #[cfg(windows)]
    run: Option<win::Running>,
}

impl SystemWide {
    /// Installs the keyboard and mouse hooks and starts the threads. Fails when it is already running (one at a time
    /// per process), when the hooks cannot be installed, and on systems other than Windows.
    pub fn start(opts: Options) -> Result<SystemWide, String> {
        #[cfg(windows)]
        {
            Ok(SystemWide { run: Some(win::start(opts)?) })
        }
        #[cfg(not(windows))]
        {
            let _ = opts;
            Err("system-wide suggestions are only built for Windows so far".into())
        }
    }

    /// switch corrections on or off while running
    pub fn set_autocorrect(&self, on: bool) {
        #[cfg(windows)]
        if let Some(r) = &self.run {
            r.set_autocorrect(on);
        }
        #[cfg(not(windows))]
        let _ = on;
    }

    /// switch between one suggestion and up to three while running
    pub fn set_more_suggestions(&self, on: bool) {
        #[cfg(windows)]
        if let Some(r) = &self.run {
            r.set_more_suggestions(on);
        }
        #[cfg(not(windows))]
        let _ = on;
    }

    /// switch multi-word suggestions on or off while running
    pub fn set_more_words(&self, on: bool) {
        #[cfg(windows)]
        if let Some(r) = &self.run {
            r.set_more_words(on);
        }
        #[cfg(not(windows))]
        let _ = on;
    }

    /// switch the grey text after the caret on or off while running
    pub fn set_ghost_text(&self, on: bool) {
        #[cfg(windows)]
        if let Some(r) = &self.run {
            r.set_ghost_text(on);
        }
        #[cfg(not(windows))]
        let _ = on;
    }

    /// Uninstalls the hooks, closes the suggestion box and ends every thread this started (the engine thread of an
    /// embedded engine ends by itself as soon as it has finished what it is doing). Nothing of ours keeps running.
    /// `start` can be called again afterwards.
    pub fn stop(self) {
        drop(self);
    }
}

/// the user's own list of programs where suggestions are never shown (one program name per line)
pub fn exclusions_file() -> PathBuf {
    kb_service::paths::data_dir().join("excluded_programs.txt")
}
