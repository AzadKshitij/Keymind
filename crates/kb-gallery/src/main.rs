//! TEST ONLY. A storybook for the app's interface: every component, drawn with fixed example data, so it can be looked
//! at (and tweaked with the controls on top) without running the app. It is not part of the app.
//!
//!     cargo run --release -p kb-gallery                    # look at it
//!     cargo run --release -p kb-gallery -- --shots <dir>   # save a picture of every story, light and dark
//!     cargo run --release -p kb-gallery -- --icons <dir>   # write the app icon as PNGs (16..512) and icon.ico
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, ColorImage, CornerRadius, Frame, Margin, Rect, Stroke, Ui, UiBuilder, pos2, vec2};
use kb_ui::pages::{about_page, nav, settings_page, type_page_still, window_frame};
use kb_ui::widgets::*;
use kb_ui::{EngineStatus, Entry, ModelChoice, Page, Palette, Settings, Tokens};

struct Story {
    name: &'static str,
    about: &'static str,
    draw: fn(&mut Gallery, &mut Ui, &Palette),
}

const STORIES: &[Story] = &[
    Story { name: "Whole window", about: "The app window: navigation on the left, one page on the right. Click through the pages.", draw: whole_window },
    Story { name: "Colours and type", about: "The palette and text sizes everything is made from.", draw: foundations },
    Story { name: "Buttons and switches", about: "Buttons, switches, tick boxes, chips, key caps, engine status.", draw: controls },
    Story { name: "Typing box", about: "Where you try Keymind: your text, the dimmed suggestion right after it, the caret.", draw: typing_box },
    Story { name: "Suggestion list", about: "The ranked completions under the caret, with the chance of each.", draw: list },
    Story { name: "Notes and banners", about: "Messages under the typing box: an autocorrect you can undo, engine problems.", draw: banners },
    Story { name: "Box in other programs", about: "What 'Suggest in all apps' draws next to the caret in any program, shown above the caret.", draw: other_programs },
    Story { name: "Model picker", about: "The three models, named by size.", draw: models },
    Story { name: "Learned words", about: "The learned-words file: where it is, open it, choose another, forget.", draw: learned },
    Story { name: "Settings page", about: "Every setting in one place.", draw: settings },
    Story { name: "App icon", about: "One icon for everything: the program file, the window, the taskbar and the tray. A white Tab arrow running into a red-pink bar; grey when the engine is not ready.", draw: icon_story },
    Story { name: "Tray", about: "The tray icon (engine up / stopped) and its right-click menu. Left click opens the window.", draw: tray },
    Story { name: "Try it page", about: "The typing page as a picture, with a suggestion open.", draw: try_page },
    Story { name: "About page", about: "The about page.", draw: about },
];

struct Shots {
    dir: PathBuf,
    queue: Vec<(usize, bool)>,
    frames: u32,
    waiting: Option<Arc<Mutex<Option<Arc<ColorImage>>>>>,
}

struct Gallery {
    tokens: Tokens,
    story: usize,
    settings: Settings,
    page: Page,
    on: bool,
    check: bool,
    model: ModelChoice,
    log: Vec<String>,
    shots: Option<Shots>,
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if let Some(dir) = args.iter().position(|a| a == "--icons").and_then(|i| args.get(i + 1)) {
        export_icons(&PathBuf::from(dir));
        return Ok(());
    }
    let shots = args.iter().position(|a| a == "--shots").and_then(|i| args.get(i + 1)).map(|d| {
        let dir = PathBuf::from(d);
        let _ = std::fs::create_dir_all(&dir);
        let mut queue = Vec::new();
        for s in 0..STORIES.len() {
            queue.push((s, false));
            queue.push((s, true));
        }
        Shots { dir, queue, frames: 0, waiting: None }
    });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1180.0, 820.0]).with_title("Keymind - component gallery (test only)").with_icon(std::sync::Arc::new(kb_ui::widgets::app_icon_data(64))),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Keymind gallery",
        options,
        Box::new(move |cc| {
            kb_ui::setup_fonts(&cc.egui_ctx);
            Ok(Box::new(Gallery { tokens: Tokens::default(), story: 0, settings: Settings::default(), page: Page::Type, on: true, check: true, model: ModelChoice::Large, log: Vec::new(), shots }))
        }),
    )
}

