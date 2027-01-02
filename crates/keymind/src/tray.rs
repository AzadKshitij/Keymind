//! The tray process: the one that stays. It holds the engine (inside this process), the system-wide module (when
//! "Suggest in all apps" is on) and the tray icon. The window is another process of this same program, started
//! when the icon is clicked; it changes `settings.json` and this process follows.
//!
//! Left click on the icon opens the window; right click shows the menu. Quit stops the window, the system-wide module
//! and the engine, and ends the process: nothing is left running.

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kb_service::{Config, Host, HostOptions, Job, Link, Model, RemoteOptions, Reply, Which, autostart};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use winit::application::ApplicationHandler;
use winit::event::StartCause;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use crate::model::{Change, State, changes};
use crate::os;

/// how long Quit waits for the system-wide module to finish its threads before leaving anyway
const QUIT_PATIENCE: Duration = Duration::from_millis(500);

/// what a menu choice (or the self test) asks for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Model(Model),
    Hinglish(bool),
    AllApps(bool),
    Login(bool),
    OpenWindow,
    /// open the learned-words file in the user's editor
    OpenLearned,
    /// check GitHub releases for a newer version and offer to install it
    CheckUpdate,
    /// look at the settings file now (the tray does it by itself every moment while the window is open)
    Poll,
    Quit,
}

enum Ev {
    Menu(MenuEvent),
    Tray(TrayIconEvent),
    /// the engine said something
    Engine,
    /// another start of the program asked for the window
    Open,
    /// `keymind --quit` was run
    Quit,
    Do(Act),
    Finish,
}

struct Items {
    status: MenuItem,
    open: MenuItem,
    learned: MenuItem,
    update: MenuItem,
    large: CheckMenuItem,
    medium: CheckMenuItem,
    small: CheckMenuItem,
    hinglish: CheckMenuItem,
    all_apps: CheckMenuItem,
    login: CheckMenuItem,
    quit: MenuItem,
}

/// the facts the self test reads from outside the event loop
#[derive(Default)]
struct Shown {
    status: Mutex<String>,
    all_apps_running: AtomicBool,
}

struct App {
    cfg: Config,
    stamp: Option<std::time::SystemTime>,
    state: State,
    host: Option<Host>,
    link: Link,
    sys: Option<kb_sys::SystemWide>,
    sys_error: Option<String>,
    items: Option<Items>,
    ids: Vec<(MenuId, Act)>,
    tray: Option<TrayIcon>,
    login_on: bool,
    was_online: Option<bool>,
    /// the system theme the menu was last set to follow
    menu_dark: Option<bool>,
    /// the window was asked for and has not closed yet: look at the settings file every moment
    watching: bool,
    saw_window: bool,
    asked_at: Instant,
    shown: Arc<Shown>,
    proxy: EventLoopProxy<Ev>,
    selftest: bool,
    code: Arc<AtomicI32>,
    quitting: bool,
}

fn icon(online: bool) -> Icon {
    let (rgba, w, h) = kb_ui::tray_icon_rgba(online);
    Icon::from_rgba(rgba, w, h).expect("the icon is a valid picture")
}

fn start_host(cfg: &Config) -> Result<Host, String> {
    Host::start(HostOptions { which: cfg.which(), lexicon: cfg.lexicon(), hinglish: cfg.hinglish }).map_err(|e| e.to_string())
}

fn start_window_process() -> std::io::Result<()> {
    let mut c = Command::new(std::env::current_exe()?);
    c.arg("--window").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.spawn().map(|_| ())
}

