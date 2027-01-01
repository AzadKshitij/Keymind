//! The building blocks: each is a function that draws one thing from plain data and reports clicks.

use egui::{Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Response, RichText, Sense, Stroke, StrokeKind, Ui, vec2};

use crate::model::{EngineStatus, Entry, ModelChoice};
use crate::theme::{Palette, Tokens};

/// a text of a given size, in the palette's colours
pub fn text(s: &str, size: f32, color: Color32) -> RichText {
    RichText::new(s).size(size).color(color)
}

// ---- foundations -----------------------------------------------------------------------------------------------------

/// a rounded white (or dark) panel that groups related things
pub fn card<R>(ui: &mut Ui, p: &Palette, t: &Tokens, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::from(t.radius))
        .inner_margin(Margin::same((16.0 * t.density) as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// the title of a page or a card, with an optional line under it
pub fn heading(ui: &mut Ui, p: &Palette, title: &str, sub: Option<&str>) {
    ui.label(text(title, 17.0, p.text).strong());
    if let Some(s) = sub {
        ui.label(text(s, 13.0, p.weak));
    }
    ui.add_space(4.0);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Quiet,
    Danger,
}

pub fn button(ui: &mut Ui, p: &Palette, t: &Tokens, label: &str, kind: ButtonKind) -> Response {
    let (fill, stroke, fg) = match kind {
        ButtonKind::Primary => (p.accent, p.accent, p.on_accent),
        ButtonKind::Secondary => (p.card, p.border, p.text),
        ButtonKind::Quiet => (Color32::TRANSPARENT, Color32::TRANSPARENT, p.accent),
        ButtonKind::Danger => (Color32::TRANSPARENT, p.danger, p.danger),
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(15.0), fg);
    let size = galley.size() + vec2(28.0 * t.density, 14.0 * t.density);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hover = resp.hovered();
    let fill = if hover && kind != ButtonKind::Primary { p.accent_soft } else { fill };
    let fill = if hover && kind == ButtonKind::Primary { p.accent.gamma_multiply(0.9) } else { fill };
    let r = CornerRadius::from(t.radius * 0.7);
    ui.painter().rect_filled(rect, r, fill);
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, stroke), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// a small rounded label, for a key name or a count
pub fn chip(ui: &mut Ui, p: &Palette, label: &str) {
    Frame::new().fill(p.chip).corner_radius(CornerRadius::from(6)).inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| {
        ui.label(text(label, 12.5, p.weak));
    });
}

/// a key cap such as Tab
pub fn key_cap(ui: &mut Ui, p: &Palette, label: &str) {
    Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::from(5)).inner_margin(Margin::symmetric(7, 1)).show(ui, |ui| {
        ui.label(text(label, 12.0, p.weak));
    });
}

/// the on/off switch
pub fn switch(ui: &mut Ui, p: &Palette, on: &mut bool) -> Response {
    let size = vec2(42.0, 24.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let track = if *on { p.accent } else { p.accent_soft };
    ui.painter().rect_filled(rect, CornerRadius::from(12), track);
    let x = rect.left() + 12.0 + t * (size.x - 24.0);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 9.0, if *on { p.on_accent } else { p.text });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// a tick box with a label
pub fn check(ui: &mut Ui, p: &Palette, on: &mut bool, label: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(15.0), p.text);
    let size = vec2(26.0 + galley.size().x, 24.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let b = egui::Rect::from_min_size(rect.left_top() + vec2(0.0, 3.0), vec2(18.0, 18.0));
    ui.painter().rect_filled(b, CornerRadius::from(5), if *on { p.accent } else { p.card });
    ui.painter().rect_stroke(b, CornerRadius::from(5), Stroke::new(1.5, if *on { p.accent } else { p.weak }), StrokeKind::Inside);
    if *on {
        let c = b.center();
        ui.painter().line_segment([c + vec2(-4.5, 0.5), c + vec2(-1.5, 3.5)], Stroke::new(2.0, p.on_accent));
        ui.painter().line_segment([c + vec2(-1.5, 3.5), c + vec2(5.0, -3.5)], Stroke::new(2.0, p.on_accent));
    }
    ui.painter().galley(egui::pos2(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0), galley, p.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// a row with a title and a line of explanation on the left and a switch on the right; true when it changed
pub fn setting_row(ui: &mut Ui, p: &Palette, title: &str, desc: &str, on: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 60.0).max(120.0));
            ui.label(text(title, 15.0, p.text));
            ui.label(text(desc, 12.5, p.weak));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            changed = switch(ui, p, on).changed();
        });
    });
    changed
}

pub fn divider(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p.border);
}

