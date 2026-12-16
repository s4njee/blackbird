//! Themes (plan E3.2): the design's Navy palette as the default, plus mkit's themes.
//!
//! The UI reads colors from [`Palette`], which extends mkit's semantic tokens with the few
//! the design adds (zebra rows, the selection bar, accent-bright, row dividers).
//!
//! The accent colour is a separate choice ([`Accent`]), as in XXplorer: Plasma's, the
//! theme's own, or one of XXplorer's swatches or any colour code. Graphite, the grey, is the
//! default.

use gpui::{App, Global, Hsla, Rgba, WindowAppearance, rgb};
use mkit::core::theme::{self as mk, Theme};
use serde::{Deserialize, Serialize};

// Generated for both consoles; the desktop selects in XXplorer's grey, not the web's indigo.
#[allow(dead_code)]
mod console_tokens;

/// The theme the user picked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeChoice {
    /// The design's navy palette.
    Navy,
    /// Blackbird: the web console's palette and indigo accent (serialized as
    /// "console", its earlier name).
    #[default]
    Console,
    ShadcnDark,
    ShadcnLight,
    Dark,
    Light,
    HighContrast,
    /// Navy when the system is dark, mkit Light when it is light.
    System,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 8] = [
        ThemeChoice::Console,
        ThemeChoice::Navy,
        ThemeChoice::ShadcnDark,
        ThemeChoice::ShadcnLight,
        ThemeChoice::Dark,
        ThemeChoice::Light,
        ThemeChoice::HighContrast,
        ThemeChoice::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemeChoice::Navy => "Navy",
            ThemeChoice::Console => "Blackbird",
            ThemeChoice::ShadcnDark => "shadcn dark",
            ThemeChoice::ShadcnLight => "shadcn light",
            ThemeChoice::Dark => "Dark",
            ThemeChoice::Light => "Light",
            ThemeChoice::HighContrast => "High contrast",
            ThemeChoice::System => "Follow system",
        }
    }
}

/// Where the accent colour comes from, as in XXplorer's Settings › Appearance. Written in
/// `state.json` as `"plasma"`, `"theme"` or `"#rrggbb"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Accent {
    /// Plasma's accent colour (System Settings › Colours), when there is one; the theme's
    /// otherwise.
    Plasma,
    /// The theme's own.
    Theme,
    /// A swatch, or a colour code typed in Settings.
    Custom([u8; 3]),
}

/// XXplorer's swatches (macOS's set, tuned to read on light and dark backgrounds).
pub const PRESETS: [(&str, [u8; 3]); 8] = [
    ("Blue", [0x34, 0x78, 0xf6]),
    ("Purple", [0x9b, 0x59, 0xd0]),
    ("Pink", [0xe0, 0x56, 0x9e]),
    ("Red", [0xe5, 0x48, 0x4d]),
    ("Orange", [0xf0, 0x8c, 0x2c]),
    ("Yellow", [0xe7, 0xb4, 0x16]),
    ("Green", [0x3f, 0xa9, 0x4f]),
    ("Graphite", [0x8e, 0x8e, 0x93]),
];

impl Default for Accent {
    fn default() -> Self {
        Self::GRAPHITE
    }
}

impl Accent {
    /// XXplorer's grey, the default.
    pub const GRAPHITE: Accent = Accent::Custom([0x8e, 0x8e, 0x93]);
    /// The choices the Settings chips offer; `Custom` stands for any colour.
    pub const KINDS: [Accent; 3] = [Accent::Plasma, Accent::Theme, Accent::GRAPHITE];

    pub fn token(self) -> String {
        match self {
            Accent::Plasma => "plasma".into(),
            Accent::Theme => "theme".into(),
            Accent::Custom([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}"),
        }
    }

    pub fn from_token(token: &str) -> Option<Accent> {
        match token.trim() {
            "plasma" => Some(Accent::Plasma),
            "theme" => Some(Accent::Theme),
            other => parse_hex(other).map(Accent::Custom),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Accent::Plasma => "Plasma",
            Accent::Theme => "Theme",
            Accent::Custom(_) => "Custom",
        }
    }

    /// The same kind of choice (any two custom colours are).
    pub fn same_kind(self, other: Accent) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    /// The colour to paint with, None for the theme's own.
    pub fn colour(self) -> Option<[u8; 3]> {
        match self {
            Accent::Plasma => plasma_accent(),
            Accent::Theme => None,
            Accent::Custom(c) => Some(c),
        }
    }
}

impl TryFrom<String> for Accent {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Accent::from_token(&s).ok_or_else(|| format!("not an accent: {s:?}"))
    }
}

