//! Whole pages built from the widgets.

use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};

use crate::model::{EngineStatus, Entry, Page, Settings, SettingsEvent};
use crate::theme::{Palette, Tokens};
use crate::widgets::*;

/// the settings page; what was clicked comes back as events, plain switches change `s` directly
pub fn settings_page(ui: &mut Ui, p: &Palette, t: &Tokens, s: &mut Settings, engine: &EngineStatus) -> Vec<SettingsEvent> {
    let mut ev = Vec::new();
    ui.label(text("Settings", 24.0, p.text).strong());
    ui.add_space(6.0);

    card(ui, p, t, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| heading(ui, p, "Model", Some("All three run on your computer. Nothing is sent anywhere.")));
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| status_pill(ui, p, engine));
        });
        if model_picker(ui, p, t, &mut s.model) {
            ev.push(SettingsEvent::ModelChanged);
        }
    });

    card(ui, p, t, |ui| {
        heading(ui, p, "Words", Some("Extra words Keymind knows besides ordinary English."));
        if setting_row(ui, p, "Hinglish words", "Romanised Hindi such as kaise, accha, nahi", &mut s.hinglish) {
            ev.push(SettingsEvent::SwitchChanged);
        }
        divider(ui, p);
        ui.label(text("Learned words", 15.0, p.text));
        ui.label(text(&format!("{} words you typed more than once. Stored only in this file:", s.learned_count), 12.5, p.weak));
        match file_row(ui, p, t, &s.learned_file, &[("Open file", ButtonKind::Secondary), ("Choose another file...", ButtonKind::Secondary), ("Forget all", ButtonKind::Danger)]) {
            Some(0) => ev.push(SettingsEvent::OpenLearnedFile),
            Some(1) => ev.push(SettingsEvent::ChooseLearnedFile),
            Some(2) => ev.push(SettingsEvent::ForgetLearned),
            _ => {}
        }
    });

    card(ui, p, t, |ui| {
        heading(ui, p, "Typing", None);
        if setting_row(ui, p, "Autocorrect", "Press space after a misspelt word to fix it; Backspace puts it back", &mut s.autocorrect) {
            ev.push(SettingsEvent::SwitchChanged);
        }
        divider(ui, p);
        if setting_row(ui, p, "Show every alternative", "List the less likely completions too", &mut s.show_all) {
            ev.push(SettingsEvent::SwitchChanged);
        }
    });

    card(ui, p, t, |ui| {
        heading(ui, p, "In other programs", None);
        if setting_row(ui, p, "Suggest in all apps", "A small box next to the caret in every text box. Never in password boxes.", &mut s.all_apps) {
            ev.push(SettingsEvent::SwitchChanged);
        }
        divider(ui, p);
        if setting_row(ui, p, "Ghost text", "The suggestion also appears in grey right after the caret, where it would be typed.", &mut s.ghost_text) {
            ev.push(SettingsEvent::SwitchChanged);
        }
        divider(ui, p);
        if setting_row(ui, p, "Predict next words", "When it is quite sure, the suggestion goes on for a few more words. Tab takes one word at a time.", &mut s.more_words) {
            ev.push(SettingsEvent::SwitchChanged);
        }
        divider(ui, p);
        if setting_row(ui, p, "Show 3 suggestions", "The box lists up to three completions. Up and Down choose, Tab accepts.", &mut s.more_suggestions) {
            ev.push(SettingsEvent::SwitchChanged);
        }
        divider(ui, p);
        ui.label(text("Programs where it stays off", 15.0, p.text));
        ui.label(text("Password managers and remote desktop are always off. Add more, one program name per line:", 12.5, p.weak));
        if file_row(ui, p, t, &s.exclusions_file, &[("Open file", ButtonKind::Secondary)]).is_some() {
            ev.push(SettingsEvent::OpenExclusionsFile);
        }
    });

    card(ui, p, t, |ui| {
        heading(ui, p, "Startup", None);
        if setting_row(ui, p, "Start at login", "Starts in the tray when you sign in", &mut s.start_at_login) {
            ev.push(SettingsEvent::SwitchChanged);
        }
    });
    ev
}

/// the title of the typing page, the engine status and the one line of explanation
pub fn type_header(ui: &mut Ui, p: &Palette, engine: &EngineStatus) {
    ui.horizontal(|ui| {
        ui.label(text("Try it", 24.0, p.text).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| status_pill(ui, p, engine));
    });
    ui.label(text("Type here to see what Keymind suggests. This box is only for trying; with 'Suggest in all apps' on, the same help appears in every other program.", 13.0, p.weak));
    ui.add_space(6.0);
}

