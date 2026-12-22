//! Colors for the « Verre » look: the theme's colors (see `crate::theme`) as GPUI takes them, and the
//! panes' glass, tinted with the theme.

use ecolor::Color32;
use gpui::{Hsla, Rgba};

use crate::theme::Theme;

/// A theme color as GPUI takes it.
pub fn hsla(c: Color32) -> Hsla {
    Rgba { r: c.r() as f32 / 255.0, g: c.g() as f32 / 255.0, b: c.b() as f32 / 255.0, a: c.a() as f32 / 255.0 }.into()
}

/// The same color, `alpha` opaque.
pub fn with_alpha(c: Color32, alpha: f32) -> Hsla {
    let mut h = hsla(c);
    h.a = alpha;
    h
}

/// `0xRRGGBB` at `alpha`.
pub fn hex(v: u32, alpha: f32) -> Hsla {
    Rgba { r: ((v >> 16) & 0xff) as f32 / 255.0, g: ((v >> 8) & 0xff) as f32 / 255.0, b: (v & 0xff) as f32 / 255.0, a: alpha }.into()
}

/// What the glass is made of for a theme: the panes' tint, their edge, the text on them.
#[derive(Clone, Copy)]
pub struct Glass {
    /// Behind everything, under the wallpaper's colors.
    pub base: Hsla,
    /// Islands, the dock, the header's capsules.
    pub panel: Hsla,
    /// A terminal pane, and the one in focus.
    pub pane: Hsla,
    pub pane_focused: Hsla,
    /// The thin light edge of a pane of glass.
    pub edge: Hsla,
    /// A light layer: a hovered row, a picked card.
    pub hover: Hsla,
    pub picked: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    /// Text on the accent.
    pub on_accent: Hsla,
    pub dark: bool,
    /// The Christmas theme: snow lies on the glass, frost in its corners (see `ui::winter`).
    pub snowy: bool,
    /// The Stranger Things theme: roots lie on the glass, the growth creeps in its corners, bulbs hang
    /// under the header (see `ui::upside`).
    pub upside: bool,
    /// The Obsidienne theme: opaque dark slabs, the light above them in the tab's color (see
    /// `ui::shell::pile`).
    pub obsidian: bool,
}

impl Glass {
    pub fn of(theme: &Theme) -> Self {
        let dark = theme.dark;
        // Light themes: frosted white glass on a pale wallpaper; dark ones: smoked glass.
        let (light, shade) = if dark { (0xffffff, theme.bg) } else { (0x000000, theme.bg) };
        // Christmas: frosted glass, its edge icy; Stranger Things: its edge lit red. Both: the
        // terminals a little darker, so that what is drawn behind them doesn't get in the text's way.
        let frost = theme.christmas;
        let upside = theme.stranger;
        let dim = frost || upside;
        if theme.obsidian {
            return Self {
                base: hex(0x0b0a0f, 1.0),
                panel: with_alpha(theme.chrome_bg, 0.78),
                pane: with_alpha(theme.bg, 0.92),
                pane_focused: with_alpha(theme.bg, 0.97),
                edge: hex(0xffffff, 0.09),
                hover: hex(0xffffff, 0.07),
                picked: hex(0xffffff, 0.14),
                text: hsla(theme.text),
                muted: hex(0xaaa4b8, 1.0),
                accent: hsla(theme.accent),
                on_accent: hex(0x121017, 1.0),
                dark,
                snowy: false,
                upside: false,
                obsidian: true,
            };
        }
        Self {
            base: if dark { with_alpha(theme.bg, 1.0) } else { hex(0xeef0f6, 1.0) },
            panel: with_alpha(theme.chrome_bg, if dark { 0.55 } else { 0.62 }),
            pane: with_alpha(shade, if dim { 0.62 } else if dark { 0.52 } else { 0.70 }),
            pane_focused: with_alpha(shade, if dim { 0.80 } else if dark { 0.74 } else { 0.86 }),
            edge: if frost {
                hex(0xd4ecff, 0.22)
            } else if upside {
                hex(0xff5a64, 0.2)
            } else {
                hex(0xffffff, if dark { 0.12 } else { 0.7 })
            },
            hover: hex(light, if dark { 0.07 } else { 0.05 }),
            picked: hex(light, if dark { 0.13 } else { 0.08 }),
            text: hsla(theme.text),
            muted: hsla(theme.text_muted),
            accent: hsla(theme.accent),
            on_accent: if dark { hsla(theme.bg) } else { hex(0xffffff, 1.0) },
            dark,
            snowy: frost,
            upside,
            obsidian: false,
        }
    }
}

/// The wallpaper's color spots: where (fractions of the window), how big, which color, how strong.
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub color: u32,
    pub alpha: f32,
}

/// The wallpapers behind the glass (Settings › Appearance).
pub const WALLPAPERS: [&str; 3] = ["aurore", "braise", "ocean"];

/// The Christmas theme's wallpaper, not offered in the list: the theme brings it (see `Look::new`).
pub const CHRISTMAS_WALLPAPER: &str = "noel";

/// The Obsidienne theme's, lit in the color following the colon ("obsidienne:9fd3e6"): the theme brings it.
pub const OBSIDIAN_WALLPAPER: &str = "obsidienne:";

/// The Obsidienne theme's wallpaper under a light of color `c`.
pub fn obsidian_wallpaper(c: Hsla) -> String {
    let c = c.to_rgb();
    let v = |x: f32| (x * 255.).round() as u8;
    format!("{OBSIDIAN_WALLPAPER}{:02x}{:02x}{:02x}", v(c.r), v(c.g), v(c.b))
}

/// The light of such a wallpaper.
pub fn obsidian_light(name: &str) -> Option<Hsla> {
    name.strip_prefix(OBSIDIAN_WALLPAPER).map(|c| hex(u32::from_str_radix(c, 16).unwrap_or(0x9fd3e6), 1.))
}

pub fn wallpaper(name: &str, dark: bool) -> [Spot; 3] {
    let k = if dark { 1.0 } else { 0.55 };
    let spot = |x, y, radius, color, alpha: f32| Spot { x, y, radius, color, alpha: alpha * k };
    match name {
        // A northern light in emerald, the ice blue of the night, the cranberry glow of the fires below.
        CHRISTMAS_WALLPAPER => [spot(0.14, 0.04, 700.0, 0x10b981, 0.42), spot(0.86, 0.10, 640.0, 0x1d6fd8, 0.36), spot(0.50, 1.12, 720.0, 0xe11d48, 0.34)],
        "braise" => [spot(0.10, 0.10, 640.0, 0xea580c, 0.50), spot(0.92, 0.22, 600.0, 0xdc2626, 0.42), spot(0.55, 1.08, 640.0, 0xf59e0b, 0.40)],
        "ocean" => [spot(0.12, 0.08, 620.0, 0x2563eb, 0.52), spot(0.90, 0.20, 600.0, 0x0ea5a4, 0.48), spot(0.58, 1.08, 640.0, 0x6366f1, 0.40)],
        _ => [spot(0.12, 0.08, 620.0, 0x7c3aed, 0.55), spot(0.92, 0.18, 600.0, 0x0ea5a4, 0.50), spot(0.60, 1.08, 620.0, 0xdb2777, 0.42)],
    }
}

/// Red, readable on the glass (a failure, a danger).
pub fn danger() -> Hsla {
    gpui::hsla(0., 0.85, 0.68, 1.)
}

/// Green, readable on the glass (done, connected).
pub fn success() -> Hsla {
    gpui::hsla(145. / 360., 0.6, 0.62, 1.)
}