/// the app icon as `icon-<size>.png` files and one `icon.ico` (PNG frames, which Windows has read since Vista)
fn export_icons(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    let png_bytes = |size: u32| -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, size, size);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("png header");
        w.write_image_data(&kb_ui::app_icon_rgba(size, true)).expect("png data");
        w.finish().expect("png end");
        out
    };
    for size in [16u32, 24, 32, 48, 64, 128, 256, 512] {
        let _ = std::fs::write(dir.join(format!("icon-{size}.png")), png_bytes(size));
    }
    let frames: Vec<(u32, Vec<u8>)> = [16u32, 24, 32, 48, 64, 128, 256].iter().map(|&s| (s, png_bytes(s))).collect();
    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(frames.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * frames.len() as u32;
    for (size, data) in &frames {
        let b = if *size >= 256 { 0 } else { *size as u8 };
        ico.extend_from_slice(&[b, b, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &frames {
        ico.extend_from_slice(data);
    }
    let _ = std::fs::write(dir.join("icon.ico"), ico);
}

fn save_png(path: &std::path::Path, img: &ColorImage) {
    let Ok(file) = std::fs::File::create(path) else { return };
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.resolution()[0] as u32, img.resolution()[1] as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let Ok(mut w) = enc.write_header() else { return };
    let bytes: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
    let _ = w.write_image_data(&bytes);
}

fn slug(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}

impl eframe::App for Gallery {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // picture-taking mode: show each story, wait a few frames, take the picture, go on
        if let Some(sh) = &mut self.shots {
            if let Some(&(s, dark)) = sh.queue.first() {
                self.story = s;
                self.tokens.dark = dark;
                sh.frames += 1;
                if sh.waiting.is_none() && sh.frames > 6 {
                    let slot = Arc::new(Mutex::new(None));
                    let s2 = slot.clone();
                    ctx.request_screenshot(move |img| *s2.lock().unwrap() = Some(img));
                    sh.waiting = Some(slot);
                }
                let done = sh.waiting.as_ref().and_then(|w| w.lock().unwrap().take());
                if let Some(img) = done {
                    let name = format!("{:02}_{}_{}.png", s + 1, slug(STORIES[s].name), if dark { "dark" } else { "light" });
                    save_png(&sh.dir.join(name), &img);
                    sh.queue.remove(0);
                    sh.frames = 0;
                    sh.waiting = None;
                }
                ctx.request_repaint();
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }

        kb_ui::apply(&ctx, &self.tokens);
        let p = self.tokens.palette();

        egui::Panel::top("controls").frame(Frame::new().fill(p.panel).inner_margin(Margin::symmetric(14, 8)).stroke(Stroke::new(1.0, p.border))).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(text("Tweak", 13.0, p.weak));
                ui.checkbox(&mut self.tokens.dark, "Dark");
                ui.label(text("Corners", 13.0, p.weak));
                ui.add(egui::Slider::new(&mut self.tokens.radius, 0.0..=22.0).show_value(false));
                ui.label(text("Spacing", 13.0, p.weak));
                ui.add(egui::Slider::new(&mut self.tokens.density, 0.8..=1.4).show_value(false));
                if ui.button("Reset").clicked() {
                    self.tokens = Tokens { dark: self.tokens.dark, ..Tokens::default() };
                }
                ui.separator();
                if ui.button("Save a picture of this story").clicked() {
                    let dir = std::env::temp_dir().join("kb_gallery");
                    let _ = std::fs::create_dir_all(&dir);
                    let path = dir.join(format!("{}.png", slug(STORIES[self.story].name)));
                    self.log.push(format!("saved {}", path.display()));
                    ctx.request_screenshot(move |img| save_png(&path, &img));
                }
                if let Some(l) = self.log.last() {
                    ui.label(text(l, 12.0, p.weak));
                }
            });
        });

        egui::Panel::left("stories").frame(Frame::new().fill(p.panel).inner_margin(Margin::same(10)).stroke(Stroke::new(1.0, p.border))).exact_size(210.0).show(ui, |ui| {
            ui.label(text("Components", 12.5, p.weak));
            ui.add_space(4.0);
            for (i, s) in STORIES.iter().enumerate() {
                let sel = self.story == i;
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), egui::Sense::click());
                if sel {
                    ui.painter().rect_filled(rect, CornerRadius::from(6), p.accent);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::from(6), p.chip);
                }
                ui.painter().text(rect.left_center() + vec2(10.0, 0.0), egui::Align2::LEFT_CENTER, s.name, egui::FontId::proportional(14.0), if sel { p.on_accent } else { p.text });
                if resp.clicked() {
                    self.story = i;
                }
            }
        });

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let s = &STORIES[self.story];
                ui.add_space(6.0);
                ui.label(text(s.name, 22.0, p.text).strong());
                ui.label(text(s.about, 13.0, p.weak));
                ui.add_space(10.0);
                (s.draw)(self, ui, &p);
                ui.add_space(20.0);
            });
        });
    }
}

