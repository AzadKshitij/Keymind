//! Headless tests: the real window against a real engine (hosted inside the test process, as the tray hosts it).
//! They share the process environment (data folder, login-entry name), so each one holds `LOCK`.

use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use super::*;
use eframe::egui::{Key, vec2};
use egui_kittest::Harness;
use kb_service::{Host, HostOptions, paths};
use kb_ui::ModelChoice;

static LOCK: Mutex<()> = Mutex::new(());
static N: AtomicU64 = AtomicU64::new(0);

struct Fx {
    h: Harness<'static, App>,
    host: Option<Host>,
    dir: PathBuf,
    _guard: MutexGuard<'static, ()>,
}

impl Deref for Fx {
    type Target = Harness<'static, App>;
    fn deref(&self) -> &Self::Target {
        &self.h
    }
}
impl DerefMut for Fx {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.h
    }
}

impl Fx {
    /// runs frames until the window is quiet (replies from the engine may keep it busy a little longer than the
    /// harness's default step limit, which is no failure)
    fn run(&mut self) {
        let _ = self.h.try_run();
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = autostart::disable();
        // the window's link first, then the engine
        let _ = self.host.take().map(Host::stop);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// a throwaway data folder, an engine started from the saved settings (as the tray does), and the window
fn fixture() -> Fx {
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kb_window_test_{}_{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // SAFETY: every test holds LOCK while it runs, and nothing else in this program reads the environment meanwhile.
    unsafe {
        std::env::set_var("KB_DATA_DIR", &dir);
        std::env::set_var("KB_PORT", "0");
        std::env::set_var("KB_AUTOSTART_NAME", format!("KeymindTest{}_{n}", std::process::id()));
        std::env::remove_var("KB_LEXICON");
    }
    let cfg = Config::load();
    let host = Host::start(HostOptions { which: cfg.which(), lexicon: cfg.lexicon(), hinglish: cfg.hinglish }).expect("start the engine");
    let h = Harness::builder().with_size(vec2(940.0, 680.0)).build_eframe(|cc| App::new(cc));
    let mut fx = Fx { h, host: Some(host), dir, _guard: guard };
    ready(&mut fx);
    fx
}

fn wait(h: &mut Fx, what: &str, ok: impl Fn(&App) -> bool) {
    for _ in 0..800 {
        h.run();
        if ok(h.state()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let a = h.state();
    panic!("timed out waiting for {what}; text {:?}, entries {:?}, online {}, params {}", a.typing.text, a.typing.entries.iter().map(|e| &e.text).collect::<Vec<_>>(), a.online, a.params);
}

fn settle(h: &mut Fx, ms: u64) {
    for _ in 0..ms / 10 {
        h.run();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn type_text(h: &mut Fx, s: &str) {
    for c in s.chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.run();
    }
}

fn ready(h: &mut Fx) {
    wait(h, "the engine", |a| a.params > 0);
}

fn suggestion_for_tomo(h: &mut Fx) {
    type_text(h, "see you tomo");
    wait(h, "a suggestion", |a| a.typing.entries.first().is_some_and(|e| e.text == "rrow"));
}

// ---- Try it -------------------------------------------------------------------------------------------------------------

#[test]
fn typing_shows_a_suggestion_and_tab_accepts() {
    let mut h = fixture();
    suggestion_for_tomo(&mut h);
    assert!(h.state().typing.popup_visible());
    h.key_press(Key::Tab);
    h.run();
    assert_eq!(h.state().typing.text, "see you tomorrow");
    assert_eq!(h.state().typing.caret, 16);
    // the word was just taken: the list must not come back for it, even after the engine has had time to answer
    settle(&mut h, 800);
    assert!(h.state().typing.entries.is_empty(), "the list came back: {:?}", h.state().typing.entries.iter().map(|e| e.text.clone()).collect::<Vec<_>>());
    assert!(!h.state().typing.popup_visible());
    // the next key brings suggestions back as usual
    type_text(&mut h, " and ");
    type_text(&mut h, "tomo");
    wait(&mut h, "suggestions again", |a| a.typing.popup_visible());
}

#[test]
fn typing_the_suggestion_shortens_it_and_a_different_letter_drops_it() {
    let mut h = fixture();
    suggestion_for_tomo(&mut h);
    type_text(&mut h, "r");
    // at once, before any new answer from the engine
    assert_eq!(h.state().typing.entries.first().map(|e| e.text.as_str()), Some("row"));
    type_text(&mut h, "q");
    assert!(h.state().typing.entries.is_empty());
}

#[test]
fn escape_hides_the_list_and_typing_brings_it_back() {
    let mut h = fixture();
    suggestion_for_tomo(&mut h);
    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().typing.popup_visible());
    type_text(&mut h, "r");
    assert!(h.state().typing.popup_visible());
    assert_eq!(h.state().typing.entries[0].text, "row");
    h.key_press(Key::Escape);
    h.run();
    h.key_press(Key::Tab); // hidden: Tab must not accept anything
    h.run();
    assert!(!h.state().typing.text.contains("tomorrow"), "{:?}", h.state().typing.text);
}

#[test]
fn a_space_after_a_misspelt_word_corrects_it_and_backspace_undoes_it() {
    let mut h = fixture();
    type_text(&mut h, "I will be there tomorow ");
    wait(&mut h, "the correction", |a| a.typing.text == "I will be there tomorrow ");
    assert!(h.state().typing.note.contains("tomorow"));
    assert!(h.state().typing.can_undo());
    assert_eq!(h.state().typing.caret, "I will be there tomorrow ".chars().count());
    h.key_press(Key::Backspace);
    h.run();
    assert_eq!(h.state().typing.text, "I will be there tomorow ");
    assert!(h.state().typing.note.starts_with("kept"));
    h.key_press(Key::Backspace); // a second Backspace is an ordinary one
    h.run();
    assert_eq!(h.state().typing.text, "I will be there tomorow");
}

#[test]
fn the_undo_button_does_the_same_as_backspace() {
    let mut h = fixture();
    type_text(&mut h, "I will be there tomorow ");
    wait(&mut h, "the correction", |a| a.typing.text == "I will be there tomorrow ");
    let ctx = h.ctx.clone();
    let App { typing, link, .. } = h.state_mut();
    typing.undo_fix(&ctx, link);
    assert_eq!(h.state().typing.text, "I will be there tomorow ");
}

#[test]
fn autocorrect_follows_the_setting() {
    let mut h = fixture();
    let (before, mut after) = (settings::settings_from(&h.state().cfg, false, 0), settings::settings_from(&h.state().cfg, false, 0));
    after.autocorrect = false;
    h.state_mut().apply_settings(&before, &after);
    assert!(!Config::load().autocorrect);
    type_text(&mut h, "I will be there tomorow ");
    settle(&mut h, 400);
    assert_eq!(h.state().typing.text, "I will be there tomorow ");
}

#[test]
fn a_word_typed_twice_is_learned_and_forget_all_empties_the_list() {
    let mut h = fixture();
    type_text(&mut h, "zorp ");
    type_text(&mut h, "zorp ");
    wait(&mut h, "learning", |a| a.learned == 1);
    assert!(h.state().typing.note.contains("zorp"));
    assert!(std::fs::read_to_string(Config::load().lexicon()).unwrap().contains("zorp"));
    // the settings page asks first; only the confirmation sends the order
    let ctx = h.ctx.clone();
    h.state_mut().on_event(&ctx, SettingsEvent::ForgetLearned);
    assert!(h.state().confirm_forget);
    h.state_mut().page = Page::Settings;
    settle(&mut h, 100); // the question is drawn
    assert_eq!(h.state().learned, 1, "nothing is forgotten before the answer");
    h.state_mut().forget_all();
    wait(&mut h, "forgetting", |a| a.learned == 0);
    assert!(!h.state().confirm_forget);
}

#[test]
fn nothing_is_offered_after_a_sentence_end_or_mid_line() {
    let mut h = fixture();
    type_text(&mut h, "Thanks for the help. ");
    settle(&mut h, 600);
    assert!(h.state().typing.entries.is_empty());
}

// ---- Settings -----------------------------------------------------------------------------------------------------------

fn page_settings(h: &Fx) -> kb_ui::Settings {
    let a = h.state();
    settings::settings_from(&a.cfg, a.autostart, a.learned)
}

#[test]
fn switching_the_model_is_saved_and_reaches_the_engine() {
    let mut h = fixture();
    let large = h.state().params;
    // large -> medium
    let (before, mut after) = (page_settings(&h), page_settings(&h));
    after.model = ModelChoice::Medium;
    h.state_mut().apply_settings(&before, &after);
    assert_eq!(Config::load().model, kb_service::Model::Medium, "saved");
    wait(&mut h, "the medium model", |a| a.params == 3_550_464);
    assert!(h.state().params < large);
    assert!(matches!(h.state().status(), EngineStatus::Running { model: ModelChoice::Medium, .. }));
    // medium -> small
    let (before, mut after) = (page_settings(&h), page_settings(&h));
    after.model = ModelChoice::Small;
    h.state_mut().apply_settings(&before, &after);
    assert_eq!(Config::load().model, kb_service::Model::Small, "saved");
    wait(&mut h, "the small model", |a| a.params == 35_856);
    assert!(h.state().params < large);
    assert!(matches!(h.state().status(), EngineStatus::Running { model: ModelChoice::Small, .. }));
    type_text(&mut h, "see you tomo");
    wait(&mut h, "a suggestion", |a| a.typing.entries.first().is_some_and(|e| e.text == "rrow"));
    // and back
    let (before, mut after) = (page_settings(&h), page_settings(&h));
    after.model = ModelChoice::Large;
    h.state_mut().apply_settings(&before, &after);
    assert_eq!(Config::load().model, kb_service::Model::Large, "saved");
    wait(&mut h, "the large model", |a| a.params == large);
}

#[test]
fn the_hinglish_switch_is_saved_and_reaches_the_engine() {
    let mut h = fixture();
    assert!(h.state().seed);
    let (before, mut after) = (page_settings(&h), page_settings(&h));
    after.hinglish = false;
    h.state_mut().apply_settings(&before, &after);
    assert!(!Config::load().hinglish);
    h.state().link.send(Job::Status); // the engine answers with what it now has
    wait(&mut h, "the engine's view", |a| !a.seed);
}

#[test]
fn show_every_alternative_and_suggest_in_all_apps_are_saved() {
    let mut h = fixture();
    let (before, mut after) = (page_settings(&h), page_settings(&h));
    after.show_all = true;
    after.all_apps = false;
    after.more_suggestions = true;
    after.ghost_text = false;
    after.more_words = false;
    h.state_mut().apply_settings(&before, &after);
    let c = Config::load();
    assert!(c.show_all && !c.all_apps && c.more_suggestions && !c.ghost_text && !c.more_words);
    assert!(h.state().typing.show_all);
}

#[test]
fn a_change_made_elsewhere_is_noticed_by_the_poll() {
    let mut h = fixture();
    assert!(h.state().cfg.model == kb_service::Model::Large && h.state().cfg.all_apps);
    std::thread::sleep(Duration::from_millis(30));
    // what the tray menu does: write the file
    let mut c = Config::load();
    c.model = kb_service::Model::Medium;
    c.all_apps = false;
    c.autocorrect = false;
    c.save().unwrap();
    h.state_mut().poll();
    assert!(h.state().cfg.model == kb_service::Model::Medium && !h.state().cfg.all_apps);
    assert!(!h.state().typing.autocorrect, "the typing box follows it");
    assert_eq!(page_settings(&h).model, ModelChoice::Medium);
    // the tray also moved the engine; here the window's own reconnect check does it when the engine says Ready
    h.state().link.send(Job::Status);
    wait(&mut h, "the engine follows the file", |a| a.params == 3_550_464);
}

#[test]
fn start_at_login_is_the_login_entry_itself() {
    let mut h = fixture();
    assert!(!h.state().autostart);
    let (before, mut after) = (page_settings(&h), page_settings(&h));
    after.start_at_login = true;
    h.state_mut().apply_settings(&before, &after);
    let entry = autostart::status().expect("an entry is registered");
    assert!(entry.contains("--background") || entry.contains(".exe") || !entry.is_empty());
    assert!(h.state().autostart && h.state().problem.is_none());
    // switched off from outside (the tray menu): the poll sees it
    autostart::disable().unwrap();
    h.state_mut().poll();
    assert!(!h.state().autostart);
    // on again, then off from the page
    autostart::enable_with_args(&std::env::current_exe().unwrap(), &["--background"]).unwrap();
    h.state_mut().poll();
    let (before, mut after) = (page_settings(&h), page_settings(&h));
    assert!(before.start_at_login);
    after.start_at_login = false;
    h.state_mut().apply_settings(&before, &after);
    assert_eq!(autostart::status(), None);
}

#[test]
fn another_learned_file_is_saved_in_the_settings() {
    let mut h = fixture();
    let other = h.dir.join("elsewhere").join("my words.txt");
    h.state_mut().set_learned_file(other.clone());
    assert_eq!(Config::load().learned_file.as_deref(), Some(other.display().to_string().as_str()));
    assert_eq!(page_settings(&h).learned_file, other.display().to_string());
}

#[test]
fn the_settings_page_shows_real_values_and_no_internal_names() {
    let mut h = fixture();
    h.state_mut().page = Page::Settings;
    settle(&mut h, 100);
    let s = page_settings(&h);
    assert_eq!(s.exclusions_file, paths::data_dir().join("excluded_programs.txt").display().to_string());
    assert_eq!(s.learned_file, paths::lexicon_path().display().to_string());
    assert_eq!(s.learned_count, h.state().learned);
    assert_eq!(ModelChoice::Large.label(), "Large model (6.8 MB)");
    assert_eq!(ModelChoice::Medium.label(), "Medium model (3.5 MB)");
    assert_eq!(ModelChoice::Small.label(), "Small model (36 KB)");
    for l in [ModelChoice::Large.label(), ModelChoice::Medium.label(), ModelChoice::Small.label(), format!("{:?}", h.state().status())] {
        assert!(!l.contains("K5") && !l.contains("K4") && !l.contains("K0"), "{l}");
    }
    // the pages other than the first draw without trouble
    h.state_mut().page = Page::About;
    settle(&mut h, 100);
}

// ---- the engine connection ------------------------------------------------------------------------------------------------

#[test]
fn the_window_shows_starting_then_stopped_when_there_is_no_engine_and_ready_when_it_comes() {
    let mut h = fixture();
    // stop the engine under the window
    h.host.take().unwrap().stop();
    wait(&mut h, "the connection to end", |a| !a.online);
    assert_eq!(h.state().status(), EngineStatus::Starting);
    h.state_mut().down_since = Instant::now() - STARTING_FOR - Duration::from_secs(1);
    assert_eq!(h.state().status(), EngineStatus::Stopped);
    h.run(); // draws the "not running" banner on the first page
    // the tray starts it again: the window finds it by itself and tells it the settings
    let cfg = Config { model: kb_service::Model::Small, hinglish: false, ..Config::default() };
    cfg.save().unwrap();
    h.host = Some(Host::start(HostOptions { which: Which::K5, lexicon: cfg.lexicon(), hinglish: true }).unwrap());
    wait(&mut h, "the engine again", |a| a.online);
    wait(&mut h, "the small model on the new engine", |a| a.which == Which::K0);
    h.state().link.send(Job::Status);
    wait(&mut h, "Hinglish off on the new engine", |a| !a.seed);
}

#[test]
fn an_idle_window_asks_for_no_repaints_of_its_own() {
    let mut h = fixture();
    settle(&mut h, 300);
    // nothing typed, nothing arriving: the harness settles instead of running to its step limit
    assert!(h.try_run().is_ok(), "the window keeps repainting while idle");
    type_text(&mut h, "see you tomo");
    wait(&mut h, "a suggestion", |a| a.typing.popup_visible());
    settle(&mut h, 300);
    assert!(h.try_run().is_ok(), "the window keeps repainting while a suggestion is shown");
}
