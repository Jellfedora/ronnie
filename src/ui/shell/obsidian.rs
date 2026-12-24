//! What the Obsidienne theme is made of: near black, a cone of light falling from above in the tab's
//! color, dark stone lit along its top edge, keys sunk in it or raised from it, and the record of the
//! song playing, seen from a little above.
//!
//! What needs a perspective or a blur is worked out here once, as an image, and kept.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{BoxShadow, Div, FontWeight, Hsla, RenderImage, div, linear_color_stop, linear_gradient, point, prelude::*, px};

use super::with_alpha_hsla;
use crate::theme::Stone;
use crate::ui::colors::{Glass, hex, stone, stone_rgb, stone_worn};

/// The wide letters of its titles.
pub(super) const WIDE: &str = "Archivo Wide";

pub(super) fn mix(a: Hsla, b: Hsla, k: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    let v = |a: f32, b: f32| a + (b - a) * k;
    gpui::Rgba {
        r: v(a.r, b.r),
        g: v(a.g, b.g),
        b: v(a.b, b.b),
        a: v(a.a, b.a),
    }
    .into()
}

/// CSS's cubic-bezier(.2, .85, .2, 1): off at once, settling slowly.
pub(super) fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let curve = |a: f32, b: f32, s: f32| 3. * a * s * (1. - s) * (1. - s) + 3. * b * s * s * (1. - s) + s * s * s;
    let (mut low, mut high) = (0., 1.);
    for _ in 0..18 {
        let mid = (low + high) / 2.;
        if curve(0.2, 0.2, mid) < t { low = mid } else { high = mid }
    }
    curve(0.85, 1., (low + high) / 2.)
}

/// The light along the top edge of what is raised.
fn rim(light: Hsla, strength: f32, inset: f32) -> Div {
    let half = |angle: f32| {
        div().flex_1().h_full().bg(linear_gradient(
            angle,
            linear_color_stop(with_alpha_hsla(light, strength), 0.),
            linear_color_stop(with_alpha_hsla(light, strength * 0.45), 1.),
        ))
    };
    div().absolute().top_0().left(px(inset)).right(px(inset)).h(px(1.)).flex().child(half(270.)).child(half(90.))
}

/// A panel: a slab of stone.
pub(super) fn slab(g: &Glass) -> Div {
    div()
        .bg(linear_gradient(180., linear_color_stop(with_alpha_hsla(stone(0x26222e), 0.98), 0.), linear_color_stop(with_alpha_hsla(stone(0x141219), 0.98), 0.3)))
        .border_1()
        .border_color(hex(0xffffff, 0.08))
        .child(rim(g.accent, 0.8, 10.))
}

/// A trough the keys sit in.
pub(super) fn sunk() -> Div {
    div()
        .relative()
        .rounded(px(10.))
        .bg(hex(0x000000, 0.42))
        .child(
            div()
                .absolute()
                .top_0()
                .left(px(3.))
                .right(px(3.))
                .h(px(6.))
                .bg(linear_gradient(180., linear_color_stop(hex(0x000000, 0.55), 0.), linear_color_stop(hex(0x000000, 0.), 1.))),
        )
        .child(div().absolute().bottom_0().left(px(8.)).right(px(8.)).h(px(1.)).bg(hex(0xffffff, 0.08)))
}

/// A stroke of a letter's outline, in parts of its size, from the line it stands on: up is negative.
#[derive(Clone, Copy)]
pub(super) enum Stroke {
    Move((f32, f32)),
    Line((f32, f32)),
    Curve { by: (f32, f32), to: (f32, f32) },
    Cubic { from: (f32, f32), by: (f32, f32), to: (f32, f32) },
    Close,
}

/// The fonts whose letters are painted as shapes: the titles', the logo's.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Face {
    Wide,
    Logo,
}

pub(super) fn letter(c: char) -> Option<(f32, std::rc::Rc<Vec<Stroke>>)> {
    letter_in(Face::Wide, c)
}

