//! Colours, sizes and the egui style. Everything that can be tweaked in the gallery is in [`Tokens`].

use egui::{Color32, Context, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals, vec2};

/// the few numbers the whole look comes from
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub dark: bool,
    /// corner radius of cards and buttons, in points
    pub radius: f32,
    /// 0.8 compact .. 1.3 roomy
    pub density: f32,
}

impl Default for Tokens {
    fn default() -> Tokens {
        Tokens { dark: true, radius: 8.0, density: 1.0 }
    }
}

/// every colour the widgets use
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub border: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub chip: Color32,
}

impl Tokens {
    /// Black and white, after the Clippy app's look, with one strong colour, the red-pink of the icon's bar (primary
    /// buttons, the chosen option, switches that are on); grey for everything else. The light theme is its inverse.
    pub fn palette(&self) -> Palette {
        if self.dark {
            Palette {
                bg: Color32::from_rgb(10, 10, 10),
                panel: Color32::from_rgb(14, 14, 14),
                card: Color32::from_rgb(18, 18, 18),
                border: Color32::from_rgb(38, 38, 38),
                text: Color32::from_rgb(245, 245, 245),
                weak: Color32::from_rgb(140, 140, 140),
                accent: Color32::from_rgb(255, 92, 138),
                accent_soft: Color32::from_rgb(58, 28, 38),
                on_accent: Color32::from_rgb(17, 17, 17),
                ok: Color32::from_rgb(110, 200, 140),
                warn: Color32::from_rgb(235, 180, 80),
                danger: Color32::from_rgb(235, 110, 110),
                chip: Color32::from_rgb(32, 32, 32),
            }
        } else {
            Palette {
                bg: Color32::from_rgb(245, 245, 245),
                panel: Color32::from_rgb(250, 250, 250),
                card: Color32::from_rgb(255, 255, 255),
                border: Color32::from_rgb(222, 222, 222),
                text: Color32::from_rgb(20, 20, 20),
                weak: Color32::from_rgb(112, 112, 112),
                accent: Color32::from_rgb(226, 59, 108),
                accent_soft: Color32::from_rgb(255, 228, 236),
                on_accent: Color32::from_rgb(255, 255, 255),
                ok: Color32::from_rgb(28, 140, 84),
                warn: Color32::from_rgb(180, 110, 10),
                danger: Color32::from_rgb(200, 60, 60),
                chip: Color32::from_rgb(236, 236, 236),
            }
        }
    }
}

/// Segoe UI from the system fonts (what Windows itself uses); egui's built-in font stays as the fallback.
pub fn setup_fonts(ctx: &Context) {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let dir = std::path::PathBuf::from(windir).join("Fonts");
    let mut fonts = egui::FontDefinitions::default();
    let mut added = Vec::new();
    for (file, tweak) in [("segoeui.ttf", egui::FontTweak { y_offset_factor: -0.11, ..Default::default() }), ("seguisym.ttf", egui::FontTweak::default())] {
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            fonts.font_data.insert(file.into(), std::sync::Arc::new(egui::FontData::from_owned(bytes).tweak(tweak)));
            added.push(file.to_string());
        }
    }
    if !added.is_empty() {
        let fam = fonts.families.entry(FontFamily::Proportional).or_default();
        for (i, f) in added.into_iter().enumerate() {
            fam.insert(i, f);
        }
        ctx.set_fonts(fonts);
    }
}

/// make egui look like this app
pub fn apply(ctx: &Context, t: &Tokens) {
    let p = t.palette();
    ctx.set_visuals(if t.dark { Visuals::dark() } else { Visuals::light() });
    ctx.global_style_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = p.bg;
        v.window_fill = p.panel;
        v.extreme_bg_color = p.card;
        v.faint_bg_color = p.chip;
        v.override_text_color = Some(p.text);
        v.selection.bg_fill = if t.dark { Color32::from_rgb(112, 46, 70) } else { Color32::from_rgb(255, 205, 220) };
        v.selection.stroke = Stroke::new(1.0, p.text);
        v.hyperlink_color = p.accent;
        v.text_cursor.stroke = Stroke::new(2.0, p.accent);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::from(t.radius * 0.7);
        }
        v.widgets.inactive.bg_fill = p.chip;
        v.widgets.inactive.weak_bg_fill = p.chip;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
        v.widgets.hovered.weak_bg_fill = p.accent_soft;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border);
        v.window_corner_radius = CornerRadius::from(t.radius);
        v.menu_corner_radius = CornerRadius::from(t.radius);
        let d = t.density;
        s.spacing.item_spacing = vec2(10.0 * d, 8.0 * d);
        s.spacing.button_padding = vec2(14.0 * d, 7.0 * d);
        s.spacing.interact_size.y = 30.0 * d;
        s.text_styles.insert(TextStyle::Heading, FontId::new(24.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Body, FontId::new(14.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(15.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(12.5, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Monospace, FontId::new(15.0, FontFamily::Monospace));
    });
}