/// the typing page as a still picture: the box, the list under the caret, the notes
pub fn type_page_still(ui: &mut Ui, p: &Palette, t: &Tokens, typed: &str, ghost: &str, entries: &[Entry], prefix: &str, note: Option<&str>, engine: &EngineStatus) {
    type_header(ui, p, engine);
    typing_box_still(ui, p, t, typed, ghost, "Type here. Try: see you tomo", 150.0);
    if !entries.is_empty() {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.vertical(|ui| suggestion_list(ui, p, t, prefix, entries, 0));
        });
    }
    if let Some(n) = note {
        ui.add_space(6.0);
        banner(ui, p, t, p.ok, n, Some("Undo"));
    }
    ui.add_space(8.0);
    if let EngineStatus::Running { params, learned, .. } = engine {
        stat_line(ui, p, *params, *learned, 5.0, "");
    }
}

pub fn about_page(ui: &mut Ui, p: &Palette, t: &Tokens, version: &str) {
    ui.label(text("About", 24.0, p.text).strong());
    card(ui, p, t, |ui| {
        heading(ui, p, "Keymind", Some("A mind that lives in the keys. Word suggestions from a tiny model that runs on your computer."));
        ui.label(text(&format!("Version {version}"), 14.0, p.text));
        ui.add_space(4.0);
        ui.label(text("Nothing you type leaves this computer. Only words you finish typing more than once are kept, in your learned-words file. Password boxes are never followed.", 13.0, p.weak));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            chip(ui, p, "Large 6.8 MB");
            chip(ui, p, "Medium 3.5 MB");
            chip(ui, p, "Small 36 KB");
            chip(ui, p, "No cloud");
        });
    });
    credits(ui, p, t);
}

/// who made what: the models are somebody else's work and are credited here, as the Apache-2.0 licence asks
fn credits(ui: &mut Ui, p: &Palette, t: &Tokens) {
    card(ui, p, t, |ui| {
        heading(ui, p, "Credits", None);
        ui.label(text("The models Keymind runs were made by makes-sense, for the White Circle Halo Competition, and are used under the Apache License 2.0. Keymind only repacked them into its own file format; nothing was retrained.", 13.0, p.weak));
        ui.add_space(4.0);
        ui.hyperlink_to("makes-sense/keyboard-36kb", "https://huggingface.co/makes-sense/keyboard-36kb");
        ui.add_space(6.0);
        ui.label(text("Keymind, Copyright 2026 Azad Kshitij, Apache License 2.0.", 13.0, p.weak));
    });
}

/// the left-hand navigation of the window; true when a page was chosen
pub fn nav(ui: &mut Ui, p: &Palette, t: &Tokens, page: &mut Page) -> bool {
    let mut changed = false;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(text("Keymind", 18.0, p.text).strong());
    });
    ui.add_space(10.0);
    for (pg, label) in [(Page::Type, "Try it"), (Page::Settings, "Settings"), (Page::About, "About")] {
        let sel = *page == pg;
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        if sel {
            ui.painter().rect_filled(rect, CornerRadius::from(t.radius * 0.7), p.accent);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::from(t.radius * 0.7), p.chip);
        }
        ui.painter().text(rect.left_center() + vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(15.0), if sel { p.on_accent } else { p.text });
        if resp.clicked() && !sel {
            *page = pg;
            changed = true;
        }
    }
    changed
}

/// a frame that looks like the window: navigation on the left, a page on the right
pub fn window_frame<R>(ui: &mut Ui, p: &Palette, t: &Tokens, page: &mut Page, height: f32, body: impl FnOnce(&mut Ui, Page) -> R) -> R {
    Frame::new().fill(p.bg).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::from(t.radius)).show(ui, |ui| {
        ui.set_height(height);
        ui.set_width(ui.available_width());
        let mut out = None;
        ui.horizontal_top(|ui| {
            Frame::new().fill(p.panel).inner_margin(Margin::same(10)).corner_radius(CornerRadius { nw: t.radius as u8, sw: t.radius as u8, ne: 0, se: 0 }).show(ui, |ui| {
                ui.set_width(150.0);
                ui.set_height(height - 20.0);
                ui.vertical(|ui| nav(ui, p, t, page));
            });
            ui.vertical(|ui| {
                ui.add_space(8.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    Frame::new().inner_margin(Margin::symmetric(16, 4)).show(ui, |ui| {
                        out = Some(body(ui, *page));
                    });
                });
            });
        });
        out.expect("the body ran")
    }).inner
}

#[allow(dead_code)]
fn _unused(_: RichText, _: Color32) {}