/// engine running / starting / stopped, as a coloured pill
pub fn status_pill(ui: &mut Ui, p: &Palette, s: &EngineStatus) {
    let (dot, label) = match s {
        EngineStatus::Starting => (p.warn, "Starting...".to_string()),
        EngineStatus::Running { model, .. } => (p.ok, format!("Ready - {}", model.label())),
        EngineStatus::Stopped => (p.weak, "Stopped".to_string()),
    };
    Frame::new().fill(p.chip).corner_radius(CornerRadius::from(12)).inner_margin(Margin::symmetric(10, 4)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 4.5, dot);
            ui.label(text(&label, 13.0, p.text));
        });
    });
}

// ---- typing ----------------------------------------------------------------------------------------------------------

/// a message under the typing box; `action` is the label of its button (for example "Undo")
pub fn banner(ui: &mut Ui, p: &Palette, t: &Tokens, color: Color32, msg: &str, action: Option<&str>) -> bool {
    let mut clicked = false;
    Frame::new().fill(color.gamma_multiply(0.12)).stroke(Stroke::new(1.0, color.gamma_multiply(0.5))).corner_radius(CornerRadius::from(t.radius * 0.7)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(text(msg, 14.0, p.text));
            if let Some(a) = action {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    clicked = button(ui, p, t, a, ButtonKind::Quiet).clicked();
                });
            }
        });
    });
    clicked
}

/// the typing box as a still picture: text, the suggestion as dimmed ghost text after it, a caret
pub fn typing_box_still(ui: &mut Ui, p: &Palette, t: &Tokens, typed: &str, ghost: &str, placeholder: &str, height: f32) {
    Frame::new().fill(p.card).stroke(Stroke::new(1.5, p.accent)).corner_radius(CornerRadius::from(t.radius)).inner_margin(Margin::same(14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(height);
        let font = FontId::proportional(22.0);
        if typed.is_empty() {
            ui.label(RichText::new(placeholder).font(font).color(p.weak));
            return;
        }
        let a = ui.painter().layout_no_wrap(typed.to_string(), font.clone(), p.text);
        let b = ui.painter().layout_no_wrap(ghost.to_string(), font.clone(), p.weak);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), a.size().y), Sense::hover());
        let (aw, bw) = (a.size().x, b.size().x);
        ui.painter().galley(rect.left_top(), a, p.text);
        ui.painter().galley(rect.left_top() + vec2(aw, 0.0), b, p.weak);
        let _ = bw;
        let x = rect.left() + aw;
        ui.painter().line_segment([egui::pos2(x, rect.top() + 2.0), egui::pos2(x, rect.bottom() - 2.0)], Stroke::new(1.5, p.accent));
    });
}

/// the ranked list of completions under the caret: `prefix` is the part of the word already typed
pub fn suggestion_list(ui: &mut Ui, p: &Palette, t: &Tokens, prefix: &str, entries: &[Entry], selected: usize) {
    Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::from(t.radius * 0.8)).inner_margin(Margin::symmetric(6, 6)).shadow(egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(40) }).show(ui, |ui| {
        ui.set_width(270.0);
        for (i, e) in entries.iter().enumerate() {
            let sel = i == selected;
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
            if sel {
                ui.painter().rect_filled(rect, CornerRadius::from(6), p.accent_soft);
            }
            let mono = FontId::new(16.0, FontFamily::Monospace);
            let fg = if e.low { p.weak } else { p.text };
            let a = ui.painter().layout_no_wrap(prefix.to_string(), mono.clone(), p.weak);
            let b = ui.painter().layout_no_wrap(e.text.replace('\n', " "), mono, fg);
            let y = rect.center().y - a.size().y / 2.0;
            let x = rect.left() + 10.0;
            let aw = a.size().x;
            ui.painter().galley(egui::pos2(x, y), a, p.weak);
            ui.painter().galley(egui::pos2(x + aw, y), b, fg);
            if sel {
                ui.painter().rect_filled(egui::Rect::from_min_size(rect.left_top() + vec2(0.0, 5.0), vec2(3.0, rect.height() - 10.0)), 1.5, p.accent);
            }
            if let Some(c) = e.chance {
                ui.painter().text(egui::pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, format!("{:.0}%", c * 100.0), FontId::proportional(12.5), p.weak);
            }
        }
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            key_cap(ui, p, "Tab");
            ui.label(text("accept", 12.0, p.weak));
            key_cap(ui, p, "Up/Down");
            ui.label(text("choose", 12.0, p.weak));
            key_cap(ui, p, "Esc");
            ui.label(text("hide", 12.0, p.weak));
        });
    });
}