/// A letter's outline and how far the next one is, to paint it in perspective; none: not in the font.
/// (Written as text, each letter is put on a whole row of pixels: they jump one after the other as the
/// line leans.)
pub(super) fn letter_in(face: Face, c: char) -> Option<(f32, std::rc::Rc<Vec<Stroke>>)> {
    type Letter = Option<(f32, std::rc::Rc<Vec<Stroke>>)>;
    struct Pen(f32, Vec<Stroke>);
    impl ttf_parser::OutlineBuilder for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.1.push(Stroke::Move((x * self.0, -y * self.0)));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.1.push(Stroke::Line((x * self.0, -y * self.0)));
        }
        fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
            self.1.push(Stroke::Curve { by: (x1 * self.0, -y1 * self.0), to: (x * self.0, -y * self.0) });
        }
        fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
            self.1.push(Stroke::Cubic { from: (x1 * self.0, -y1 * self.0), by: (x2 * self.0, -y2 * self.0), to: (x * self.0, -y * self.0) });
        }
        fn close(&mut self) {
            self.1.push(Stroke::Close);
        }
    }
    thread_local!(static LETTERS: RefCell<HashMap<(Face, char), Letter>> = Default::default());
    LETTERS.with_borrow_mut(|all| {
        all.entry((face, c))
            .or_insert_with(|| {
                let font = match face {
                    Face::Wide => crate::ui::WIDE_FONT,
                    Face::Logo => crate::ui::LOGO_FONT,
                };
                let face = ttf_parser::Face::parse(font, 0).ok()?;
                let id = face.glyph_index(c)?;
                let unit = 1. / face.units_per_em() as f32;
                let mut pen = Pen(unit, Vec::new());
                // (A space has no outline.)
                face.outline_glyph(id, &mut pen);
                Some((face.glyph_hor_advance(id)? as f32 * unit, std::rc::Rc::new(pen.1)))
            })
            .clone()
    })
}

/// Raises a key (or a row), lit along its top.
pub(super) fn raise<T: Styled + ParentElement>(d: T, light: Hsla) -> T {
    d.bg(linear_gradient(180., linear_color_stop(stone(0x3b3646), 0.), linear_color_stop(stone(0x27232f), 1.)))
        .text_color(hex(0xffffff, 1.))
        .shadow(vec![BoxShadow {
            color: hex(0x000000, 0.5),
            offset: point(px(0.), px(3.)),
            blur_radius: px(8.),
            spread_radius: px(0.),
        }])
        .child(rim(light, 0.75, 4.))
}

/// The key picked among others: raised; in Dracula's stone, a key of light.
pub(super) fn pick<T: Styled + ParentElement>(d: T, g: &Glass) -> T {
    match stone_worn() {
        Stone::Obsidian => raise(d, g.accent),
        Stone::Dracula => {
            let light = g.accent;
            d.bg(linear_gradient(180., linear_color_stop(mix(light, gpui::white(), 0.22), 0.), linear_color_stop(light, 0.55)))
                .text_color(g.on_accent)
                .shadow(vec![
                    BoxShadow { color: mix(light, gpui::black(), 0.5), offset: point(px(0.), px(3.)), blur_radius: px(0.), spread_radius: px(0.) },
                    BoxShadow { color: with_alpha_hsla(light, 0.45), offset: point(px(0.), px(5.)), blur_radius: px(14.), spread_radius: px(0.) },
                ])
                .child(rim(gpui::white(), 0.6, 4.))
        }
    }
}

/// What is drawn on such a key.
pub(super) fn on_pick(g: &Glass) -> Hsla {
    if stone_worn() == Stone::Dracula { g.on_accent } else { g.accent }
}

/// A thick button of light: its lower side shows.
pub(super) fn thick<T: Styled>(d: T, light: Hsla) -> T {
    d.bg(light).shadow(vec![BoxShadow {
        color: mix(light, gpui::black(), 0.55),
        offset: point(px(0.), px(3.)),
        blur_radius: px(0.),
        spread_radius: px(0.),
    }])
}

/// A dot glowing.
pub(super) fn dot(size: f32, color: Hsla, lit: bool) -> Div {
    let around = size * 1.4;
    div()
        .relative()
        .size(px(size))
        .flex_none()
        .when(lit, |d| {
            d.child(
                gpui::svg()
                    .path("icons/glow.svg")
                    .absolute()
                    .top(px(-around))
                    .left(px(-around))
                    .size(px(size + 2. * around))
                    .text_color(with_alpha_hsla(color, 0.8)),
            )
        })
        .child(div().absolute().size_full().rounded_full().bg(color))
}