// ---- the stories ------------------------------------------------------------------------------------------------------

fn caption(ui: &mut Ui, p: &Palette, s: &str) {
    ui.add_space(8.0);
    ui.label(text(s, 12.5, p.weak));
}

fn running() -> EngineStatus {
    EngineStatus::Running { model: ModelChoice::Large, params: 6_831_104, learned: 42 }
}

fn whole_window(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    let mut page = g.page;
    let mut settings = g.settings.clone();
    window_frame(ui, p, &t, &mut page, 640.0, |ui, pg| match pg {
        Page::Type => {
            type_page_still(ui, p, &t, "see you tomo", "rrow", &[Entry::new("rrow", 0.98), Entry::new("rro", 0.99), Entry::new("rr", 0.99)], "tomo", None, &running());
        }
        Page::Settings => {
            settings_page(ui, p, &t, &mut settings, &running());
        }
        Page::About => about_page(ui, p, &t, "0.1.0"),
    });
    g.page = page;
    g.settings = settings;
}

fn foundations(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let _ = g;
    caption(ui, p, "Colours");
    ui.horizontal_wrapped(|ui| {
        for (name, c) in [("background", p.bg), ("panel", p.panel), ("card", p.card), ("border", p.border), ("chip", p.chip), ("text", p.text), ("weak text", p.weak), ("accent", p.accent), ("accent soft", p.accent_soft), ("ok", p.ok), ("warning", p.warn), ("danger", p.danger)] {
            ui.vertical(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(84.0, 52.0), egui::Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::from(8), c);
                ui.painter().rect_stroke(r, CornerRadius::from(8), Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                ui.label(text(name, 11.5, p.weak));
            });
        }
    });
    caption(ui, p, "Text sizes");
    card(ui, p, &g.tokens, |ui| {
        ui.label(text("Page title 24", 24.0, p.text).strong());
        ui.label(text("Section title 17", 17.0, p.text).strong());
        ui.label(text("Body text 15, the size of most things", 15.0, p.text));
        ui.label(text("Help text 12.5, what a setting does", 12.5, p.weak));
        ui.label(egui::RichText::new("Typing box 22").size(22.0).color(p.text));
        ui.label(egui::RichText::new("list 16 monospace").size(16.0).monospace().color(p.text));
    });
}

fn controls(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    caption(ui, p, "Buttons: primary, secondary, quiet, danger");
    ui.horizontal(|ui| {
        button(ui, p, &t, "Open window", ButtonKind::Primary);
        button(ui, p, &t, "Open file", ButtonKind::Secondary);
        button(ui, p, &t, "Undo", ButtonKind::Quiet);
        button(ui, p, &t, "Forget all", ButtonKind::Danger);
    });
    caption(ui, p, "Switch and tick box");
    ui.horizontal(|ui| {
        switch(ui, p, &mut g.on);
        check(ui, p, &mut g.check, "Autocorrect");
    });
    caption(ui, p, "Chips and key caps");
    ui.horizontal(|ui| {
        chip(ui, p, "42 learned words");
        chip(ui, p, "Large 6.8 MB");
        chip(ui, p, "Medium 3.5 MB");
        key_cap(ui, p, "Tab");
        key_cap(ui, p, "Esc");
        key_cap(ui, p, "Up/Down");
    });
    caption(ui, p, "Engine status");
    ui.horizontal(|ui| {
        status_pill(ui, p, &running());
        status_pill(ui, p, &EngineStatus::Starting);
        status_pill(ui, p, &EngineStatus::Stopped);
    });
    caption(ui, p, "Setting row, in a card");
    card(ui, p, &t, |ui| {
        setting_row(ui, p, "Suggest in all apps", "A small box next to the caret in every text box", &mut g.on);
        divider(ui, p);
        setting_row(ui, p, "Start at login", "Starts in the tray when you sign in", &mut g.check);
    });
}

