//! The one window of Keymind: Try it, Settings, About.
//!
//! The main program runs it as `--window`, in a process of its own, started by the tray process. The engine lives in
//! the tray process; this window is only a client of it (`Link::remote`, never starting another engine), so closing the
//! window costs nothing and the engine keeps serving every other program.
//!
//! * Settings are in `settings.json` ([`kb_service::Config`]). A change made here is saved at once and sent to the
//!   running engine; a change made elsewhere (the tray menu) is noticed by a check every 1.5 seconds.
//! * Idle means idle: the window repaints for input, for an answer from the engine and for that one check.

mod settings;
mod typing;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Frame, Id, Margin, Stroke};
use kb_service::{Config, Job, Link, RemoteOptions, Reply, Which, autostart};
use kb_ui::pages::{about_page, nav, settings_page, type_header};
use kb_ui::widgets::{ButtonKind, banner, button, next_letters, stat_line, text};
use kb_ui::{EngineStatus, ModelChoice, Page, Palette, SettingsEvent, Tokens};

use typing::Typing;

/// how often the settings file and the start-at-login entry are looked at
const POLL: Duration = Duration::from_millis(1500);
/// how long "starting" is shown before an engine that cannot be reached counts as stopped
const STARTING_FOR: Duration = Duration::from_secs(4);