impl App {
    fn build(&mut self) {
        let item = |t: &str, ok: bool| MenuItem::new(t, ok, None);
        let check = |t: &str, ok: bool, on: bool| CheckMenuItem::new(t, ok, on, None);
        let items = Items {
            status: item("Starting...", false),
            open: item("Open Keymind", true),
            learned: item("Open learned words", true),
            update: item("Check for updates...", true),
            large: check("Large model 6.8 MB", true, true),
            medium: check("Medium model 3.5 MB", true, false),
            small: check("Small model 36 KB", true, false),
            hinglish: check("Hinglish words", true, true),
            all_apps: check("Suggest in all apps", cfg!(windows), false),
            login: check("Start at login", true, false),
            quit: item("Quit", true),
        };
        let menu = Menu::new();
        let sep = PredefinedMenuItem::separator;
        menu.append_items(&[
            &items.status,
            &sep(),
            &items.open,
            &items.learned,
            &items.update,
            &sep(),
            &items.large,
            &items.medium,
            &items.small,
            &items.hinglish,
            &items.all_apps,
            &items.login,
            &sep(),
            &items.quit,
        ])
        .expect("build the menu");
        self.ids = vec![
            (items.open.id().clone(), Act::OpenWindow),
            (items.learned.id().clone(), Act::OpenLearned),
            (items.update.id().clone(), Act::CheckUpdate),
            (items.large.id().clone(), Act::Model(Model::Large)),
            (items.medium.id().clone(), Act::Model(Model::Medium)),
            (items.small.id().clone(), Act::Model(Model::Small)),
            (items.hinglish.id().clone(), Act::Hinglish(!self.cfg.hinglish)),
            (items.all_apps.id().clone(), Act::AllApps(!self.cfg.all_apps)),
            (items.login.id().clone(), Act::Login(!self.login_on)),
            (items.quit.id().clone(), Act::Quit),
        ];
        self.items = Some(items);
        self.login_on = autostart::status().is_some();
        self.tray = Some(
            TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_tooltip("Keymind")
                .with_icon(icon(false))
                .build()
                .expect("create the tray icon"),
        );
        self.refresh();
    }

    /// make the menu say what the state says
    fn refresh(&mut self) {
        let mut line = self.state.status_line();
        if let Some(e) = &self.sys_error {
            line = format!("{line} - all apps: {e}");
        }
        if let Some(i) = &self.items {
            i.status.set_text(&line);
            i.large.set_checked(self.cfg.model == Model::Large);
            i.medium.set_checked(self.cfg.model == Model::Medium);
            i.small.set_checked(self.cfg.model == Model::Small);
            i.hinglish.set_checked(self.cfg.hinglish);
            i.all_apps.set_checked(self.sys.is_some());
            i.login.set_checked(self.login_on);
        }
        // the toggles say what they will do next
        for (id, act) in self.ids.iter_mut() {
            if let Some(i) = &self.items {
                if id == i.hinglish.id() {
                    *act = Act::Hinglish(!self.cfg.hinglish);
                } else if id == i.all_apps.id() {
                    *act = Act::AllApps(self.sys.is_none());
                } else if id == i.login.id() {
                    *act = Act::Login(!self.login_on);
                }
            }
        }
        if let Some(t) = &self.tray {
            let _ = t.set_tooltip(Some(self.state.tooltip()));
            if self.was_online != Some(self.state.online) {
                let _ = t.set_icon(Some(icon(self.state.online)));
            }
        }
        self.was_online = Some(self.state.online);
        if let Ok(mut s) = self.shown.status.lock() {
            *s = line;
        }
        self.shown.all_apps_running.store(self.sys.is_some(), Ordering::Relaxed);
    }

    fn drain(&mut self) {
        let mut changed = false;
        while let Ok(r) = self.link.try_recv() {
            changed |= self.state.apply(&r);
        }
        if changed {
            self.refresh();
        }
    }

    // ---- the settings file ---------------------------------------------------------------------------------------

    fn save(&mut self) {
        if let Err(e) = self.cfg.save() {
            eprintln!("keymind: could not save the settings: {e}");
        }
        self.stamp = Config::stamp();
    }