/// the most likely next letters, as small chips
pub fn next_letters(ui: &mut Ui, p: &Palette, letters: &[(char, f32)]) {
    ui.horizontal_wrapped(|ui| {
        ui.label(text("Next letter", 12.5, p.weak));
        for (c, pr) in letters {
            chip(ui, p, &format!("{c}  {:.0}%", pr * 100.0));
        }
    });
}

/// the one-line summary at the bottom of the typing page (`memory` may be empty)
pub fn stat_line(ui: &mut Ui, p: &Palette, params: usize, learned: usize, ms: f32, memory: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(text(&format!("{:.2}M parameters", params as f64 / 1e6), 12.5, p.weak));
        ui.label(text("|", 12.5, p.border));
        ui.label(text(&format!("{learned} learned words"), 12.5, p.weak));
        ui.label(text("|", 12.5, p.border));
        ui.label(text(&format!("{ms:.1} ms per suggestion"), 12.5, p.weak));
        if !memory.is_empty() {
            ui.label(text("|", 12.5, p.border));
            ui.label(text(memory, 12.5, p.weak));
        }
    });
}

// ---- the suggestion box that floats over other programs ---------------------------------------------------------------

/// The box Keymind draws next to the caret in other programs, as a picture (the real one is drawn with GDI): one row for
/// each suggestion, the `sel`ected one tinted and carrying the Tab hint.
pub fn overlay_popup(ui: &mut Ui, p: &Palette, prefix: &str, items: &[&str], sel: usize) {
    let font = FontId::proportional(15.0);
    let bold = FontId::new(15.0, FontFamily::Proportional);
    let a = ui.painter().layout_no_wrap(prefix.to_string(), font, p.weak);
    let rows: Vec<_> = items.iter().map(|t| ui.painter().layout_no_wrap(t.to_string(), bold.clone(), p.accent)).collect();
    let hint = ui.painter().layout_no_wrap("Tab".to_string(), FontId::proportional(11.0), p.weak);
    let pad = 8.0;
    let row_h = a.size().y + pad;
    let widest = rows.iter().map(|r| r.size().x).fold(0.0, f32::max);
    let size = vec2(pad + a.size().x + widest + pad + hint.size().x + pad * 2.0, row_h * rows.len() as f32);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::from(5), p.card);
    ui.painter().rect_stroke(rect, CornerRadius::from(5), Stroke::new(1.0, p.border), StrokeKind::Inside);
    let many = rows.len() > 1;
    for (i, row) in rows.into_iter().enumerate() {
        let top = rect.top() + row_h * i as f32;
        if many && i == sel {
            let tint = egui::Rect::from_min_max(egui::pos2(rect.left() + 3.0, top + 3.0), egui::pos2(rect.right() - 3.0, top + row_h - 1.0));
            ui.painter().rect_filled(tint, CornerRadius::from(4), p.accent_soft);
        }
        let y = top + pad / 2.0;
        let x = rect.left() + pad;
        let aw = a.size().x;
        ui.painter().galley(egui::pos2(x, y), a.clone(), p.weak);
        ui.painter().galley(egui::pos2(x + aw, y), row, p.accent);
        if !many || i == sel {
            ui.painter().galley(egui::pos2(rect.right() - pad * 2.0 - hint.size().x, y + 2.0), hint.clone(), p.weak);
        }
    }
}

// ---- settings ---------------------------------------------------------------------------------------------------------

