use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, Style, TextStyle, Visuals, vec2,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rgb(pub [u8; 3]);

impl Rgb {
    // Creates a color from 0xRRGGBB
    pub const fn hex(v: u32) -> Self {
        Rgb([(v >> 16) as u8, (v >> 8) as u8, v as u8])
    }
    // Converts to an egui color
    pub fn c(self) -> Color32 {
        Color32::from_rgb(self.0[0], self.0[1], self.0[2])
    }
    // Color as #rrggbb
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0[0], self.0[1], self.0[2])
    }
    // Parses #rrggbb
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('#');
        if s.len() != 6 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(s, 16).ok().map(Rgb::hex)
    }
}

impl Serialize for Rgb {
    // Saves a color as #rrggbb in JSON
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    // Reads a color from #rrggbb in JSON
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid color: {s:.16}")))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub background: Rgb,
    pub surface: Rgb,
    pub surface_alt: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub text_muted: Rgb,
    pub accent: Rgb,
    pub success: Rgb,
    pub warning: Rgb,
    pub danger: Rgb,
    pub font_scale: f32,
    pub corner_radius: f32,
    pub density: f32,
    pub show_size_bars: bool,
    pub show_descriptions: bool,
    pub system_font: bool,
}

impl Default for Theme {
    // Default theme (Graphite)
    fn default() -> Self {
        PRESETS[0].build()
    }
}

pub struct Preset {
    pub id: &'static str,
    colors: [u32; 10],
}

impl Preset {
    // Creates a full theme from a preset
    pub fn build(&self) -> Theme {
        let mut t = Theme {
            name: String::new(),
            background: Rgb::hex(0),
            surface: Rgb::hex(0),
            surface_alt: Rgb::hex(0),
            border: Rgb::hex(0),
            text: Rgb::hex(0),
            text_muted: Rgb::hex(0),
            accent: Rgb::hex(0),
            success: Rgb::hex(0),
            warning: Rgb::hex(0),
            danger: Rgb::hex(0),
            font_scale: 1.0,
            corner_radius: 8.0,
            density: 1.0,
            show_size_bars: true,
            show_descriptions: true,
            system_font: true,
        };
        self.apply_colors(&mut t);
        t
    }

    // Applies only the colors of a preset and keeps layout settings
    pub fn apply_colors(&self, t: &mut Theme) {
        let c = self.colors;
        t.name = self.id.to_string();
        t.background = Rgb::hex(c[0]);
        t.surface = Rgb::hex(c[1]);
        t.surface_alt = Rgb::hex(c[2]);
        t.border = Rgb::hex(c[3]);
        t.text = Rgb::hex(c[4]);
        t.text_muted = Rgb::hex(c[5]);
        t.accent = Rgb::hex(c[6]);
        t.success = Rgb::hex(c[7]);
        t.warning = Rgb::hex(c[8]);
        t.danger = Rgb::hex(c[9]);
    }
}

pub const PRESETS: &[Preset] = &[
    Preset { id: "graphite", colors: [0x1b1d22, 0x24272e, 0x2e323b, 0x3a3f4b, 0xe9ebf0, 0x9aa1ae, 0x5b8cff, 0x3ccf7e, 0xf2b84b, 0xef5350] },
    Preset { id: "classic",  colors: [0x2b2b2b, 0x383838, 0x3c3c3c, 0x4a4a4a, 0xffffff, 0x888888, 0x4a90e2, 0x50c878, 0xf0ad4e, 0xe74c3c] },
    Preset { id: "light",    colors: [0xf2f3f6, 0xffffff, 0xeceef3, 0xd5d9e1, 0x1d2129, 0x5f6774, 0x2f6fec, 0x1b8a52, 0xa86a12, 0xd23a3a] },
    Preset { id: "midnight", colors: [0x0e1322, 0x151c31, 0x1d2640, 0x2a3554, 0xe3e8f7, 0x8c97b6, 0x19c3d3, 0x35d0a0, 0xffc85c, 0xff5c7a] },
    Preset { id: "amber",    colors: [0x1b1713, 0x25201a, 0x312a21, 0x43392d, 0xf2e9dc, 0xab9e8c, 0xff9a2e, 0x8bc34a, 0xffcf4a, 0xff5a4a] },
    Preset { id: "forest",   colors: [0x131a16, 0x1a231e, 0x232f28, 0x2f3e35, 0xe3efe7, 0x8fa597, 0x4cc38a, 0x6ee7a8, 0xe9c46a, 0xe76f51] },
    Preset { id: "contrast", colors: [0x000000, 0x0b0b0b, 0x1a1a1a, 0xffffff, 0xffffff, 0xd6d6d6, 0xffd400, 0x00ff7f, 0xffb000, 0xff4d4d] },
];