/// The name, cut in relief, the light glowing behind it.
pub(super) fn logo(light: Hsla) -> Div {
    let letters = |top: f32, color: Hsla| {
        div()
            .absolute()
            .top(px(top))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .font_family("Metal Mania")
            .text_size(px(36.))
            .line_height(px(40.))
            .text_color(color)
            .child("Ronnie")
    };
    div()
        .relative()
        .w_full()
        .h(px(40.))
        .child(
            gpui::svg()
                .path("icons/glow.svg")
                .absolute()
                .top(px(-24.))
                .left(gpui::relative(0.5))
                .ml(px(-100.))
                .w(px(200.))
                .h(px(200.))
                .mt(px(-54.))
                .text_color(with_alpha_hsla(light, 0.30)),
        )
        .children([(4., 0x474153), (3., 0x696277), (2., 0x8f889e), (1., 0xb9b3c6), (0., 0xf4f1f8)].map(|(top, c)| letters(top, stone(c))))
}

/// A gauge of the header: its name, its value, a row of lamps, the last ones warm.
pub(super) fn gauge(label: &'static str, value: String, percent: f64, hot: Option<Hsla>) -> Div {
    const LAMPS: usize = 12;
    let lit = (percent / 100. * LAMPS as f64).round() as usize;
    div()
        .w(px(82.))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(5.))
        .text_size(px(12.))
        .line_height(px(14.))
        .child(
            div()
                .flex()
                .justify_between()
                .whitespace_nowrap()
                .child(div().text_color(stone(0xdcd8e4)).child(label))
                .child(div().font_weight(FontWeight::SEMIBOLD).when_some(hot, |d, c| d.text_color(c)).child(value)),
        )
        .child(div().flex().gap(px(2.)).h(px(7.)).children((0..LAMPS).map(move |i| {
            div().w(px(5.)).h_full().bg(match (i < lit, i < 7) {
                (true, true) => stone(0xeeebf3),
                (true, false) => if stone_worn() == Stone::Dracula { hex(0xff79c6, 1.) } else { hex(0xf3b35c, 1.) },
                _ => hex(0x000000, 0.5),
            })
        })))
}

/// The background's size, against the window's: it only fades, slowly.
const COARSE: f32 = 0.25;
type Backdrops = ((u32, u32), Vec<(f32, f32)>, Vec<(u32, image::RgbaImage)>);

/// The background: a cone of light from above, its reflection at the bottom (BGRA, as GPUI draws it). What
/// the light does is worked out once for a size, then only colored; the last colors are kept, to go from a
/// tab to another at once: their pixels, in a new image each time (GPUI crashes on one painted again after
/// it was dropped).
pub(super) fn backdrop(light: Hsla, w: f32, h: f32) -> Arc<RenderImage> {
    const KEPT: usize = 10;
    thread_local!(static LAST: RefCell<Option<Backdrops>> = const { RefCell::new(None) });
    let size = ((w * COARSE).max(1.) as u32, (h * COARSE).max(1.) as u32);
    let rgb = light.to_rgb();
    LAST.with_borrow_mut(|last| {
        if last.as_ref().is_none_or(|(s, ..)| *s != size) {
            *last = Some((size, shine(size), Vec::new()));
        }
        let (_, shine, images) = last.as_mut().unwrap();
        if let Some((_, image)) = images.iter().find(|(c, _)| *c == packed(rgb)) {
            return frozen(image.clone());
        }
        let (top, bottom) = ([21f32, 18., 28.], [11f32, 10., 15.]);
        // Dracula: the light falls through Ronnie's aurora.
        let aurora = (stone_worn() == Stone::Dracula).then(|| crate::ui::colors::wallpaper("aurore", true));
        let night = stone_rgb(0x131118).map(|v| v * 255.);
        let light = [rgb.r * 255., rgb.g * 255., rgb.b * 255.];
        let mut bytes = Vec::with_capacity(shine.len() * 4);
        for (i, &(k, a)) in shine.iter().enumerate() {
            // A little noise, for no step between two shades to show.
            let n = (i as u32 ^ 0x5bd1_e995).wrapping_mul(0x2c1b_3c6d);
            let noise = ((n >> 13) & 0xff) as f32 / 255.;
            let (dark, a) = match &aurora {
                None => (std::array::from_fn(|c| top[c] + (bottom[c] - top[c]) * k), a),
                Some(spots) => {
                    let at = ((i as u32 % size.0) as f32 / COARSE, (i as u32 / size.0) as f32 / COARSE);
                    let mut under = night;
                    for s in spots {
                        let d = (at.0 - w * s.x).hypot(at.1 - h * s.y) / s.radius;
                        let a = s.alpha * 1.35 * (-(d * d) * 0.9).exp();
                        under = std::array::from_fn(|c| under[c] + ((s.color >> (16 - 8 * c) & 0xff) as f32 - under[c]) * a);
                    }
                    (under, a * 0.6)
                }
            };
            for c in [2, 1, 0] {
                bytes.push((dark[c] + (light[c] - dark[c]) * a + noise).min(255.) as u8);
            }
            bytes.push(255);
        }
        let image = image::RgbaImage::from_raw(size.0, size.1, bytes).unwrap();
        if images.len() == KEPT {
            images.remove(0);
        }
        images.push((packed(rgb), image.clone()));
        frozen(image)
    })
}