fn typing_box(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    caption(ui, p, "Empty, waiting");
    typing_box_still(ui, p, &t, "", "", "Type here. Try: see you tomo", 70.0);
    caption(ui, p, "Typing, with a suggestion (dimmed after the caret)");
    typing_box_still(ui, p, &t, "see you tomo", "rrow", "", 70.0);
    caption(ui, p, "Typing, nothing to suggest");
    typing_box_still(ui, p, &t, "I will be there tomorrow ", "", "", 70.0);
}

fn list(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    caption(ui, p, "Ranked, first one chosen");
    suggestion_list(ui, p, &t, "tomo", &[Entry::new("rrow", 0.98), Entry::new("rro", 0.99), Entry::new("rr", 0.99)], 0);
    caption(ui, p, "Second chosen, one below the keyboard's own bar (greyed)");
    let mut low = Entry::new("w", 0.31);
    low.low = true;
    suggestion_list(ui, p, &t, "tomo", &[Entry::new("rrow", 0.98), Entry::new("rro", 0.99), low], 1);
    caption(ui, p, "Next letters");
    next_letters(ui, p, &[('r', 0.91), ('w', 0.04), ('n', 0.02)]);
}

fn banners(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    caption(ui, p, "Corrected a word");
    banner(ui, p, &t, p.ok, "tomorow  ->  tomorrow", Some("Undo"));
    caption(ui, p, "Engine starting");
    banner(ui, p, &t, p.warn, "The engine is starting. Suggestions will appear in a moment.", None);
    caption(ui, p, "Engine stopped");
    banner(ui, p, &t, p.danger, "The engine stopped. Restarting...", Some("Restart now"));
}

fn other_programs(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    caption(ui, p, "In another program's text box (here a made-up notepad). The box sits above the caret and follows it.");
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(620.0), 230.0), egui::Sense::hover());
    let r = CornerRadius::from(8);
    ui.painter().rect_filled(rect, r, Color32::WHITE);
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), 30.0));
    ui.painter().rect_filled(bar, CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, Color32::from_rgb(232, 235, 240));
    ui.painter().text(bar.left_center() + vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, "Untitled - Notepad", egui::FontId::proportional(13.0), Color32::from_rgb(60, 60, 60));
    let font = egui::FontId::proportional(17.0);
    let ink = Color32::from_rgb(30, 30, 30);
    let line1 = "Hi Priya, see you tomo";
    let g1 = ui.painter().layout_no_wrap(line1.to_string(), font.clone(), ink);
    let origin = rect.min + vec2(16.0, 120.0);
    ui.painter().text(rect.min + vec2(16.0, 46.0), egui::Align2::LEFT_TOP, "Notes for the week", font.clone(), ink);
    ui.painter().galley(origin, g1.clone(), ink);
    let caret_x = origin.x + g1.size().x;
    ui.painter().line_segment([pos2(caret_x, origin.y), pos2(caret_x, origin.y + g1.size().y)], Stroke::new(1.5, ink));
    // the box: above the caret
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(caret_x, origin.y - 34.0), vec2(220.0, 30.0))));
    overlay_popup(&mut child, p, "tomo", &["rrow"], 0);
    caption(ui, p, "Close up, this theme and the other one");
    ui.horizontal(|ui| {
        overlay_popup(ui, p, "tomo", &["rrow"], 0);
        let dark = Tokens { dark: !t.dark, ..t }.palette();
        Frame::new().fill(dark.bg).inner_margin(Margin::same(8)).corner_radius(CornerRadius::from(6)).show(ui, |ui| overlay_popup(ui, &dark, "tomo", &["rrow"], 0));
        overlay_popup(ui, p, "conver", &["sation"], 0);
    });
    caption(ui, p, "With \"Show 3 suggestions\" on: Up and Down choose, Tab takes the chosen one");
    ui.horizontal(|ui| {
        overlay_popup(ui, p, "tomo", &["rrow", "rrows", "w"], 0);
        overlay_popup(ui, p, "tomo", &["rrow", "rrows", "w"], 1);
        let dark = Tokens { dark: !t.dark, ..t }.palette();
        Frame::new().fill(dark.bg).inner_margin(Margin::same(8)).corner_radius(CornerRadius::from(6)).show(ui, |ui| overlay_popup(ui, &dark, "tomo", &["rrow", "rrows", "w"], 2));
    });
}

