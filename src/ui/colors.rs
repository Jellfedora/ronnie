//! Colors for the « Verre » look: the theme's colors (see `crate::theme`) as GPUI takes them, and the
//! panes' glass, tinted with the theme.

use ecolor::Color32;
use gpui::{Hsla, Rgba};

use crate::theme::{Stone, Theme};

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
                base: hsla(stone_in(theme.stone, 0x0b0a0f)),
                panel: with_alpha(theme.chrome_bg, 0.78),
                pane: with_alpha(theme.bg, 0.92),
                pane_focused: with_alpha(theme.bg, 0.97),
                edge: hex(0xffffff, 0.09),
                hover: hex(0xffffff, 0.07),
                picked: hex(0xffffff, 0.14),
                text: hsla(theme.text),
                muted: hsla(stone_in(theme.stone, 0xaaa4b8)),
                accent: hsla(theme.accent),
                on_accent: hsla(stone_in(theme.stone, 0x121017)),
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

/// Dracula's stone, blue greys leaning to plum, by how light the shade of obsidian they stand for is (the
/// mean of its channels). The terminals' own background is Dracula's, as it is.
const DRACULA_STONE: [(f32, u32); 11] = [
    (0., 0x000000),
    (5., 0x14111f),
    (12., 0x201c30),
    (20., 0x282a36),
    (28., 0x35334a),
    (42., 0x4d4868),
    (60., 0x665f8c),
    (110., 0x8084bd),
    (170., 0xc3c4e2),
    (243., 0xf8f8f2),
    (255., 0xffffff),
];

/// The shade of `stone` standing for the obsidian's `shade`.
fn stone_in(stone: Stone, shade: u32) -> Color32 {
    let rgb = |c: u32| Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    if stone == Stone::Obsidian {
        return rgb(shade);
    }
    let level = ((shade >> 16 & 0xff) + (shade >> 8 & 0xff) + (shade & 0xff)) as f32 / 3.;
    let k = DRACULA_STONE.iter().skip(1).position(|(l, _)| level <= *l).unwrap_or(DRACULA_STONE.len() - 2);
    let ((from, a), (to, b)) = (DRACULA_STONE[k], DRACULA_STONE[k + 1]);
    crate::theme::mix(rgb(a), rgb(b), (level - from) / (to - from))
}

/// Whether the theme worn is cut in Dracula's stone (set by `Look::new`): what paints the slabs asks it
/// for each shade, far from any theme.
static DRACULA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn wear_stone(stone: Stone) {
    DRACULA.store(stone == Stone::Dracula, std::sync::atomic::Ordering::Relaxed);
}

pub fn stone_worn() -> Stone {
    if DRACULA.load(std::sync::atomic::Ordering::Relaxed) { Stone::Dracula } else { Stone::Obsidian }
}

/// A shade of the themes in 3D, written as the obsidian's, in the stone of the one worn.
pub fn stone(shade: u32) -> Hsla {
    hsla(stone_in(stone_worn(), shade))
}

/// What asks for a look without being a failure, in the themes in 3D: `amber`, or Dracula's violet (no
/// yellow there but the terminals').
pub fn notice(amber: Hsla) -> Hsla {
    if stone_worn() == Stone::Dracula { hex(0xbd93f9, 1.) } else { amber }
}

/// `stone`, as what is worked out pixel by pixel takes it.
pub fn stone_rgb(shade: u32) -> [f32; 3] {
    let c = stone_in(stone_worn(), shade);
    [c.r(), c.g(), c.b()].map(|v| v as f32 / 255.)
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

#[cfg(test)]
mod stone_tests {
    use super::*;

    #[test]
    fn the_stone_takes_the_themes_colors() {
        let c = |stone, shade| {
            let c = stone_in(stone, shade);
            (c.r(), c.g(), c.b())
        };
        assert_eq!(c(Stone::Obsidian, 0x2a2633), (0x2a, 0x26, 0x33));
        assert_eq!((c(Stone::Dracula, 0), c(Stone::Dracula, 0xffffff)), ((0, 0, 0), (255, 255, 255)));
        // The shades keep their order: what stood out still does.
        let light = |shade| { let (r, g, b) = c(Stone::Dracula, shade); r as u32 + g as u32 + b as u32 };
        let shades = [0x050408, 0x0b0a0f, 0x15121b, 0x1a1721, 0x2a2633, 0x3b3646, 0x696277, 0xaaa4b8, 0xf4f1f8];
        assert!(shades.windows(2).all(|w| light(w[0]) < light(w[1])));
    }
}