/// For each point: how far down the dark's shades, how much light there is.
fn shine((w, h): (u32, u32)) -> Vec<(f32, f32)> {
    let (wide, high) = (w as f32, h as f32);
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let (u, v) = (x / wide, y / high);
            let foot = 0.20 * (1. - ((u - 0.60) / 0.40).hypot((v - 1.04) / 0.34) / 0.75).max(0.);
            let head = 0.34 * (1. - ((u - 0.60) / 0.58).hypot((v + 0.12) / 0.62) / 0.72).max(0.);
            // The cone: brightest along its axis, gone 47 degrees away, and towards the bottom.
            let angle = (x - wide * 0.616).abs().atan2(y + high * 0.34).to_degrees();
            let cone = 0.26 * (1. - angle / 46.8).max(0.) * (1. - v / 0.8).max(0.);
            out.push(((v / 0.7).min(1.), 1. - (1. - foot) * (1. - head) * (1. - cone)));
        }
    }
    out
}

fn frozen(image: image::RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new([image::Frame::new(image)]))
}

type ShadowKey = (u8, u8, u8);
thread_local! {
    static SHADOWS: RefCell<HashMap<ShadowKey, Arc<RenderImage>>> = Default::default();
    static LABELS: RefCell<Option<Labels>> = const { RefCell::new(None) };
    static DISC: RefCell<Option<(DiscKey, Arc<RenderImage>)>> = const { RefCell::new(None) };
}

/// The soft shadow of a slab of `w` × `h`, its blur reaching `reach` out of it: a small image to stretch
/// over the slab and `reach` around (GPUI's own shadows are worked out again for each pixel at each frame).
pub(super) fn shadow(w: f32, h: f32, reach: f32, alpha: f32) -> Arc<RenderImage> {
    const SIZE: u32 = 96;
    let part = |side: f32| (reach / (side + 2. * reach) * 64.).round().clamp(1., 31.) as u8;
    let key = (part(w), part(h), (alpha * 16.).round() as u8);
    SHADOWS.with_borrow_mut(|all| {
        all.entry(key)
            .or_insert_with(|| {
                let (mx, my, a) = (key.0 as f32 / 64., key.1 as f32 / 64., key.2 as f32 / 16.);
                // From the outside (0) to as far within the slab (1).
                let side = |v: f32, m: f32| {
                    let k = (v.min(1. - v) / (2. * m)).clamp(0., 1.);
                    k * k * (3. - 2. * k)
                };
                let mut out = image::RgbaImage::new(SIZE, SIZE);
                for (x, y, p) in out.enumerate_pixels_mut() {
                    let (u, v) = ((x as f32 + 0.5) / SIZE as f32, (y as f32 + 0.5) / SIZE as f32);
                    *p = image::Rgba([0, 0, 0, (side(u, mx) * side(v, my) * a * 255.).round() as u8]);
                }
                frozen(out)
            })
            .clone()
    })
}

/// Paints a `shadow` over `around`, but for its outermost pixels, clear anyway: GPUI keeps the images side
/// by side with nothing between them, and one this stretched shows its neighbour along its edges, as a line.
pub(super) fn cast(window: &mut gpui::Window, around: gpui::Bounds<gpui::Pixels>, image: Arc<RenderImage>) {
    let size = image.size(0);
    let (dx, dy) = (around.size.width / size.width.0 as f32, around.size.height / size.height.0 as f32);
    let within = gpui::Bounds {
        origin: point(around.origin.x + dx, around.origin.y + dy),
        size: gpui::size(around.size.width - dx * 2., around.size.height - dy * 2.),
    };
    window.with_content_mask(Some(gpui::ContentMask { bounds: within }), |window| {
        let _ = window.paint_image(around, Default::default(), image, 0, false);
    });
}