impl From<Accent> for String {
    fn from(a: Accent) -> String {
        a.token()
    }
}

/// `#rrggbb` (or `rrggbb`, or `#rgb`).
pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().trim_start_matches('#');
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let hex = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => hex.to_owned(),
        _ => return None,
    };
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// Plasma's accent colour from `kdeglobals`: `[General] AccentColor`, else the colour
/// scheme's selection colour (what Plasma uses when the accent comes from the scheme), as
/// XXplorer reads it. None outside Plasma.
pub fn plasma_accent() -> Option<[u8; 3]> {
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))?;
    let text = std::fs::read_to_string(dir.join("kdeglobals")).ok()?;
    kde_accent(&text)
}

fn kde_accent(kdeglobals: &str) -> Option<[u8; 3]> {
    let get = |group: &str, key: &str| {
        let mut current = "";
        kdeglobals.lines().find_map(|line| {
            let line = line.trim();
            if let Some(g) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                current = g;
                return None;
            }
            let (k, v) = line.split_once('=')?;
            (current == group && k.trim() == key).then(|| v.trim().to_owned())
        })
    };
    let rgb = |v: String| {
        let mut parts = v.split(',').map(|p| p.trim().parse::<u8>().ok());
        Some([parts.next()??, parts.next()??, parts.next()??])
    };
    get("General", "AccentColor")
        .and_then(rgb)
        .or_else(|| get("Colors:Selection", "BackgroundNormal").and_then(rgb))
}

/// Colors the UI paints with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub background: Hsla,
    /// The detail pane and other panels.
    pub surface: Hsla,
    pub zebra: Hsla,
    pub hover: Hsla,
    pub control_hover: Hsla,
    pub border: Hsla,
    /// Lines between table rows.
    pub divider: Hsla,
    pub input_border: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    /// Quiet numbers (queue positions, idle rates).
    pub text_dim: Hsla,
    /// Selection and pressed fills.
    pub accent: Hsla,
    pub accent_text: Hsla,
    /// Downloading status text, chart lines and other accent-coloured text.
    pub accent_bright: Hsla,
    /// Downloading: status text, down rates and their charts. The theme's own accent,
    /// whatever accent is picked, so downloads never look like errors (a red accent) or idle
    /// text (grey).
    pub rate_down: Hsla,
    /// Primary buttons and checked boxes.
    pub accent_fill: Hsla,
    /// Text and marks drawn on `accent_fill`.
    pub text_on_accent: Hsla,
    /// Progress bar fill while downloading.
    pub progress: Hsla,
    pub focus: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    /// Progress bar tracks.
    pub track: Hsla,
    /// Pieces of a completed torrent in the piece map.
    pub seeded: Hsla,
    /// The source list's background (frame 2a).
    pub sidebar: Hsla,
    /// The toolbar's background.
    pub toolbar: Hsla,
    /// Upload rates and the "up" label tone.
    pub rate_up: Hsla,
    /// The violet label tone.
    pub label_apps: Hsla,
}

/// The active theme, a GPUI global.
#[derive(Debug, Clone, Copy)]
pub struct AppTheme {
    pub choice: ThemeChoice,
    pub name: &'static str,
    pub dark: bool,
    pub palette: Palette,
}

impl Global for AppTheme {}

fn h(c: Rgba) -> Hsla {
    c.into()
}

/// `a` blended towards `b` by `t` (opaque).
pub fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    h(Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    })
}

/// The design's navy palette (`Main.dc.html`).
pub fn navy() -> Palette {
    Palette {
        background: h(rgb(0x182a4b)),
        surface: h(rgb(0x152442)),
        zebra: h(rgb(0x1b2e50)),
        hover: h(rgb(0x223860)),
        control_hover: h(rgb(0x263e68)),
        border: h(rgb(0x29436e)),
        divider: h(rgb(0x1f3357)),
        input_border: h(rgb(0x324e7c)),
        text: h(rgb(0xfafafa)),
        text_muted: h(rgb(0xa9aed6)),
        text_dim: h(rgb(0x8a93bf)),
        accent: h(rgb(0x032360)),
        accent_text: h(rgb(0xfafafa)),
        accent_bright: h(rgb(0x7fa8ff)),
        rate_down: h(rgb(0x7fa8ff)),
        accent_fill: h(rgb(0x7fa8ff)),
        text_on_accent: h(rgb(0x182a4b)),
        progress: h(rgb(0x7fa8ff)),
        focus: h(rgb(0xa3a3a3)),
        success: h(rgb(0x4ade80)),
        warning: h(rgb(0xfacc15)),
        danger: h(rgb(0xf87171)),
        track: h(rgb(0x29436e)),
        seeded: h(rgb(0x2f7a4c)),
        sidebar: h(rgb(0x152442)),
        toolbar: h(rgb(0x162746)),
        rate_up: h(rgb(0x67e8f9)),
        label_apps: h(rgb(0xc4b5fd)),
    }
}