    /// run the system-wide module when the settings want it and stop it when they do not
    fn sync_all_apps(&mut self) {
        self.sys_error = None;
        if self.cfg.all_apps && self.sys.is_none() {
            match kb_sys::SystemWide::start(kb_sys::Options { autocorrect: self.cfg.autocorrect, more_suggestions: self.cfg.more_suggestions, ghost_text: self.cfg.ghost_text, more_words: self.cfg.more_words, embedded: false }) {
                Ok(s) => self.sys = Some(s),
                Err(e) => self.sys_error = Some(e),
            }
        } else if !self.cfg.all_apps {
            if let Some(s) = self.sys.take() {
                s.stop();
            }
        }
    }

    /// the engine again, on the word list now chosen
    fn restart_host(&mut self) {
        self.state.online = false;
        if let Some(h) = self.host.take() {
            h.stop();
        }
        match start_host(&self.cfg) {
            Ok(h) => {
                self.host = Some(h);
                self.state.failed = None;
            }
            Err(e) => self.state.failed = Some(e),
        }
    }

    /// follow a settings file that someone else (the window) changed
    fn apply(&mut self, new: Config) {
        for c in changes(&self.cfg, &new) {
            match c {
                Change::Model(w) => self.link.send(Job::Switch(w)),
                Change::Hinglish(on) => self.link.send(Job::SeedOn(on)),
                Change::Autocorrect(on) => {
                    if let Some(s) = &self.sys {
                        s.set_autocorrect(on);
                    }
                }
                Change::MoreSuggestions(on) => {
                    if let Some(s) = &self.sys {
                        s.set_more_suggestions(on);
                    }
                }
                Change::GhostText(on) => {
                    if let Some(s) = &self.sys {
                        s.set_ghost_text(on);
                    }
                }
                Change::MoreWords(on) => {
                    if let Some(s) = &self.sys {
                        s.set_more_words(on);
                    }
                }
                Change::AllApps(_) | Change::LearnedFile => {}
            }
        }
        let all_apps_changed = self.cfg.all_apps != new.all_apps;
        let file_changed = self.cfg.lexicon() != new.lexicon();
        self.cfg = new;
        if file_changed {
            self.restart_host();
        }
        if all_apps_changed {
            self.sync_all_apps();
        }
        self.refresh();
    }

    fn poll(&mut self) {
        let stamp = Config::stamp();
        if stamp != self.stamp {
            self.stamp = stamp;
            let new = Config::load();
            self.apply(new);
        }
        let login = autostart::status().is_some();
        if login != self.login_on {
            self.login_on = login;
            self.refresh();
        }
    }

    // ---- the window ----------------------------------------------------------------------------------------------

    fn open_window(&mut self) {
        if let Some(pid) = os::window_pid() {
            os::show_window_of(pid);
        } else if let Err(e) = start_window_process() {
            eprintln!("keymind: could not open the window: {e}");
            return;
        }
        self.watching = true;
        self.saw_window = false;
        self.asked_at = Instant::now();
    }

    /// while the window is open, notice its changes; when it is gone, take the last ones and stop looking
    fn watch(&mut self, el: &ActiveEventLoop) {
        if !self.watching {
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        self.poll();
        if os::window_pid().is_some() {
            self.saw_window = true;
        } else if self.saw_window || self.asked_at.elapsed() > Duration::from_secs(30) {
            self.poll();
            self.watching = false;
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        el.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(600)));
    }

    // ---- what the menu does --------------------------------------------------------------------------------------