/// The record's place, in points: its image is `DISC_W` × `DISC_H`.
pub(super) const DISC_W: f32 = 270.;
pub(super) const DISC_H: f32 = 176.;
/// Its steps around (its ring drawn again at each).
const STEPS: f32 = 180.;
/// The light, the step reached.
#[derive(Clone, PartialEq)]
struct DiscKey(u32, u32);
/// Its label's place in it, and its positions around: one turn in `TURN` seconds.
pub(super) const LABEL_BOX: (f32, f32, f32, f32) = (89., 58., 92., 51.);
const POSITIONS: usize = 144;
pub(super) const TURN: f32 = 6.;
/// How long each position stays.
pub(super) const TICK: std::time::Duration = std::time::Duration::from_millis((TURN * 1000.) as u64 / POSITIONS as u64);
const LABEL: f32 = 38.;
/// How far the eye is, the record's radius, its middle's height.
const DISC_EYE: f32 = 520.;
const R: f32 = 102.;
const MID: f32 = 82.;
const DISC_SCALE: f32 = 2.;
/// The light and the cover worn (its image's id), its positions drawn so far.
type Labels = (u32, Option<usize>, Vec<Option<Arc<RenderImage>>>);

/// The record of the song playing, lying down, `progress` (0 to 1) of its rim lit; its label apart (`label`), as it turns.
pub(super) fn disc(light: Hsla, progress: f32, window: &mut gpui::Window, cx: &mut gpui::App) -> Arc<RenderImage> {
    let rgb = light.to_rgb();
    let key = DiscKey(packed(rgb), (progress.clamp(0., 1.) * STEPS) as u32);
    if let Some(image) = DISC.with_borrow(|d| d.as_ref().filter(|(k, _)| *k == key).map(|(_, i)| i.clone())) {
        return image;
    }
    let image = frozen(disc_pixels([rgb.r, rgb.g, rgb.b], key.1 as f32 / STEPS));
    if let Some((_, old)) = DISC.replace(Some((key, image.clone()))) {
        cx.drop_image(old, Some(window));
    }
    image
}

fn packed(c: gpui::Rgba) -> u32 {
    let byte = |v: f32| (v * 255.) as u32;
    // The stone too: under the same light, another theme's images are others.
    (stone_worn() as u32) << 24 | byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b)
}

/// The label `seconds` into the song: the cover, turning. Each position is drawn once, then kept.
pub(super) fn label(light: Hsla, seconds: f32, cover: Option<&Arc<RenderImage>>, window: &mut gpui::Window, cx: &mut gpui::App) -> Arc<RenderImage> {
    let rgb = light.to_rgb();
    let (color, worn) = (packed(rgb), cover.map(|c| c.id.0));
    let at = ((seconds / TURN).rem_euclid(1.) * POSITIONS as f32) as usize % POSITIONS;
    LABELS.with_borrow_mut(|labels| {
        if labels.as_ref().is_none_or(|(c, w, _)| (*c, *w) != (color, worn)) {
            // Another song: the positions of the one before are let go.
            for old in labels.take().into_iter().flat_map(|(_, _, all)| all).flatten() {
                cx.drop_image(old, Some(window));
            }
        }
        let (_, _, all) = labels.get_or_insert_with(|| (color, worn, vec![None; POSITIONS]));
        all[at].get_or_insert_with(|| frozen(label_pixels([rgb.r, rgb.g, rgb.b], at as f32 / POSITIONS as f32, cover))).clone()
    })
}

/// A point of the record's image (`x` from its middle), on its plane (`under`: that much below its face).
fn plane(x: f32, y: f32, under: f32) -> (f32, f32) {
    let (sin, cos) = 62f32.to_radians().sin_cos();
    let (mid, z) = (MID + under * sin, -under * cos);
    let v = ((DISC_EYE - z) * y - DISC_EYE * mid) / (DISC_EYE * cos + y * sin);
    let s = DISC_EYE / (DISC_EYE - z - v * sin);
    (x / s, v)
}

/// A point of the record's image: whether it takes its rim (wider than the lit ring, too thin for the
/// pointer), and where that is around, from the top, clockwise (0 to 1).
pub(super) fn disc_at(p: gpui::Point<gpui::Pixels>) -> (bool, f32) {
    let (u, v) = plane(f32::from(p.x) - DISC_W / 2., f32::from(p.y), 0.);
    ((R - 26.0..=R + 12.).contains(&u.hypot(v)), (u.atan2(-v) / std::f32::consts::TAU).rem_euclid(1.))
}