/// Blackbird: the palette generated from the shared design tokens.
fn console() -> Palette {
    use console_tokens as t;

    Palette {
        background: h(rgb(t::BACKGROUND)),
        surface: h(rgb(t::SURFACE)),
        zebra: h(rgb(t::ZEBRA)),
        hover: h(rgb(t::HOVER)),
        control_hover: h(rgb(t::CONTROL_HOVER)),
        border: h(rgb(t::BORDER)),
        divider: h(rgb(t::DIVIDER)),
        input_border: h(rgb(t::INPUT_BORDER)),
        text: h(rgb(t::TEXT)),
        text_muted: h(rgb(t::TEXT_MUTED)),
        text_dim: h(rgb(t::TEXT_DIM)),
        // XXplorer Dark (OpenCode): a selected row is white at 10 % over what is beneath, in
        // primary text.
        accent: gpui::white().opacity(0.10),
        accent_text: h(rgb(t::TEXT)),
        accent_bright: h(rgb(t::ACCENT_BRIGHT)),
        rate_down: h(rgb(t::ACCENT_BRIGHT)),
        accent_fill: h(rgb(t::ACCENT_FILL)),
        text_on_accent: h(rgb(t::TEXT_ON_ACCENT)),
        progress: h(rgb(t::PROGRESS)),
        focus: h(rgb(t::FOCUS)),
        success: h(rgb(t::SUCCESS)),
        warning: h(rgb(t::WARNING)),
        danger: h(rgb(t::DANGER)),
        track: h(rgb(t::TRACK)),
        seeded: h(rgb(t::SEEDED)),
        sidebar: h(rgb(t::SIDEBAR)),
        toolbar: h(rgb(t::TOOLBAR)),
        rate_up: h(rgb(t::RATE_UP)),
        label_apps: h(rgb(t::LABEL_APPS)),
    }
}

/// Nudge `c`'s lightness (keeping hue) until it reaches 4.5:1 on every ground.
fn readable(c: Hsla, grounds: &[Hsla], light_ground: bool) -> Hsla {
    let mut c = c;
    for _ in 0..100 {
        if grounds.iter().all(|g| contrast(c, *g) >= 4.5) {
            break;
        }
        c.l = if light_ground {
            (c.l - 0.01).max(0.0)
        } else {
            (c.l + 0.01).min(1.0)
        };
    }
    c
}

/// Extend an mkit theme with the design's extra tokens.
fn from_mkit(t: &Theme) -> Palette {
    let c = t.colors;
    let (bg, text) = (h(c.background), h(c.text));
    let light = bg.l > 0.5;
    let zebra = mix(bg, text, if light { 0.015 } else { 0.035 });
    let sidebar = mix(bg, text, if light { 0.03 } else { 0.04 });
    let grounds = [bg, h(c.surface), zebra, sidebar];
    let fix = |c: Rgba| readable(h(c), &grounds, light);
    Palette {
        background: bg,
        surface: h(c.surface),
        zebra,
        hover: mix(bg, text, if light { 0.06 } else { 0.08 }),
        control_hover: h(c.elevated_surface),
        border: h(c.border),
        divider: mix(bg, h(c.border), 0.5),
        input_border: h(c.border),
        text,
        text_muted: fix(c.text_muted),
        text_dim: fix(c.text_muted),
        accent: h(c.accent),
        accent_text: h(c.accent_text),
        accent_bright: fix(c.focus),
        rate_down: fix(c.focus),
        accent_fill: fix(c.focus),
        text_on_accent: bg,
        progress: fix(c.focus),
        focus: h(c.focus),
        success: fix(c.success),
        warning: fix(c.warning),
        danger: fix(c.danger),
        track: mix(bg, text, 0.15),
        seeded: h(c.success),
        sidebar,
        toolbar: mix(bg, text, if light { 0.015 } else { 0.02 }),
        rate_up: readable(h(rgb(0x22d3ee)), &grounds, light),
        label_apps: readable(h(rgb(0xa78bfa)), &grounds, light),
    }
}