/// Opens the window and blocks until it is closed.
pub fn run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([940.0, 680.0])
            .with_min_inner_size([640.0, 480.0])
            .with_title("Keymind")
            .with_icon(Arc::new(kb_ui::widgets::app_icon_data(64))),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native("Keymind", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

pub(crate) struct App {
    link: Link,
    tokens: Tokens,
    page: Page,

    /// the saved settings as last read
    cfg: Config,
    cfg_stamp: Option<SystemTime>,
    /// the login entry exists
    autostart: bool,
    last_poll: Instant,

    /// the engine answered and the link is up
    online: bool,
    /// since when it has not been (for "starting" against "stopped")
    down_since: Instant,
    which: Which,
    params: usize,
    learned: usize,
    seed: bool,

    typing: Typing,
    /// the "forget all learned words?" question is open
    confirm_forget: bool,
    /// something that went wrong in a settings action, shown at the top of the page
    problem: Option<String>,
    picker: Option<Receiver<Option<PathBuf>>>,
}

impl App {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> App {
        let ctx = cc.egui_ctx.clone();
        let wake: kb_service::Wake = Arc::new(move || ctx.request_repaint());
        // the engine is hosted by the tray process: this window only connects, it never starts one
        let link = Link::remote(wake, RemoteOptions { start_if_missing: false, daemon_path: None });
        App::with_link(&cc.egui_ctx, link)
    }

    pub(crate) fn with_link(ctx: &egui::Context, link: Link) -> App {
        let tokens = Tokens { dark: kb_service::theme::system_dark(), ..Tokens::default() };
        kb_ui::setup_fonts(ctx);
        kb_ui::apply(ctx, &tokens);
        // a blinking caret wakes the program twice a second for as long as the box has focus; idle should cost nothing
        ctx.global_style_mut(|s| s.visuals.text_cursor.blink = false);
        let cfg = Config::load();
        App {
            link,
            tokens,
            page: Page::Type,
            typing: Typing::new(cfg.autocorrect, cfg.show_all),
            cfg_stamp: Config::stamp(),
            cfg,
            autostart: autostart::status().is_some(),
            last_poll: Instant::now(),
            online: false,
            down_since: Instant::now(),
            which: Which::S4,
            params: 0,
            learned: 0,
            seed: true,
            confirm_forget: false,
            problem: None,
            picker: None,
        }
    }

    // ---- the engine -------------------------------------------------------------------------------------------------

    fn status(&self) -> EngineStatus {
        if self.online {
            let model = if self.which == Which::S4 { ModelChoice::Large } else { ModelChoice::Small };
            EngineStatus::Running { model, params: self.params, learned: self.learned }
        } else if self.down_since.elapsed() < STARTING_FOR {
            EngineStatus::Starting
        } else {
            EngineStatus::Stopped
        }
    }

    fn pump(&mut self, ctx: &egui::Context) {
        while let Ok(r) = self.link.try_recv() {
            match &r {
                Reply::Ready { which, params, learned, seed } => {
                    self.online = true;
                    self.which = *which;
                    self.params = *params;
                    self.learned = *learned;
                    self.seed = *seed;
                    // an engine that just (re)started may not know the settings: tell it, from the file as it is now
                    let cfg = Config::load();
                    if cfg.which() != *which {
                        self.link.send(Job::Switch(cfg.which()));
                    }
                    if cfg.hinglish != *seed {
                        self.link.send(Job::SeedOn(cfg.hinglish));
                        self.seed = cfg.hinglish;
                    }
                    self.typing.on_ready(&self.link);
                }
                Reply::Learned { count, .. } => self.learned = *count,
                Reply::Gone => {
                    self.online = false;
                    self.down_since = Instant::now();
                    self.typing.on_gone();
                }
                _ => {}
            }
            self.typing.on_reply(ctx, &self.link, &r);
        }
        let picked = match &self.picker {
            Some(rx) => match rx.try_recv() {
                Ok(p) => Some(p),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(None),
            },
            None => None,
        };
        if let Some(p) = picked {
            self.picker = None;
            if let Some(path) = p {
                self.set_learned_file(path);
            }
        }
    }

    // ---- settings ---------------------------------------------------------------------------------------------------

    /// look at the settings file and the login entry (they may have been changed from the tray menu)
    pub(crate) fn poll(&mut self) {
        self.last_poll = Instant::now();
        let stamp = Config::stamp();
        if stamp != self.cfg_stamp {
            self.cfg_stamp = stamp;
            self.cfg = Config::load();
            self.sync_typing();
        }
        self.autostart = autostart::status().is_some();
    }

    fn sync_typing(&mut self) {
        self.typing.autocorrect = self.cfg.autocorrect;
        if self.typing.show_all != self.cfg.show_all {
            self.typing.show_all = self.cfg.show_all;
            if !self.typing.text.is_empty() {
                self.typing.request_suggestions(&self.link);
            }
        }
    }

    /// saves `cfg` and tells the running engine what changed
    fn save_config(&mut self, cfg: Config) {
        let old = self.cfg.clone();
        match cfg.save() {
            Ok(()) => {
                self.cfg_stamp = Config::stamp();
                self.problem = None;
            }
            Err(e) => self.problem = Some(format!("Could not save the settings: {e}")),
        }
        if cfg.which() != old.which() {
            self.link.send(Job::Switch(cfg.which()));
        }
        if cfg.hinglish != old.hinglish {
            self.link.send(Job::SeedOn(cfg.hinglish));
        }
        self.cfg = cfg;
        self.sync_typing();
    }

    /// what the user changed on the page: save it, send it to the engine, switch the login entry
    pub(crate) fn apply_settings(&mut self, before: &kb_ui::Settings, after: &kb_ui::Settings) {
        let mut cfg = Config::load(); // fresh, so a change made elsewhere meanwhile is kept
        settings::apply_diff(&mut cfg, before, after);
        if cfg != self.cfg {
            self.save_config(cfg);
        }
        if after.start_at_login != before.start_at_login {
            let result = if after.start_at_login {
                std::env::current_exe().and_then(|exe| autostart::enable_with_args(&exe, &["--background"]))
            } else {
                autostart::disable()
            };
            if let Err(e) = result {
                self.problem = Some(format!("Could not change start at login: {e}"));
            }
            self.autostart = autostart::status().is_some();
        }
    }

    /// uses another learned-words file (the tray notices the change and restarts the engine with it)
    pub(crate) fn set_learned_file(&mut self, path: PathBuf) {
        let mut cfg = Config::load();
        cfg.learned_file = Some(path.display().to_string());
        self.save_config(cfg);
    }

    fn open_file(&mut self, path: PathBuf, header: &str) {
        let result = settings::ensure_file(&path, header).and_then(|()| settings::open_path(&path));
        if let Err(e) = result {
            self.problem = Some(format!("Could not open {}: {e}", path.display()));
        }
    }

    fn on_event(&mut self, ctx: &egui::Context, ev: SettingsEvent) {
        match ev {
            SettingsEvent::OpenLearnedFile => self.open_file(self.cfg.lexicon(), ""),
            SettingsEvent::OpenExclusionsFile => self.open_file(settings::exclusions_path(), settings::EXCLUSIONS_HEADER),
            SettingsEvent::ChooseLearnedFile => {
                if self.picker.is_none() {
                    let ctx = ctx.clone();
                    self.picker = Some(settings::pick_file(self.cfg.lexicon().parent().map(PathBuf::from), move || ctx.request_repaint()));
                }
            }
            SettingsEvent::ForgetLearned => self.confirm_forget = true,
            SettingsEvent::ModelChanged | SettingsEvent::SwitchChanged => {} // already in the settings that were compared
        }
    }

    /// "forget all" was confirmed
    pub(crate) fn forget_all(&mut self) {
        self.link.send(Job::ForgetAll);
        self.confirm_forget = false;
    }

    // ---- the pages --------------------------------------------------------------------------------------------------

    fn settings_ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if let Some(msg) = self.problem.clone() {
            banner(ui, p, &self.tokens, p.danger, &msg, None);
            ui.add_space(8.0);
        }
        let before = settings::settings_from(&self.cfg, self.autostart, self.learned);
        let mut after = before.clone();
        let status = self.status();
        let events = settings_page(ui, p, &self.tokens, &mut after, &status);
        if after != before {
            self.apply_settings(&before, &after);
        }
        let ctx = ui.ctx().clone();
        for ev in events {
            self.on_event(&ctx, ev);
        }
    }

    fn type_ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let t = self.tokens;
        let status = self.status();
        type_header(ui, p, &status);
        match &status {
            EngineStatus::Starting => {
                banner(ui, p, &t, p.warn, "The engine is starting. Suggestions will appear in a moment.", None);
                ui.add_space(8.0);
            }
            EngineStatus::Stopped => {
                banner(ui, p, &t, p.danger, "The engine is not running. This window keeps trying to reach it.", None);
                ui.add_space(8.0);
            }
            EngineStatus::Running { .. } => {}
        }
        self.typing.show(ui, p, &t, &self.link);
        ui.add_space(6.0);
        if !self.typing.letters.is_empty() && !self.typing.text.is_empty() {
            next_letters(ui, p, &self.typing.letters);
        }
        if !self.typing.note.is_empty() && !self.typing.text.is_empty() {
            let can_undo = self.typing.can_undo();
            let note = self.typing.note.clone();
            if banner(ui, p, &t, p.ok, &note, can_undo.then_some("Undo")) {
                let ctx = ui.ctx().clone();
                self.typing.undo_fix(&ctx, &self.link);
            }
        }
        ui.horizontal(|ui| {
            if !self.typing.text.is_empty() && button(ui, p, &t, "Clear", ButtonKind::Quiet).clicked() {
                self.typing.clear();
            }
        });
        if let EngineStatus::Running { params, learned, .. } = status {
            ui.add_space(4.0);
            stat_line(ui, p, params, learned, self.typing.ms_quick as f32, "");
        }
    }

    fn forget_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let mut answer = None;
        let n = self.learned;
        let t = self.tokens;
        let modal = egui::Modal::new(Id::unique("kb_forget_all")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(text("Forget all learned words?", 17.0, p.text).strong());
            ui.add_space(4.0);
            ui.label(text(&format!("This removes the {n} words Keymind learned from you. It cannot be undone."), 13.0, p.weak));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if button(ui, p, &t, "Forget all", ButtonKind::Danger).clicked() {
                    answer = Some(true);
                }
                if button(ui, p, &t, "Cancel", ButtonKind::Secondary).clicked() {
                    answer = Some(false);
                }
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(false);
        }
        match answer {
            Some(true) => self.forget_all(),
            Some(false) => self.confirm_forget = false,
            None => {}
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.pump(&ctx);
        if self.last_poll.elapsed() >= POLL {
            self.poll();
            // follow the system's dark / light setting
            let dark = kb_service::theme::system_dark();
            if dark != self.tokens.dark {
                self.tokens.dark = dark;
                kb_ui::apply(&ctx, &self.tokens);
                ctx.global_style_mut(|s| s.visuals.text_cursor.blink = false);
            }
        }
        // the one thing that wakes an idle window: the next look at the settings file
        ctx.request_repaint_after(POLL.saturating_sub(self.last_poll.elapsed()).max(Duration::from_millis(20)));

        let t = self.tokens;
        let p = t.palette();

        egui::Panel::left("nav").frame(Frame::new().fill(p.panel).inner_margin(Margin::same(10)).stroke(Stroke::new(1.0, p.border))).exact_size(170.0).resizable(false).show(ui, |ui| {
            let mut page = self.page;
            if nav(ui, &p, &t, &mut page) {
                self.page = page;
                if page == Page::Type {
                    self.typing.focus = true;
                }
            }
        });

        egui::CentralPanel::default().frame(Frame::new().fill(p.bg)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                Frame::new().inner_margin(Margin::symmetric(22, 14)).show(ui, |ui| match self.page {
                    Page::Type => self.type_ui(ui, &p),
                    Page::Settings => self.settings_ui(ui, &p),
                    Page::About => about_page(ui, &p, &t, env!("CARGO_PKG_VERSION")),
                });
            });
        });

        if self.confirm_forget {
            self.forget_dialog(&ctx, &p);
        }
    }
}

#[cfg(test)]
mod tests;