/// The rim dragged from a place to another: past the top it stops at the song's end, or its start.
pub(super) fn turned(from: f32, to: f32) -> f32 {
    if (to - from).abs() <= 0.5 { to } else { from.round() }
}

fn over(c: &mut [f32; 4], rgb: [f32; 3], a: f32) {
    let out = a + c[3] * (1. - a);
    if out > 0. {
        for i in 0..3 {
            c[i] = (rgb[i] * a + c[i] * c[3] * (1. - a)) / out;
        }
    }
    c[3] = out;
}

fn soft(r: f32, limit: f32) -> f32 {
    (limit - r + 0.5).clamp(0., 1.)
}

fn bgra(c: [f32; 4]) -> image::Rgba<u8> {
    let q = |v: f32| (v * 255.).round().clamp(0., 255.) as u8;
    image::Rgba([q(c[2]), q(c[1]), q(c[0]), q(c[3])])
}

/// The label, `turn` (0 to 1) of the way around.
fn label_pixels(light: [f32; 3], turn: f32, cover: Option<&Arc<RenderImage>>) -> image::RgbaImage {
    use std::f32::consts::TAU;
    let cover = cover.and_then(|c| {
        let size = c.size(0);
        c.as_bytes(0).map(|b| (b, size.width.0 as usize, size.height.0 as usize))
    });
    let (sin, cos) = (turn * TAU).sin_cos();
    let (dark, hub) = (stone_rgb(0x15121b), stone_rgb(0x0b0a0f));
    let (left, top, w, h) = LABEL_BOX;
    let mut out = image::RgbaImage::new((w * DISC_SCALE) as u32, (h * DISC_SCALE) as u32);
    for (ix, iy, pixel) in out.enumerate_pixels_mut() {
        let (x, y) = (left + (ix as f32 + 0.5) / DISC_SCALE - DISC_W / 2., top + (iy as f32 + 0.5) / DISC_SCALE);
        let (u, v) = plane(x, y, 0.);
        let r = u.hypot(v);
        // Turned back, to where it is on the cover.
        let (u, v) = (u * cos + v * sin, v * cos - u * sin);
        let shade = match cover {
            Some((bytes, w, h)) => {
                let (cx, cy) = (((u / LABEL + 1.) / 2. * w as f32) as usize, ((v / LABEL + 1.) / 2. * h as f32) as usize);
                let i = (cy.min(h - 1) * w + cx.min(w - 1)) * 4;
                [bytes[i + 2], bytes[i + 1], bytes[i]].map(|v| v as f32 / 255.)
            }
            // No cover: two halves, a ring between them and the rim.
            None => {
                let half = if u > 0. { light } else { std::array::from_fn(|i| light[i] * 0.52 + dark[i] * 0.48) };
                let ring = soft((r - LABEL * 0.84).abs(), 1.2);
                std::array::from_fn(|i| half[i] + (dark[i] - half[i]) * ring)
            }
        };
        let mut c = [0.; 4];
        over(&mut c, shade, soft(r, LABEL));
        over(&mut c, hub, soft(r, 5.));
        *pixel = bgra(c);
    }
    out
}