pub const CUSTOM_ID: &str = "custom";

impl Theme {
    // Clamps all values to valid ranges and migrates old preset names
    pub fn sanitize(&mut self) {
        // Clamps a value, replaces NaN and infinity with the default
        fn fix(v: f32, min: f32, max: f32, def: f32) -> f32 {
            if v.is_finite() { v.clamp(min, max) } else { def }
        }
        self.font_scale = fix(self.font_scale, 0.8, 1.6, 1.0);
        self.corner_radius = fix(self.corner_radius, 0.0, 16.0, 8.0);
        self.density = fix(self.density, 0.7, 1.4, 1.0);
        self.name = self.name.chars().filter(|c| !c.is_control()).take(40).collect();

        let migrated = match self.name.as_str() {
            "Graphit" => Some("graphite"),
            "Klassisch" => Some("classic"),
            "Hell" => Some("light"),
            "Mitternacht" => Some("midnight"),
            "Bernstein" => Some("amber"),
            "Wald" => Some("forest"),
            "Hoher Kontrast" => Some("contrast"),
            "Eigenes" | "" => Some(CUSTOM_ID),
            _ => None,
        };
        if let Some(id) = migrated {
            self.name = id.into();
        }
    }

    // Returns whether the background is dark
    pub fn is_dark(&self) -> bool {
        luminance(self.background) < 0.45
    }

    // Readable text color on a filled area
    pub fn on(&self, fill: Rgb) -> Color32 {
        if luminance(fill) > 0.55 { Color32::from_rgb(16, 16, 20) } else { Color32::WHITE }
    }

    // Corner radius as egui type
    pub fn radius(&self) -> CornerRadius {
        CornerRadius::same(self.corner_radius.round() as u8)
    }

    // Scales a spacing value by the density setting
    pub fn px(&self, v: f32) -> f32 {
        v * self.density
    }
}

// Perceived brightness of a color (0..1)
fn luminance(c: Rgb) -> f32 {
    let [r, g, b] = c.0;
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.0
}

// Blends two colors
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.0[0], b.0[0]), l(a.0[1], b.0[1]), l(a.0[2], b.0[2]))
}

// Color with transparency
pub fn alpha(c: Rgb, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], (a.clamp(0.0, 1.0) * 255.0) as u8)
}

pub const SEMIBOLD: &str = "semibold";

// Font for headings
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

