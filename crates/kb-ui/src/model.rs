//! The plain data the widgets show. No engine, no window system: the app fills these in, the gallery makes them up.

/// which of the three models is used (named by size; "K0", "K4" and "K5" are internal names)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelChoice {
    Large,
    Medium,
    Small,
}

impl ModelChoice {
    pub fn name(self) -> &'static str {
        match self {
            ModelChoice::Large => "Large model",
            ModelChoice::Medium => "Medium model",
            ModelChoice::Small => "Small model",
        }
    }

    pub fn size(self) -> &'static str {
        match self {
            ModelChoice::Large => "6.8 MB",
            ModelChoice::Medium => "3.5 MB",
            ModelChoice::Small => "36 KB",
        }
    }

    /// "Large model (6.8 MB)"
    pub fn label(self) -> String {
        format!("{} ({})", self.name(), self.size())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum EngineStatus {
    Starting,
    Running { model: ModelChoice, params: usize, learned: usize },
    Stopped,
}

/// one line of the suggestion list
#[derive(Clone, Debug)]
pub struct Entry {
    pub text: String,
    pub chance: Option<f32>,
    /// below the keyboard's own bar; shown greyed
    pub low: bool,
}

impl Entry {
    pub fn new(text: &str, chance: f32) -> Entry {
        Entry { text: text.into(), chance: Some(chance), low: false }
    }
}

/// everything on the settings page
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub model: ModelChoice,
    pub hinglish: bool,
    pub autocorrect: bool,
    pub show_all: bool,
    pub all_apps: bool,
    /// up to three suggestions in the box next to the caret (one is the default)
    pub more_suggestions: bool,
    /// the suggestion in grey right after the caret in other programs
    pub ghost_text: bool,
    /// the suggestion runs on over a few words when it is quite sure; Tab takes one word at a time
    pub more_words: bool,
    pub start_at_login: bool,
    pub learned_file: String,
    pub learned_count: usize,
    pub exclusions_file: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            model: ModelChoice::Large,
            hinglish: true,
            autocorrect: true,
            show_all: false,
            all_apps: true,
            more_suggestions: false,
            ghost_text: true,
            more_words: true,
            start_at_login: false,
            learned_file: r"C:\Users\you\AppData\Local\Keymind\user_lexicon.txt".into(),
            learned_count: 42,
            exclusions_file: r"C:\Users\you\AppData\Local\Keymind\excluded_programs.txt".into(),
        }
    }
}

/// what a click on the settings page asks for, besides the plain switches
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    ModelChanged,
    SwitchChanged,
    OpenLearnedFile,
    ChooseLearnedFile,
    ForgetLearned,
    OpenExclusionsFile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Type,
    Settings,
    About,
}

/// Keymind's icon, flat and simple: a black rounded tile, a white arrow (Tab: take the suggestion) running into a red-pink
/// bar (the text cursor). While the engine is not ready the arrow and the bar are grey. The same picture is the tray
/// icon, the window icon and the program's icon, at any size (RGBA, `size` x `size`); it is drawn from a 32 x 32 design
/// by sampling 5 x 5 points per pixel, so every size is smooth.
pub fn app_icon_rgba(size: u32, online: bool) -> Vec<u8> {
    let tile = [0x11 as f32; 3];
    let (arrow, bar): ([f32; 3], [f32; 3]) = if online { ([255.0; 3], [255.0, 92.0, 138.0]) } else { ([0xA0 as f32, 0xA4 as f32, 0xB0 as f32], [0x5A as f32, 0x5F as f32, 0x6E as f32]) };
    // inside a rounded rectangle (x0, y0)-(x1, y1) with corner radius r
    let rr = |x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32| -> bool {
        if x < x0 || x >= x1 || y < y0 || y >= y1 {
            return false;
        }
        let dx = (x0 + r - x).max(x - (x1 - r)).max(0.0);
        let dy = (y0 + r - y).max(y - (y1 - r)).max(0.0);
        dx * dx + dy * dy <= r * r
    };
    // within `r` of the segment (ax, ay)-(bx, by): a line with round ends
    let near = |x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32, r: f32| -> bool {
        let (vx, vy, wx, wy) = (bx - ax, by - ay, x - ax, y - ay);
        let t = ((wx * vx + wy * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
        let (dx, dy) = (wx - t * vx, wy - t * vy);
        dx * dx + dy * dy <= r * r
    };
    // colour of the design at a point of the 32 x 32 plane (None: outside the tile)
    let at = |x: f32, y: f32| -> Option<[f32; 3]> {
        if !rr(x, y, 0.0, 0.0, 32.0, 32.0, 8.0) {
            return None;
        }
        if rr(x, y, 23.7, 9.0, 27.3, 23.0, 1.8) {
            return Some(bar);
        }
        let w = 1.8;
        if near(x, y, 8.0, 16.0, 21.0, 16.0, w) || near(x, y, 16.0, 10.5, 21.5, 16.0, w) || near(x, y, 21.5, 16.0, 16.0, 21.5, w) {
            return Some(arrow);
        }
        Some(tile)
    };
    let n = size.max(1) as usize;
    let mut px = vec![0u8; n * n * 4];
    const S: usize = 5;
    for py in 0..n {
        for pxl in 0..n {
            let (mut r, mut g, mut b, mut cover) = (0.0f32, 0.0f32, 0.0f32, 0u32);
            for sy in 0..S {
                for sx in 0..S {
                    let x = (pxl as f32 + (sx as f32 + 0.5) / S as f32) * 32.0 / n as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / S as f32) * 32.0 / n as f32;
                    if let Some(c) = at(x, y) {
                        r += c[0];
                        g += c[1];
                        b += c[2];
                        cover += 1;
                    }
                }
            }
            if cover > 0 {
                let i = (py * n + pxl) * 4;
                px[i] = (r / cover as f32).round() as u8;
                px[i + 1] = (g / cover as f32).round() as u8;
                px[i + 2] = (b / cover as f32).round() as u8;
                px[i + 3] = (cover * 255 / (S * S) as u32) as u8;
            }
        }
    }
    px
}

/// the tray icon: the app icon at 32 x 32 (RGBA, width, height)
pub fn tray_icon_rgba(online: bool) -> (Vec<u8>, u32, u32) {
    (app_icon_rgba(32, online), 32, 32)
}