fn disc_pixels(light: [f32; 3], progress: f32) -> image::RgbaImage {
    use std::f32::consts::TAU;
    const SCALE: f32 = DISC_SCALE;
    let (side, rim, low, high) = (stone_rgb(0x050408), stone_rgb(0x2c2836), stone_rgb(0x0a090d), stone_rgb(0x17141d));
    let mut out = image::RgbaImage::new((DISC_W * SCALE) as u32, (DISC_H * SCALE) as u32);
    for (ix, iy, pixel) in out.enumerate_pixels_mut() {
        let (x, y) = ((ix as f32 + 0.5) / SCALE - DISC_W / 2., (iy as f32 + 0.5) / SCALE);
        let mut c = [0.; 4];
        // The glow around, then the thickness.
        let (u, v) = plane(x, y, 9.);
        let r = u.hypot(v);
        let away = ((r - R) / 44.).max(0.);
        // None left at the image's edges.
        let edge = |d: f32| (d / 30.).clamp(0., 1.);
        let fade = edge(DISC_W / 2. - x.abs()) * edge(y) * edge(DISC_H - y);
        over(&mut c, light, 0.42 * (1. - away).max(0.).powi(2) * fade);
        over(&mut c, side, soft(r, R));
        // The face.
        let (u, v) = plane(x, y, 0.);
        let r = u.hypot(v);
        // From the top, clockwise.
        let turn = (u.atan2(-v) / TAU).rem_euclid(1.);
        let ring = if turn < progress { light } else { rim };
        over(&mut c, ring, soft(r, R));
        let groove = 0.5 + 0.5 * (r * TAU / 4.).cos();
        // Finer than a pixel at the far side: evened out.
        let groove = 0.5 + (groove - 0.5) * 0.7;
        over(&mut c, std::array::from_fn(|i| low[i] + (high[i] - low[i]) * groove), soft(r, R - 5.));
        // Two gleams across the grooves.
        let gleam = |at: f32, width: f32, a: f32| {
            let d = (turn - at + 0.5).rem_euclid(1.) - 0.5;
            a * (1. - d.abs() / width).max(0.)
        };
        over(&mut c, [1.; 3], (gleam(0.185, 0.055, 0.26) + gleam(0.685, 0.07, 0.2)) * soft(r, R - 5.));
        *pixel = bgra(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slabs_leave_at_once_and_settle_slowly() {
        assert!(ease(0.) < 0.01 && ease(1.) > 0.99);
        assert!(ease(0.25) > 0.7);
        assert!((1..=20).all(|i| ease(i as f32 / 20.) >= ease((i - 1) as f32 / 20.)));
    }

    #[test]
    fn the_record_lies_in_its_image_its_ring_following_the_song() {
        let at = |image: &image::RgbaImage, x: f32, y: f32| image.get_pixel((x * 2.) as u32, (y * 2.) as u32).0;
        let (none, half) = (disc_pixels([1., 0., 0.], 0.), disc_pixels([1., 0., 0.], 0.5));
        // Its right rim (a quarter of the song), lit once passed.
        let rim = (DISC_W / 2. + 99.5, 82.);
        assert!(at(&none, rim.0, rim.1)[2] < 80);
        assert!(at(&half, rim.0, rim.1)[2] > 200);
        // Nothing at the corners.
        assert_eq!(at(&half, 1., 1.)[3], 0);
        assert_eq!(at(&half, DISC_W - 1., DISC_H - 1.)[3], 0);
    }

    #[test]
    fn the_rim_is_taken_where_it_is_lit() {
        let at = |x: f32, y: f32| disc_at(gpui::point(gpui::px(x), gpui::px(y)));
        let (rim, turn) = at(DISC_W / 2. + 99.5, 82.);
        assert!(rim && (turn - 0.25).abs() < 0.02, "{turn}");
        let (rim, turn) = at(DISC_W / 2. - 99.5, 82.);
        assert!(rim && (turn - 0.75).abs() < 0.02, "{turn}");
        // The label: played, paused.
        assert!(!at(DISC_W / 2., 82.).0);
        assert_eq!(turned(0.4, 0.45), 0.45);
        // Around the top: neither the end from the start, nor the other way.
        assert_eq!((turned(0.98, 0.03), turned(0.02, 0.97)), (1., 0.));
    }

    #[test]
    fn the_label_fits_in_its_box_and_turns() {
        let (still, turned) = (label_pixels([1., 0., 0.], 0., None), label_pixels([1., 0., 0.], 0.5, None));
        let (w, h) = still.dimensions();
        assert!((0..w).all(|x| still.get_pixel(x, 0).0[3] == 0 && still.get_pixel(x, h - 1).0[3] == 0));
        assert!((0..h).all(|y| still.get_pixel(0, y).0[3] == 0 && still.get_pixel(w - 1, y).0[3] == 0));
        // Its halves, one lit, one dimmer: swapped half a turn later.
        let at = |i: &image::RgbaImage| i.get_pixel(w / 2 + 30, h / 2 - 12).0[2];
        assert!(at(&still) > 200 && at(&turned) < 160);
    }

    #[test]
    fn the_wide_letters_have_their_outline() {
        let (wide, strokes) = letter('A').unwrap();
        assert!(wide > 0.5 && !strokes.is_empty());
        assert!(letter('é').is_some() && letter(' ').is_some_and(|(_, s)| s.is_empty()));
        assert!(letter('漢').is_none());
    }
}