    fn run(&mut self, a: Act, el: &ActiveEventLoop) {
        match a {
            Act::Model(model) => {
                self.cfg.model = model;
                self.save();
                self.link.send(Job::Switch(model.which()));
            }
            Act::Hinglish(on) => {
                self.cfg.hinglish = on;
                self.save();
                self.link.send(Job::SeedOn(on));
            }
            Act::AllApps(on) => {
                self.cfg.all_apps = on;
                self.save();
                self.sync_all_apps();
            }
            Act::Login(on) => {
                let r = match std::env::current_exe() {
                    Ok(exe) if on => autostart::enable_with_args(&exe, &["--background"]),
                    Ok(_) => autostart::disable(),
                    Err(e) => Err(e),
                };
                if let Err(e) = r {
                    eprintln!("keymind: start at login: {e}");
                }
                self.login_on = autostart::status().is_some();
            }
            Act::OpenWindow => self.open_window(),
            Act::OpenLearned => {
                let path = self.cfg.lexicon();
                if let Err(e) = kb_service::open::ensure_file(&path, "").and_then(|()| kb_service::open::open_path(&path)) {
                    eprintln!("keymind: could not open {}: {e}", path.display());
                }
            }
            Act::CheckUpdate => crate::update::tray_check(),
            Act::Poll => self.poll(),
            Act::Quit => {
                self.shutdown();
                el.exit();
                return;
            }
        }
        self.refresh();
    }

    /// everything we started, ended: the window, the system-wide hooks, the engine and its listener
    fn shutdown(&mut self) {
        if self.quitting {
            return;
        }
        self.quitting = true;
        // the icon goes first, so the user sees the program leave at once whatever the rest takes
        self.tray = None;
        if let Some(pid) = os::window_pid() {
            os::terminate(pid);
            os::remove_window_pid();
        }
        // Stopping the system-wide module waits for its threads, and one of them can be inside a question to a program
        // that does not answer. The hooks are removed first thing, so the wait is only for tidiness: give it a moment,
        // then leave anyway (the process ending takes the threads with it).
        if let Some(s) = self.sys.take() {
            let (done, wait) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                s.stop();
                let _ = done.send(());
            });
            let _ = wait.recv_timeout(QUIT_PATIENCE);
        }
        if let Some(h) = self.host.take() {
            h.stop();
        }
    }
}

impl ApplicationHandler<Ev> for App {
    fn new_events(&mut self, _el: &ActiveEventLoop, cause: StartCause) {
        // the tray icon is made once the loop is running (required on macOS)
        if cause == StartCause::Init && self.tray.is_none() {
            self.build();
            if self.selftest {
                let (proxy, shown, code) = (self.proxy.clone(), self.shown.clone(), self.code.clone());
                std::thread::spawn(move || {
                    let r = selftest(&proxy, &shown);
                    match &r {
                        Ok(()) => println!("keymind selftest: all steps passed"),
                        Err(e) => println!("keymind selftest FAILED: {e}"),
                    }
                    code.store(if r.is_ok() { 0 } else { 1 }, Ordering::Relaxed);
                    let _ = proxy.send_event(Ev::Finish);
                });
            }
        }
    }

    fn resumed(&mut self, _el: &ActiveEventLoop) {}

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.watch(el);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, ev: Ev) {
        match ev {
            Ev::Engine => self.drain(),
            Ev::Menu(e) => {
                if let Some(a) = self.ids.iter().find(|(m, _)| *m == e.id).map(|(_, a)| *a) {
                    self.run(a, el);
                }
            }
            Ev::Tray(TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }) => self.run(Act::OpenWindow, el),
            Ev::Tray(TrayIconEvent::Enter { .. } | TrayIconEvent::Move { .. }) => {
                // the pointer is on the icon, so the menu may be next: make it the system's theme if that changed
                let dark = kb_service::theme::system_dark();
                if self.menu_dark != Some(dark) {
                    self.menu_dark = Some(dark);
                    os::follow_system_menu_theme();
                }
            }
            Ev::Tray(_) => {}
            Ev::Open => self.run(Act::OpenWindow, el),
            Ev::Quit => self.run(Act::Quit, el),
            Ev::Do(a) => self.run(a, el),
            Ev::Finish => {
                self.shutdown();
                el.exit();
            }
        }
    }

    fn window_event(&mut self, _el: &ActiveEventLoop, _id: WindowId, _event: winit::event::WindowEvent) {}
}