// Applies the theme to the egui style
pub fn apply(ctx: &egui::Context, t: &Theme) {
    let s = t.font_scale;
    let d = t.density;
    let r = t.radius();

    let mut style = Style {
        visuals: if t.is_dark() { Visuals::dark() } else { Visuals::light() },
        ..Style::default()
    };

    style.text_styles = [
        (TextStyle::Small, FontId::proportional(12.0 * s)),
        (TextStyle::Body, FontId::proportional(14.5 * s)),
        (TextStyle::Button, FontId::proportional(14.5 * s)),
        (TextStyle::Heading, semibold(20.0 * s)),
        (TextStyle::Monospace, FontId::monospace(13.0 * s)),
    ]
    .into();

    let sp = &mut style.spacing;
    sp.item_spacing = vec2(8.0, 6.0) * d;
    sp.button_padding = vec2(12.0 * d, 5.0 * d + 1.0);
    sp.interact_size.y = (22.0 * d * s.max(1.0)).max(18.0);
    sp.window_margin = Margin::same((16.0 * d) as i8);
    sp.menu_margin = Margin::same((6.0 * d) as i8);
    sp.icon_width = 16.0 * s;
    sp.icon_width_inner = 9.0 * s;
    sp.icon_spacing = 6.0;
    sp.slider_width = 150.0;
    sp.combo_width = 150.0;

    let v = &mut style.visuals;
    v.panel_fill = t.background.c();
    v.window_fill = t.surface.c();
    v.window_stroke = Stroke::new(1.0, t.border.c());
    v.window_corner_radius = CornerRadius::same((t.corner_radius + 4.0).min(20.0) as u8);
    v.menu_corner_radius = r;
    v.window_shadow = Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(90) };
    v.popup_shadow = Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(70) };
    v.extreme_bg_color = mix(t.surface_alt, t.background, 0.45);
    v.text_edit_bg_color = Some(mix(t.surface_alt, t.background, 0.45));
    v.faint_bg_color = mix(t.surface, t.surface_alt, 0.5);
    v.hyperlink_color = t.accent.c();
    v.warn_fg_color = t.warning.c();
    v.error_fg_color = t.danger.c();
    v.weak_text_color = Some(t.text_muted.c());
    v.selection.bg_fill = alpha(t.accent, 0.55);
    v.selection.stroke = Stroke::new(1.0, t.accent.c());
    v.text_cursor.stroke = Stroke::new(2.0, t.accent.c());
    v.slider_trailing_fill = true;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.surface.c();
    w.noninteractive.weak_bg_fill = t.surface.c();
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.border.c());
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.text.c());
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = t.surface_alt.c();
    w.inactive.weak_bg_fill = t.surface_alt.c();
    w.inactive.bg_stroke = Stroke::new(1.0, t.border.c());
    w.inactive.fg_stroke = Stroke::new(1.5, t.text.c());
    w.inactive.corner_radius = r;

    w.hovered.bg_fill = mix(t.surface_alt, t.accent, 0.22);
    w.hovered.weak_bg_fill = mix(t.surface_alt, t.accent, 0.16);
    w.hovered.bg_stroke = Stroke::new(1.0, mix(t.border, t.accent, 0.7));
    w.hovered.fg_stroke = Stroke::new(1.5, t.text.c());
    w.hovered.corner_radius = r;
    w.hovered.expansion = 1.0;

    w.active.bg_fill = mix(t.surface_alt, t.accent, 0.35);
    w.active.weak_bg_fill = mix(t.surface_alt, t.accent, 0.3);
    w.active.bg_stroke = Stroke::new(1.0, t.accent.c());
    w.active.fg_stroke = Stroke::new(2.0, t.text.c());
    w.active.corner_radius = r;
    w.active.expansion = 1.0;

    w.open = w.hovered;

    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
    ctx.set_theme(egui::ThemePreference::Dark);
}

// Loads the fonts (optionally Segoe UI)
pub fn apply_fonts(ctx: &egui::Context, use_system: bool) {
    use std::sync::Arc;
    let mut fonts = egui::FontDefinitions::default();
    let base_prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut semibold_family = base_prop.clone();

    if use_system
        && let Some((regular, bold)) = load_system_fonts() {
            fonts.font_data.insert("sys-regular".into(), Arc::new(egui::FontData::from_owned(regular)));
            let mut prop = base_prop.clone();
            prop.insert(0, "sys-regular".into());
            fonts.families.insert(FontFamily::Proportional, prop.clone());
            semibold_family = prop;
            if let Some(b) = bold {
                fonts.font_data.insert("sys-semibold".into(), Arc::new(egui::FontData::from_owned(b)));
                semibold_family.insert(0, "sys-semibold".into());
            }
        }
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), semibold_family);
    ctx.set_fonts(fonts);
}

// Returns whether Segoe UI is installed
pub fn system_font_available() -> bool {
    system_font_dir().is_some_and(|d| d.join("segoeui.ttf").is_file())
}

// Windows fonts folder
fn system_font_dir() -> Option<std::path::PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let windir = std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot"))?;
    Some(std::path::PathBuf::from(windir).join("Fonts"))
}

// Reads Segoe UI regular and semibold with a size limit
fn load_system_fonts() -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    const MAX: u64 = 40 * 1024 * 1024;
    let dir = system_font_dir()?;
    let read = |name: &str| -> Option<Vec<u8>> {
        let p = dir.join(name);
        let len = std::fs::metadata(&p).ok()?.len();
        if len == 0 || len > MAX {
            return None;
        }
        std::fs::read(p).ok()
    };
    let regular = read("segoeui.ttf")?;
    let bold = read("seguisb.ttf").or_else(|| read("segoeuib.ttf"));
    Some((regular, bold))
}