fn model_card(ui: &mut Ui, p: &Palette, t: &Tokens, width: f32, m: ModelChoice, selected: bool, blurb: &str) -> Response {
    let height = 112.0 * t.density.max(1.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let r = CornerRadius::from(t.radius);
    ui.painter().rect_filled(rect, r, if selected { p.accent_soft } else { p.card });
    ui.painter().rect_stroke(rect, r, Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { p.accent } else { p.border }), StrokeKind::Inside);
    // the chosen card also gets a tick in its corner, so it never depends on colour alone
    if selected {
        let c = rect.right_bottom() + vec2(-20.0, -20.0);
        ui.painter().circle_filled(c, 9.0, p.accent);
        ui.painter().line_segment([c + vec2(-3.5, 0.5), c + vec2(-1.0, 3.0)], Stroke::new(2.0, p.on_accent));
        ui.painter().line_segment([c + vec2(-1.0, 3.0), c + vec2(4.0, -3.0)], Stroke::new(2.0, p.on_accent));
    }
    ui.painter().text(rect.left_top() + vec2(14.0, 12.0), Align2::LEFT_TOP, m.name(), FontId::proportional(16.0), p.text);
    ui.painter().text(rect.left_top() + vec2(14.0, 34.0), Align2::LEFT_TOP, m.size(), FontId::proportional(13.0), if selected { p.text } else { p.weak });
    let blurb_color = if selected { p.text } else { p.weak };
    let g = ui.painter().layout(blurb.to_string(), FontId::proportional(12.5), blurb_color, width - 28.0);
    ui.painter().galley(rect.left_top() + vec2(14.0, 56.0), g, blurb_color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// the three models as three big cards; true when the choice changed
pub fn model_picker(ui: &mut Ui, p: &Palette, t: &Tokens, m: &mut ModelChoice) -> bool {
    let mut changed = false;
    let gap = ui.spacing().item_spacing.x;
    let w = ((ui.available_width() - gap * 2.0) / 3.0).max(110.0);
    ui.horizontal(|ui| {
        for (choice, blurb) in [
            (ModelChoice::Large, "Best suggestions and spelling fixes."),
            (ModelChoice::Medium, "More accurate than Small; lighter than Large."),
            (ModelChoice::Small, "The lightest. Fewer corrections."),
        ] {
            if model_card(ui, p, t, w, choice, *m == choice, blurb).clicked() && *m != choice {
                *m = choice;
                changed = true;
            }
        }
    });
    changed
}

/// a file shown as a path with what you can do to it
pub fn file_row(ui: &mut Ui, p: &Palette, t: &Tokens, path: &str, buttons: &[(&str, ButtonKind)]) -> Option<usize> {
    let mut clicked = None;
    Frame::new().fill(p.chip).corner_radius(CornerRadius::from(t.radius * 0.6)).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(path).font(FontId::new(13.0, FontFamily::Monospace)).color(p.weak));
    });
    ui.horizontal_wrapped(|ui| {
        for (i, (label, kind)) in buttons.iter().enumerate() {
            if button(ui, p, t, label, *kind).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}

// ---- the tray -----------------------------------------------------------------------------------------------------------

/// the app icon at a given size in points, smooth at any size (one texture per size and state, kept in the context)
pub fn app_icon(ui: &mut Ui, online: bool, px: f32) {
    let pixels = (px * ui.ctx().pixels_per_point()).round().max(1.0) as u32;
    let id = ui.make_persistent_id(("kb_app_icon", pixels, online));
    let tex = ui.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(id));
    let tex = tex.unwrap_or_else(|| {
        let img = egui::ColorImage::from_rgba_unmultiplied([pixels as usize, pixels as usize], &crate::model::app_icon_rgba(pixels, online));
        let t = ui.ctx().load_texture(format!("kb_icon_{pixels}_{online}"), img, egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    let (rect, _) = ui.allocate_exact_size(vec2(px, px), Sense::hover());
    ui.painter().image(tex.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
}

/// the icon as window / program-file icon data
pub fn app_icon_data(size: u32) -> egui::IconData {
    egui::IconData { rgba: crate::model::app_icon_rgba(size, true), width: size, height: size }
}

/// what the right-click menu of the tray icon contains
#[derive(Clone, Debug)]
pub struct TrayMenu {
    pub status: String,
    pub all_apps: bool,
    pub start_at_login: bool,
    pub model: ModelChoice,
    pub hinglish: bool,
}

/// the right-click menu as a picture (the real one is the system's own menu)
pub fn tray_menu(ui: &mut Ui, p: &Palette, m: &TrayMenu) {
    Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::from(8)).inner_margin(Margin::symmetric(4, 6)).shadow(egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(40) }).show(ui, |ui| {
        ui.set_width(350.0);
        let item = |ui: &mut Ui, tick: Option<bool>, label: &str, dim: bool| {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                if tick == Some(true) {
                    let c = r.center();
                    ui.painter().line_segment([c + vec2(-4.5, 0.5), c + vec2(-1.5, 3.5)], Stroke::new(2.0, p.accent));
                    ui.painter().line_segment([c + vec2(-1.5, 3.5), c + vec2(5.0, -4.0)], Stroke::new(2.0, p.accent));
                }
                ui.label(text(label, 14.0, if dim { p.weak } else { p.text }));
            });
        };
        item(ui, None, &m.status, true);
        divider(ui, p);
        item(ui, None, "Open Keymind", false);
        divider(ui, p);
        item(ui, Some(m.all_apps), "Suggest in all apps", false);
        item(ui, Some(m.start_at_login), "Start at login", false);
        divider(ui, p);
        for choice in [ModelChoice::Large, ModelChoice::Medium, ModelChoice::Small] {
            item(ui, Some(m.model == choice), &choice.label(), false);
        }
        item(ui, Some(m.hinglish), "Hinglish words", false);
        divider(ui, p);
        item(ui, None, "Quit (stops everything)", false);
    });
}