impl Drop for App {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ---- the self test: the menu's effects, without a mouse -----------------------------------------------------------------

fn wait_until(what: &str, secs: u64, mut ok: impl FnMut() -> bool) -> Result<(), String> {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("timed out waiting for {what}"))
}

/// what the engine says right now, asked by a second client of our own
fn ask_engine(obs: &Link) -> Option<(Which, bool)> {
    obs.send(Job::Status);
    match obs.recv_timeout(Duration::from_millis(500)) {
        Some(Reply::Ready { which, seed, .. }) => Some((which, seed)),
        _ => None,
    }
}

fn selftest(proxy: &EventLoopProxy<Ev>, shown: &Arc<Shown>) -> Result<(), String> {
    let click = |a: Act| proxy.send_event(Ev::Do(a)).map_err(|_| "the tray loop is gone".to_string());
    let says = |t: &str| shown.status.lock().map(|s| s.contains(t)).unwrap_or(false);
    let observer = Link::remote(Arc::new(|| {}), RemoteOptions { start_if_missing: false, daemon_path: None });
    let login_before = autostart::status().is_some();

    wait_until("the engine to come up", 30, || says("Ready"))?;
    wait_until("the menu to show the large model", 5, || says("Large model"))?;
    println!("  engine up, menu says: {}", shown.status.lock().map(|s| s.clone()).unwrap_or_default());

    click(Act::Model(Model::Medium))?;
    wait_until("the medium model", 15, || ask_engine(&observer).is_some_and(|(w, _)| w == Which::K4))?;
    wait_until("the menu to show the medium model", 5, || says("Medium model"))?;
    println!("  switched to the medium model, menu follows");
    click(Act::Model(Model::Small))?;
    wait_until("the small model", 15, || ask_engine(&observer).is_some_and(|(w, _)| w == Which::K0))?;
    wait_until("the menu to show the small model", 5, || says("Small model"))?;
    println!("  switched to the small model, menu follows");
    click(Act::Model(Model::Large))?;
    wait_until("the large model again", 15, || ask_engine(&observer).is_some_and(|(w, _)| w == Which::K5))?;

    click(Act::Hinglish(false))?;
    wait_until("Hinglish words off", 10, || ask_engine(&observer).is_some_and(|(_, seed)| !seed))?;
    click(Act::Hinglish(true))?;
    wait_until("Hinglish words on", 10, || ask_engine(&observer).is_some_and(|(_, seed)| seed))?;
    println!("  Hinglish words toggled both ways");

    // the window changes the settings file; the tray follows it
    let mut cfg = Config::load();
    cfg.model = Model::Small;
    cfg.save().map_err(|e| e.to_string())?;
    click(Act::Poll)?;
    wait_until("the settings file's small model to reach the engine", 15, || ask_engine(&observer).is_some_and(|(w, _)| w == Which::K0))?;
    cfg.model = Model::Medium;
    cfg.save().map_err(|e| e.to_string())?;
    click(Act::Poll)?;
    wait_until("the settings file's medium model to reach the engine", 15, || ask_engine(&observer).is_some_and(|(w, _)| w == Which::K4))?;
    cfg.model = Model::Large;
    cfg.save().map_err(|e| e.to_string())?;
    click(Act::Poll)?;
    wait_until("the settings file's large model to reach the engine", 15, || ask_engine(&observer).is_some_and(|(w, _)| w == Which::K5))?;
    println!("  a change of the settings file by another process reached the engine");

    // another learned-words file: the engine starts again on it and the clients find it
    let words = std::env::temp_dir().join(format!("kb_selftest_words_{}.txt", std::process::id()));
    cfg.learned_file = Some(words.to_string_lossy().into_owned());
    cfg.save().map_err(|e| e.to_string())?;
    click(Act::Poll)?;
    std::thread::sleep(Duration::from_millis(500));
    wait_until("the engine on the other word file", 30, || ask_engine(&observer).is_some())?;
    cfg.learned_file = None;
    cfg.save().map_err(|e| e.to_string())?;
    click(Act::Poll)?;
    std::thread::sleep(Duration::from_millis(500));
    wait_until("the engine on the usual word file", 30, || ask_engine(&observer).is_some())?;
    let _ = std::fs::remove_file(&words);
    println!("  the engine followed a change of the learned-words file");

    click(Act::Login(true))?;
    wait_until("start at login on", 10, || autostart::status().is_some())?;
    click(Act::Login(false))?;
    wait_until("start at login off", 10, || autostart::status().is_none())?;
    if login_before {
        click(Act::Login(true))?; // leave it as the user had it
        wait_until("start at login back on", 10, || autostart::status().is_some())?;
    }
    println!("  start at login toggled both ways");

    if cfg!(windows) {
        click(Act::AllApps(false))?;
        wait_until("suggestions in all apps to stop", 10, || !shown.all_apps_running.load(Ordering::Relaxed))?;
        click(Act::AllApps(true))?;
        wait_until("suggestions in all apps to start", 10, || shown.all_apps_running.load(Ordering::Relaxed))?;
        click(Act::AllApps(false))?;
        wait_until("suggestions in all apps to stop again", 10, || !shown.all_apps_running.load(Ordering::Relaxed))?;
        click(Act::AllApps(true))?;
        wait_until("suggestions in all apps to start again", 10, || shown.all_apps_running.load(Ordering::Relaxed))?;
        println!("  suggestions in all apps stopped and started twice");
    }

    // the window: a real one, opened as a process of this same program, then ended by quitting
    click(Act::OpenWindow)?;
    wait_until("the window to open", 40, || os::window_pid().is_some())?;
    let pid = os::window_pid().ok_or("no window")?;
    println!("  the window opened as process {pid}");
    std::thread::sleep(Duration::from_secs(2));
    if os::window_pid() != Some(pid) {
        return Err("the window did not stay open".into());
    }
    Ok(())
}