impl AppTheme {
    /// Resolve a choice; `system_dark` decides [`ThemeChoice::System`].
    pub fn resolve(choice: ThemeChoice, system_dark: bool) -> Self {
        let (name, dark, palette) = match choice {
            ThemeChoice::Navy => ("Navy", true, navy()),
            ThemeChoice::Console => ("Console", true, console()),
            ThemeChoice::System if system_dark => ("Navy", true, navy()),
            ThemeChoice::System | ThemeChoice::Light => ("Light", false, from_mkit(&mk::LIGHT)),
            ThemeChoice::ShadcnDark => ("shadcn dark", true, from_mkit(&mk::SHADCN_DARK)),
            ThemeChoice::ShadcnLight => ("shadcn light", false, from_mkit(&mk::SHADCN_LIGHT)),
            ThemeChoice::Dark => ("Dark", true, from_mkit(&mk::DARK)),
            ThemeChoice::HighContrast => ("High contrast", true, from_mkit(&mk::HIGH_CONTRAST)),
        };
        AppTheme {
            choice,
            name,
            dark,
            palette,
        }
    }

    /// With an accent colour instead of the theme's: highlights, focus rings, primary buttons
    /// and checked boxes take it, readable on every ground. Selected rows stay XXplorer's grey
    /// in Blackbird's theme, and take a tint of the colour in the others. High contrast keeps
    /// its own.
    pub fn with_accent(mut self, accent: Accent) -> Self {
        let Some([r, g, b]) = accent.colour() else {
            return self;
        };
        if self.choice == ThemeChoice::HighContrast {
            return self;
        }
        let p = &mut self.palette;
        let colour = h(rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)));
        let light = !self.dark;
        let grounds = [p.background, p.surface, p.zebra, p.sidebar, p.toolbar];
        let bright = readable(colour, &grounds, light);
        p.accent_bright = bright;
        p.focus = bright;
        p.accent_fill = colour;
        p.text_on_accent = text_on(colour);
        if self.choice != ThemeChoice::Console {
            p.accent = mix(p.background, colour, if light { 0.18 } else { 0.30 });
            p.accent_text = p.text;
        }
        self
    }

    /// The mkit theme to install for mkit components (text fields, menus) to match, with
    /// the design's density: 28 px controls and 12 px body text.
    pub fn mkit(&self) -> Theme {
        let mut t = self.mkit_base();
        t.controls.medium = 28.0;
        t.typography.body = 12.0;
        t.typography.body_emphasis = 12.0;
        t
    }

    fn mkit_base(&self) -> Theme {
        match self.choice {
            ThemeChoice::ShadcnLight => mk::SHADCN_LIGHT,
            ThemeChoice::Light => mk::LIGHT,
            ThemeChoice::System if !self.dark => mk::LIGHT,
            ThemeChoice::Dark => mk::DARK,
            ThemeChoice::HighContrast => mk::HIGH_CONTRAST,
            _ => {
                // Blend mkit's dark components with the active palette.
                let mut t = mk::SHADCN_DARK;
                let p = self.palette;
                t.colors.background = p.background.to_rgb();
                t.colors.surface = p.surface.to_rgb();
                t.colors.elevated_surface = p.control_hover.to_rgb();
                t.colors.text = p.text.to_rgb();
                t.colors.text_muted = p.text_muted.to_rgb();
                t.colors.border = p.border.to_rgb();
                t.colors.accent = p.accent_fill.to_rgb();
                t.colors.accent_text = p.text_on_accent.to_rgb();
                t.colors.focus = if self.choice == ThemeChoice::Console {
                    p.focus.to_rgb()
                } else {
                    p.accent_bright.to_rgb()
                };
                t
            }
        }
    }
}

/// Black or white, whichever reads better on `c`.
fn text_on(c: Hsla) -> Hsla {
    let (black, white) = (h(rgb(0x000000)), h(rgb(0xffffff)));
    if contrast(black, c) >= contrast(white, c) {
        black
    } else {
        white
    }
}

/// Install a theme with an accent (and the matching mkit theme) and redraw.
pub fn apply(choice: ThemeChoice, accent: Accent, appearance: WindowAppearance, cx: &mut App) {
    let dark = matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    let theme = AppTheme::resolve(choice, dark).with_accent(accent);
    mk::set_theme(cx, theme.mkit());
    cx.set_global(theme);
    cx.refresh_windows();
}