fn models(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    let mut m = g.model;
    card(ui, p, &t, |ui| {
        heading(ui, p, "Model", Some("All three run on your computer. Nothing is sent anywhere."));
        model_picker(ui, p, &t, &mut m);
    });
    g.model = m;
}

fn learned(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    card(ui, p, &t, |ui| {
        heading(ui, p, "Words", None);
        ui.label(text("Learned words", 15.0, p.text));
        ui.label(text(&format!("{} words you typed more than once. Stored only in this file:", g.settings.learned_count), 12.5, p.weak));
        file_row(ui, p, &t, &g.settings.learned_file, &[("Open file", ButtonKind::Secondary), ("Choose another file...", ButtonKind::Secondary), ("Forget all", ButtonKind::Danger)]);
    });
}

fn settings(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    let mut s = g.settings.clone();
    for e in settings_page(ui, p, &t, &mut s, &running()) {
        g.log.push(format!("{e:?}"));
    }
    g.settings = s;
}

fn icon_story(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    caption(ui, p, "Every size it is used at (16 and 24 in the tray, 32 and 48 on the taskbar and in the file list, 256 in the installer and in the About box)");
    ui.horizontal(|ui| {
        for px in [16.0, 24.0, 32.0, 48.0, 64.0, 128.0, 256.0] {
            app_icon(ui, true, px);
        }
    });
    caption(ui, p, "Engine stopped (tray only)");
    ui.horizontal(|ui| {
        for px in [16.0, 24.0, 32.0, 48.0, 128.0] {
            app_icon(ui, false, px);
        }
    });
    caption(ui, p, "In place: window title bar, taskbar, tray");
    card(ui, p, &t, |ui| {
        ui.horizontal(|ui| {
            app_icon(ui, true, 18.0);
            ui.label(text("Keymind", 14.0, p.text));
            ui.add_space(40.0);
            ui.label(text("<- window title bar", 12.5, p.weak));
        });
        divider(ui, p);
        ui.horizontal(|ui| {
            Frame::new().fill(p.chip).corner_radius(CornerRadius::from(6)).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| app_icon(ui, true, 24.0));
            ui.add_space(40.0);
            ui.label(text("<- taskbar button", 12.5, p.weak));
        });
        divider(ui, p);
        ui.horizontal(|ui| {
            Frame::new().fill(p.bg).corner_radius(CornerRadius::from(6)).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    app_icon(ui, true, 18.0);
                    app_icon(ui, false, 18.0);
                });
            });
            ui.add_space(40.0);
            ui.label(text("<- tray: engine up, engine stopped", 12.5, p.weak));
        });
    });
}

fn tray(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let _ = g;
    caption(ui, p, "Icon, engine up and stopped, at the sizes Windows uses (16, 24, 32) and large");
    ui.horizontal(|ui| {
        for online in [true, false] {
            for px in [16.0, 24.0, 32.0, 96.0] {
                app_icon(ui, online, px);
            }
            ui.add_space(24.0);
        }
    });
    caption(ui, p, "Left click: opens the window. Right click: this menu.");
    tray_menu(ui, p, &TrayMenu { status: "Ready: Large model, 42 learned words".into(), all_apps: true, start_at_login: false, model: ModelChoice::Large, hinglish: true });
}

fn try_page(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    let t = g.tokens;
    type_page_still(ui, p, &t, "I will be there tomorow ", "", &[], "", Some("tomorow  ->  tomorrow"), &running());
    ui.add_space(20.0);
    type_page_still(ui, p, &t, "see you tomo", "rrow", &[Entry::new("rrow", 0.98), Entry::new("rro", 0.99), Entry::new("rr", 0.99)], "tomo", None, &running());
}

fn about(g: &mut Gallery, ui: &mut Ui, p: &Palette) {
    about_page(ui, p, &g.tokens, "0.1.0");
}

#[allow(dead_code)]
fn _unused(_: &mut Page, _: &dyn Fn(&mut Ui, &Palette, &Tokens, &mut Page) -> bool) {
    let _ = nav;
}