pub fn run(background: bool, selftest: bool) -> i32 {
    if !os::first_instance("tray") {
        // one tray is enough: a second start only asks it for the window (unless it is the start with Windows)
        if !background && !selftest {
            os::signal(&os::open_event());
        }
        return 0;
    }
    os::follow_system_menu_theme(); // before any menu exists, so the first one is already right
    let event_loop = EventLoop::<Ev>::with_user_event().build().expect("event loop");
    let proxy = event_loop.create_proxy();
    let p = proxy.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |e| {
        let _ = p.send_event(Ev::Menu(e));
    })));
    let p = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |e| {
        let _ = p.send_event(Ev::Tray(e));
    }));
    let p = proxy.clone();
    let wake: kb_service::Wake = Arc::new(move || {
        let _ = p.send_event(Ev::Engine);
    });
    let p = proxy.clone();
    os::listen(&[os::open_event(), os::quit_event()], move |i| {
        let _ = p.send_event(if i == 0 { Ev::Open } else { Ev::Quit });
    });

    let cfg = Config::load();
    let (host, failed) = match start_host(&cfg) {
        Ok(h) => (Some(h), None),
        Err(e) => (None, Some(e)),
    };
    let link = Link::remote(wake, RemoteOptions { start_if_missing: false, daemon_path: None });
    let code = Arc::new(AtomicI32::new(0));
    let mut state = State::new();
    state.failed = failed;
    let mut app = App {
        stamp: Config::stamp(),
        cfg,
        state,
        host,
        link,
        sys: None,
        sys_error: None,
        items: None,
        ids: Vec::new(),
        tray: None,
        login_on: false,
        was_online: None,
        menu_dark: None,
        watching: false,
        saw_window: false,
        asked_at: Instant::now(),
        shown: Arc::new(Shown::default()),
        proxy,
        selftest,
        code: code.clone(),
        quitting: false,
    };
    app.sync_all_apps();
    event_loop.run_app(&mut app).expect("run");
    drop(app); // ends whatever is left and takes the icon out of the tray
    code.load(Ordering::Relaxed)
}