pub fn palette(cx: &App) -> Palette {
    cx.global::<AppTheme>().palette
}

/// WCAG 2 contrast ratio between two opaque colors.
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    fn lum(c: Hsla) -> f32 {
        let c = c.to_rgb();
        let ch = |v: f32| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
    }
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `c` painted over the opaque `ground`.
    fn over(c: Hsla, ground: Hsla) -> Hsla {
        let alpha = c.a;
        mix(ground, Hsla { a: 1.0, ..c }, alpha)
    }

    /// Every accent the Settings offer, plus the theme's own.
    fn accents() -> Vec<Accent> {
        let mut all = vec![Accent::Theme];
        all.extend(PRESETS.iter().map(|(_, c)| Accent::Custom(*c)));
        all
    }

    /// E3.2: all text meets 4.5:1 in every theme and accent, on every ground it is drawn on.
    #[test]
    fn text_contrast_in_every_theme() {
        for choice in ThemeChoice::ALL {
            for system_dark in [true, false] {
                for accent in accents() {
                    let t = AppTheme::resolve(choice, system_dark).with_accent(accent);
                    let name = format!("{} with {}", t.name, accent.token());
                    let p = t.palette;
                    let grounds = [
                        ("background", p.background),
                        ("surface", p.surface),
                        ("zebra", p.zebra),
                        ("sidebar", p.sidebar),
                        ("toolbar", p.toolbar),
                    ];
                    let texts = [
                        ("text", p.text),
                        ("text_muted", p.text_muted),
                        ("text_dim", p.text_dim),
                        ("success", p.success),
                        ("warning", p.warning),
                        ("danger", p.danger),
                        ("accent_bright", p.accent_bright),
                        ("rate_down", p.rate_down),
                        ("rate_up", p.rate_up),
                        ("label_apps", p.label_apps),
                    ];
                    for (gn, g) in grounds {
                        for (tn, tc) in texts {
                            let r = contrast(tc, g);
                            assert!(r >= 4.5, "{name}: {tn} on {gn} is {r:.2}:1");
                        }
                        // Selected rows paint accent_text on the accent fill, over this ground.
                        let fill = over(p.accent, g);
                        let r = contrast(p.accent_text, fill);
                        assert!(r >= 4.5, "{name}: accent_text on accent over {gn} is {r:.2}:1");
                    }
                    let r = contrast(p.text_on_accent, p.accent_fill);
                    assert!(r >= 4.5, "{name}: text_on_accent on accent_fill is {r:.2}:1");
                }
            }
        }
    }

    /// Blackbird's theme selects in XXplorer Dark's grey whatever the accent; Graphite is the
    /// default accent.
    #[test]
    fn xxplorer_grey() {
        assert_eq!(Accent::default().token(), "#8e8e93");
        for accent in accents() {
            let p = AppTheme::resolve(ThemeChoice::Console, true)
                .with_accent(accent)
                .palette;
            assert_eq!(p.accent, gpui::white().opacity(0.10));
            assert_eq!(p.accent_text, p.text);
        }
    }

    #[test]
    fn accent_tokens() {
        for accent in accents().into_iter().chain([Accent::Plasma]) {
            assert_eq!(Accent::from_token(&accent.token()), Some(accent));
        }
        assert_eq!(parse_hex("#E5484D"), Some([0xe5, 0x48, 0x4d]));
        assert_eq!(parse_hex("fff"), Some([0xff, 0xff, 0xff]));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#gg0000"), None);
        let json = serde_json::to_string(&Accent::GRAPHITE).unwrap();
        assert_eq!(json, "\"#8e8e93\"");
        assert!(serde_json::from_str::<Accent>("\"mauve\"").is_err());
    }

    #[test]
    fn plasma_accent_from_kdeglobals() {
        let picked = "[General]\nAccentColor=233,61,100\n[Colors:Selection]\nBackgroundNormal=1,2,3\n";
        assert_eq!(kde_accent(picked), Some([233, 61, 100]));
        let scheme = "[Colors:Selection]\nBackgroundNormal=61,174,233\n";
        assert_eq!(kde_accent(scheme), Some([61, 174, 233]));
        assert_eq!(kde_accent("[General]\nfont=Noto Sans,10\n"), None);
    }

    #[test]
    fn system_follows_appearance() {
        assert_eq!(AppTheme::resolve(ThemeChoice::System, true).name, "Navy");
        assert_eq!(AppTheme::resolve(ThemeChoice::System, false).name, "Light");
    }
}
