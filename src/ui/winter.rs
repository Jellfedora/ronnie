//! The Christmas theme inside the terminals: a winter scene at the foot of each pane, behind the text
//! (the grid paints no background of its own where a cell has the default one). A big fir tree with
//! snow on its boughs, baubles, gold garlands and its star; presents at its foot; a snowman in his hat
//! and scarf; snowdrifts, far firs and a warm glow. The picture is painted once, smoothly
//! (signed distances), at twice the points; on top of it, the tree's lights twinkle, the star breathes
//! and a light snow falls over the whole pane when the theme's motion is on.

use std::f32::consts::PI;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use gpui::{AnyElement, BoxShadow, RenderImage, div, img, point, prelude::*, px, relative};

use super::colors::hex;

/// The scene's size in points, and how many pixels a point.
pub const W: f32 = 400.;
pub const H: f32 = 210.;
const SCALE: f32 = 2.;
/// How much bigger than its points the scene is shown in a pane.
const ZOOM: f32 = 1.45;

/// Where things stand in the scene.
const TREE_X: f32 = 285.;
const TREE_BASE: f32 = 182.;
const TREE_H: f32 = 150.;
const TREE_HALF: f32 = 58.;
const SNOWMAN_X: f32 = 120.;

/// The lights' colors: gold, cranberry, ice blue, warm white, fir green.
const LIGHTS: [u32; 5] = [0xffc95c, 0xff4d6d, 0x7dd3fc, 0xfff1d6, 0x6ee7a0];

fn clock() -> f32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

/// A number in [0, 1) for `i` and `k`, always the same.
fn rnd(i: u32, k: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b1) ^ k.wrapping_mul(0x85eb_ca77) ^ 0x1656_67b1;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297a_2d39);
    x ^= x >> 15;
    (x & 0x00ff_ffff) as f32 / 16_777_216.
}

fn glow(color: u32, alpha: f32, blur: f32, spread: f32) -> Vec<BoxShadow> {
    vec![BoxShadow { color: hex(color, alpha), offset: point(px(0.), px(0.)), blur_radius: px(blur), spread_radius: px(spread) }]
}

/// The scene for a pane: the picture, then what moves on it, then the snow over the pane. Put behind
/// the grid; nothing in it takes the pointer.
pub fn scene(motion: bool) -> AnyElement {
    let t = if motion { clock() } else { 0. };
    let mut layer = div().absolute().top_0().left_0().size_full().overflow_hidden();
    // The snow over the whole pane: few flakes, slow, faint, the text first.
    if motion {
        for i in 0..34u32 {
            let speed = 0.035 + rnd(i, 1) * 0.045;
            let y = (rnd(i, 2) + t * speed) % 1.08 - 0.04;
            let sway = (t * (0.4 + rnd(i, 3) * 0.5) + rnd(i, 4) * 2. * PI).sin() * 0.012;
            let x = (rnd(i, 5) + sway + t * speed * 0.15).rem_euclid(1.);
            let size = 1.6 + rnd(i, 6) * 2.6;
            let alpha = 0.22 + rnd(i, 7) * 0.3;
            layer = layer.child(div().absolute().left(relative(x)).top(relative(y)).size(px(size)).rounded_full().bg(hex(0xf4f9ff, alpha)));
        }
    }
    // The snow lying along the pane's foot, from edge to edge.
    layer = layer.child(
        div()
            .absolute()
            .left_0()
            .bottom_0()
            .w_full()
            .h(px(26.))
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(hex(0xe8f1f8, 0.), 0.), gpui::linear_color_stop(hex(0xe8f1f8, 0.13), 1.))),
    );
    // The picture, at the bottom right.
    const Z: f32 = ZOOM;
    let mut vignette = div().absolute().right_0().bottom_0().w(px(W * Z)).h(px(H * Z)).child(img(picture()).absolute().top_0().left_0().w(px(W * Z)).h(px(H * Z)).opacity(0.85));
    // The star breathing.
    let breath = 0.6 + 0.4 * (t * 1.6).sin();
    let (sx, sy) = star_center();
    vignette = vignette.child(div().absolute().left(px(sx * Z - 7.)).top(px(sy * Z - 7.)).size(px(14.)).rounded_full().shadow(glow(0xffd37a, 0.35 + 0.35 * breath, 22. + 12. * breath, 2.)));
    // The lights along the garlands, a wave running through them and each its own twinkle.
    for (i, (x, y)) in light_spots().into_iter().enumerate() {
        let i = i as u32;
        let color = LIGHTS[i as usize % LIGHTS.len()];
        let wave = 0.5 + 0.5 * (t * 2.2 - i as f32 * 0.7).sin();
        let own = 0.5 + 0.5 * (t * (0.9 + rnd(i, 30) * 1.1) + rnd(i, 31) * 6.).sin();
        let lit = if motion { 0.25 + 0.5 * wave + 0.25 * own } else { 0.8 };
        vignette = vignette.child(
            div()
                .absolute()
                .left(px(x * Z - 2.5))
                .top(px(y * Z - 2.5))
                .size(px(5.))
                .rounded_full()
                .bg(hex(color, 0.5 + 0.5 * lit))
                .shadow(glow(color, 0.85 * lit, 6. + 6. * lit, 0.5)),
        );
    }
    layer.child(vignette).into_any_element()
}

/// The picture, painted once for every pane.
fn picture() -> Arc<RenderImage> {
    static PICTURE: OnceLock<Arc<RenderImage>> = OnceLock::new();
    PICTURE.get_or_init(|| Arc::new(RenderImage::new([image::Frame::new(paint().into_image(false))]))).clone()
}

// ———————————————————————————————————————— on the glass

/// The snow's color, lit at the top, blue in the shade below.
fn snow_fill() -> gpui::Background {
    gpui::linear_gradient(180., gpui::linear_color_stop(hex(0xffffff, 0.97), 0.), gpui::linear_color_stop(hex(0xc6d9ea, 0.94), 1.))
}

/// Snow lying along a pane of glass's top edge, rising over it a little: a soft bank and its lumps,
/// a few glints. `seed` makes each panel's snow its own. Put among the panel's children; it takes no
/// pointer.
pub fn snow_cap(seed: u32) -> gpui::Div {
    let mut cap = div().absolute().top(px(-11.)).left(px(16.)).right(px(16.)).h(px(19.));
    // The bank, along the whole edge, its shadow on the glass.
    cap = cap.child(
        div().absolute().left_0().right_0().top(px(10.)).h(px(6.)).rounded_full().bg(snow_fill()).shadow(vec![BoxShadow {
            color: hex(0x0b1a2a, 0.3),
            offset: point(px(0.), px(2.)),
            blur_radius: px(5.),
            spread_radius: px(0.),
        }]),
    );
    // The lumps, heaped here and there, the bank thinning near the ends.
    const LUMPS: u32 = 16;
    for i in 0..LUMPS {
        let width = 0.05 + rnd(seed, i * 7 + 1) * 0.09;
        let left = ((i as f32 + 0.5) / LUMPS as f32 + (rnd(seed, i * 7 + 2) - 0.5) * 0.05 - width / 2.).clamp(0.01, 0.99 - width);
        let middle = left + width / 2.;
        let ends = (middle.min(1. - middle) * 6.).min(1.);
        let height = (6. + rnd(seed, i * 7 + 3) * 9.) * (0.45 + 0.55 * ends);
        cap = cap.child(div().absolute().left(relative(left)).w(relative(width)).top(px(15. - height)).h(px(height)).rounded_full().bg(snow_fill()));
    }
    // Glints.
    for i in 0..6u32 {
        let x = 0.05 + rnd(seed, 100 + i) * 0.9;
        cap = cap.child(
            div().absolute().left(relative(x)).top(px(9. + rnd(seed, 120 + i) * 3.)).size(px(1.6)).rounded_full().bg(hex(0xffffff, 1.)).shadow(glow(0xffffff, 0.9, 4., 0.)),
        );
    }
    cap
}

/// Icicles hanging under a pane of glass (the header's capsules), out of it. Put among the panel's
/// children; they take no pointer.
pub fn icicles() -> gpui::Div {
    static STRIP: OnceLock<Arc<RenderImage>> = OnceLock::new();
    let strip = STRIP.get_or_init(|| Arc::new(RenderImage::new([image::Frame::new(paint_icicles().into_image(false))]))).clone();
    let mut row = div().absolute().left(px(20.)).right(px(20.)).bottom(px(-ICICLES_H + 2.)).h(px(ICICLES_H)).overflow_hidden().flex().flex_row();
    for _ in 0..10 {
        row = row.child(img(strip.clone()).flex_none().w(px(ICICLES_W)).h(px(ICICLES_H)));
    }
    row
}

const ICICLES_W: f32 = 150.;
const ICICLES_H: f32 = 26.;

fn paint_icicles() -> Paint {
    let mut p = Paint::new(ICICLES_W, ICICLES_H);
    let mut x = 4.;
    let mut i = 0u32;
    while x < ICICLES_W - 3. {
        let long = if rnd(i, 70) < 0.25 { 15. + rnd(i, 71) * 8. } else { 4. + rnd(i, 72) * 9. };
        let half = 1.4 + long * 0.09 + rnd(i, 73);
        let (top, tip) = (1., 1. + long);
        let outline = [(x - half, top), (x + half, top), (x + 0.5, tip), (x - 0.3, tip)];
        p.shape((x - half - 1., 0., x + half + 1., tip + 2.), |px_, py_| polygon(px_, py_, &outline).min(circle(px_, py_, x + 0.1, tip - 0.4, 0.7)), |px_, py_| {
            let down = ((py_ - top) / long).clamp(0., 1.);
            let side = ((px_ - x) / half * 0.5 + 0.5).clamp(0., 1.);
            let mut c = mix(rgb(0xf6fcff), rgb(0x9fd0f5), down * 0.8 + side * 0.25);
            // The light running down its left side.
            if side < 0.32 {
                c = mix(c, [1., 1., 1.], 0.6);
            }
            (c, 0.92 - 0.3 * down)
        });
        // A drop about to fall from the longest.
        if long > 14. {
            p.shape((x - 2., tip, x + 2., tip + 4.), |px_, py_| circle(px_, py_, x + 0.1, tip + 1.6, 0.9), |px_, py_| (ball(px_, py_, x + 0.1, tip + 1.6, 0.9, rgb(0x7fb8e6), rgb(0xffffff), 0.8), 0.85));
        }
        x += 4. + half * 2. + rnd(i, 74) * 6.;
        i += 1;
    }
    // The ice they hang from.
    p.shape((0., 0., ICICLES_W, 3.), |_, y| y - 2.2, |_, _| (rgb(0xeaf6ff), 0.9));
    p
}

/// Frost creeping in from the top left and bottom right corners of a pane of glass: ice ferns and a
/// haze. Behind the panel's content, clipped by its rounded corners; it takes no pointer.
pub fn frost() -> AnyElement {
    static CORNERS: OnceLock<(Arc<RenderImage>, Arc<RenderImage>)> = OnceLock::new();
    let (tl, br) = CORNERS
        .get_or_init(|| {
            let make = |turned| Arc::new(RenderImage::new([image::Frame::new(paint_frost().into_image(turned))]));
            (make(false), make(true))
        })
        .clone();
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(img(tl).absolute().top_0().left_0().w(px(FROST)).h(px(FROST)).opacity(0.7))
        .child(img(br).absolute().bottom_0().right_0().w(px(FROST)).h(px(FROST)).opacity(0.55))
        .into_any_element()
}

const FROST: f32 = 180.;

/// Frost on a pane: a grainy haze thick in the corner, ice crystals in it, six arms each with their
/// side ticks, many and small near the corner, fewer and bigger out in the glass.
fn paint_frost() -> Paint {
    let mut p = Paint::new(FROST, FROST);
    let reach = FROST * 0.92;
    let fade = move |x: f32, y: f32| (1. - len(x, y) / reach).max(0.);
    // The haze, its edge broken by the grain of the ice.
    p.shape((0., 0., FROST, FROST), |_, _| -1., |x, y| {
        let grain = rnd((x * 2.) as u32, (y * 2.) as u32 ^ 0x77) * 0.5 + 0.75;
        let edge = (len(x, y) + 14. * ((x * 0.09).sin() * (y * 0.11).cos())) / 95.;
        (rgb(0xe8f5ff), 0.34 * (-(edge * edge)).exp() * grain)
    });
    // The crystals.
    for i in 0..90u32 {
        // Most near the corner.
        let r = rnd(i, 90).powf(1.6) * reach * 0.9;
        let a = rnd(i, 91) * PI / 2.;
        let (cx, cy) = (r * a.cos(), r * a.sin());
        let f = fade(cx, cy);
        if f < 0.04 {
            continue;
        }
        let size = 2.2 + rnd(i, 92) * 3.5 + (1. - f) * 4.;
        let alpha = (0.35 + 0.55 * f) * (0.7 + 0.3 * rnd(i, 93));
        let turn = rnd(i, 94) * PI / 3.;
        let w = 0.32 + size * 0.03;
        for arm in 0..6 {
            let ang = turn + arm as f32 * PI / 3.;
            let (dx, dy) = (ang.cos(), ang.sin());
            let tip = (cx + dx * size, cy + dy * size);
            p.shape((cx.min(tip.0) - 2., cy.min(tip.1) - 2., cx.max(tip.0) + 2., cy.max(tip.1) + 2.), |x, y| segment(x, y, (cx, cy), tip, w), |_, _| (rgb(0xf6fbff), alpha));
            // Two pairs of ticks on the arm, slanting out.
            for (along, long) in [(0.45, 0.32), (0.72, 0.22)] {
                let (bx, by) = (cx + dx * size * along, cy + dy * size * along);
                for side in [-1., 1.] {
                    let ta = ang + side * PI / 3.;
                    let t = (bx + ta.cos() * size * long, by + ta.sin() * size * long);
                    p.shape((bx.min(t.0) - 2., by.min(t.1) - 2., bx.max(t.0) + 2., by.max(t.1) + 2.), |x, y| segment(x, y, (bx, by), t, w * 0.8), |_, _| (rgb(0xf6fbff), alpha * 0.85));
                }
            }
        }
        // The bright heart.
        p.shape((cx - 2., cy - 2., cx + 2., cy + 2.), |x, y| circle(x, y, cx, cy, w * 1.4), |_, _| ([1., 1., 1.], alpha));
    }
    p
}


// ———————————————————————————————————————— shapes

type V = (f32, f32);

fn len(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

fn circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> f32 {
    len(x - cx, y - cy) - r
}

fn ellipse(x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> f32 {
    // Close enough near the edge, which is all coverage needs.
    let k = len((x - cx) / rx, (y - cy) / ry);
    (k - 1.) * rx.min(ry)
}

fn rbox(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let (qx, qy) = ((x - cx).abs() - hw + r, (y - cy).abs() - hh + r);
    len(qx.max(0.), qy.max(0.)) + qx.max(qy).min(0.) - r
}

fn segment(x: f32, y: f32, a: V, b: V, r: f32) -> f32 {
    let (px_, py_, ex, ey) = (x - a.0, y - a.1, b.0 - a.0, b.1 - a.1);
    let h = ((px_ * ex + py_ * ey) / (ex * ex + ey * ey)).clamp(0., 1.);
    len(px_ - ex * h, py_ - ey * h) - r
}

/// Signed distance to a polygon (any, simple), negative inside.
fn polygon(x: f32, y: f32, v: &[V]) -> f32 {
    let mut d = (x - v[0].0).powi(2) + (y - v[0].1).powi(2);
    let mut s = 1.;
    let mut j = v.len() - 1;
    for i in 0..v.len() {
        let (ex, ey) = (v[j].0 - v[i].0, v[j].1 - v[i].1);
        let (wx, wy) = (x - v[i].0, y - v[i].1);
        let h = ((wx * ex + wy * ey) / (ex * ex + ey * ey)).clamp(0., 1.);
        d = d.min((wx - ex * h).powi(2) + (wy - ey * h).powi(2));
        let c = [y >= v[i].1, y < v[j].1, ex * wy > ey * wx];
        if c.iter().all(|&b| b) || c.iter().all(|&b| !b) {
            s = -s;
        }
        j = i;
    }
    s * d.sqrt()
}

fn rgb(c: u32) -> [f32; 3] {
    [(c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff].map(|v| v as f32 / 255.)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0., 1.);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// A ball lit from the top left: its color at a point, shaded, with a highlight.
fn ball(x: f32, y: f32, cx: f32, cy: f32, r: f32, dark: [f32; 3], light: [f32; 3], shine: f32) -> [f32; 3] {
    let (nx, ny) = ((x - cx) / r, (y - cy) / r);
    let nz = (1. - nx * nx - ny * ny).max(0.).sqrt();
    let lambert = (-0.5 * nx - 0.6 * ny + 0.62 * nz).max(0.);
    let mut c = mix(dark, light, lambert);
    let spec = (-(len(nx + 0.38, ny + 0.42) / 0.22).powi(2)).exp() * shine;
    c = mix(c, [1., 1., 1.], spec);
    c
}

/// Straight-alpha pixels, painted shape over shape.
struct Paint {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Paint {
    fn new(w: f32, h: f32) -> Self {
        let (w, h) = ((w * SCALE) as usize, (h * SCALE) as usize);
        Self { w, h, px: vec![[0.; 4]; w * h] }
    }

    /// Paints over the box `x0..x1`, `y0..y1` (points) a shape given by its signed distance (points)
    /// and its color and opacity at each point.
    fn shape(&mut self, (x0, y0, x1, y1): (f32, f32, f32, f32), sd: impl Fn(f32, f32) -> f32, color: impl Fn(f32, f32) -> ([f32; 3], f32)) {
        let ix0 = ((x0 * SCALE).floor().max(0.)) as usize;
        let iy0 = ((y0 * SCALE).floor().max(0.)) as usize;
        let ix1 = ((x1 * SCALE).ceil() as usize).min(self.w);
        let iy1 = ((y1 * SCALE).ceil() as usize).min(self.h);
        for iy in iy0..iy1 {
            for ix in ix0..ix1 {
                let (x, y) = ((ix as f32 + 0.5) / SCALE, (iy as f32 + 0.5) / SCALE);
                let cover = (0.5 - sd(x, y) * SCALE).clamp(0., 1.);
                if cover <= 0. {
                    continue;
                }
                let (c, a) = color(x, y);
                let a = (a * cover).clamp(0., 1.);
                let d = &mut self.px[iy * self.w + ix];
                let out = a + d[3] * (1. - a);
                if out > 0. {
                    for k in 0..3 {
                        d[k] = (c[k] * a + d[k] * d[3] * (1. - a)) / out;
                    }
                }
                d[3] = out;
            }
        }
    }

    /// As GPUI draws them: BGRA.
    fn into_image(self, turned: bool) -> image::RgbaImage {
        let mut out = image::RgbaImage::new(self.w as u32, self.h as u32);
        for (i, p) in out.pixels_mut().enumerate() {
            let [r, g, b, a] = self.px[if turned { self.px.len() - 1 - i } else { i }].map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
            *p = image::Rgba([b, g, r, a]);
        }
        out
    }
}

const ALL: (f32, f32, f32, f32) = (0., 0., W, H);

fn back_drift(x: f32) -> f32 {
    160. + 6. * (x * 0.028 + 0.4).sin() + 3.5 * (x * 0.071 + 1.3).sin()
}

fn front_drift(x: f32) -> f32 {
    190. + 4.5 * (x * 0.041 + 2.1).sin() + 2.5 * (x * 0.093 + 0.2).sin()
}

/// The tree's tiers, top to bottom: top y, bottom y, half width at the bottom.
fn tiers() -> [(f32, f32, f32); 4] {
    let top = TREE_BASE - TREE_H;
    [
        (top + 8., top + 48., TREE_HALF * 0.42),
        (top + 30., top + 80., TREE_HALF * 0.62),
        (top + 58., top + 112., TREE_HALF * 0.82),
        (top + 88., TREE_BASE - 12., TREE_HALF),
    ]
}

/// A tier's outline: its point at the top, its bough tips, a scalloped hem.
fn tier_outline((top, bottom, half): (f32, f32, f32)) -> Vec<V> {
    let mut v = vec![(TREE_X, top)];
    v.push((TREE_X + half, bottom - 2.));
    let bumps = (half / 9.).round().max(2.);
    const STEPS: usize = 40;
    for k in 0..=STEPS {
        let u = k as f32 / STEPS as f32;
        let x = TREE_X + half - u * 2. * half;
        let y = bottom + 4.5 * (u * bumps * PI).sin().abs() - 2.;
        v.push((x, y));
    }
    v
}

fn star_center() -> V {
    (TREE_X, TREE_BASE - TREE_H + 4.)
}

/// The garlands' path, strand `k` at `u` (0 to 1, left to right).
fn garland(k: usize, u: f32) -> V {
    let t = tiers()[k];
    let x = TREE_X - t.2 * 0.92 + u * t.2 * 1.84;
    let y = t.0 + (t.1 - t.0) * (0.45 + 0.42 * u) + 4. * (u * PI).sin();
    (x, y)
}

/// Where the twinkling lights hang.
fn light_spots() -> Vec<V> {
    let mut spots = Vec::new();
    for k in 0..4 {
        let n = 3 + k;
        for i in 0..n {
            let u = (i as f32 + 0.5) / n as f32;
            let (x, y) = garland(k, u);
            spots.push((x, y + 2.));
        }
    }
    spots
}

fn paint() -> Paint {
    let mut p = Paint::new(W, H);
    let snow_top = rgb(0xeef5fb);
    let snow_low = rgb(0x9db3c9);

    // A warm glow behind the tree, a cool one behind the snowman.
    p.shape(ALL, |_, _| -1., |x, y| (rgb(0xffc56b), 0.22 * (-(len(x - TREE_X, (y - 105.) * 1.2) / 75.).powi(2)).exp()));
    p.shape(ALL, |_, _| -1., |x, y| (rgb(0x9cc8ff), 0.12 * (-(len(x - SNOWMAN_X, y - 140.) / 70.).powi(2)).exp()));

    // The far drift, fading out to the left, its far firs.
    p.shape(ALL, |x, y| back_drift(x) - y, |x, y| {
        let depth = ((y - back_drift(x)) / 40.).clamp(0., 1.);
        (mix(rgb(0xdfe9f3), snow_low, depth * 0.8), 0.78 * smooth(10., 120., x))
    });
    for (fx, fh) in [(176., 42.), (204., 30.), (372., 50.), (388., 34.), (58., 28.)] {
        let base = back_drift(fx) + 4.;
        let outline = [(fx, base - fh), (fx + fh * 0.32, base), (fx - fh * 0.32, base)];
        p.shape((fx - fh, base - fh - 1., fx + fh, base + 1.), |x, y| polygon(x, y, &outline), |x, _| {
            (mix(rgb(0x2c5b55), rgb(0x173733), ((x - fx) / fh + 0.5).clamp(0., 1.)), 0.62 * smooth(10., 110., x))
        });
        // Snow on its tip.
        p.shape((fx - 8., base - fh - 1., fx + 8., base - fh + 9.), |x, y| polygon(x, y, &[(fx, base - fh), (fx + 3., base - fh + 7.), (fx - 3., base - fh + 7.)]), |x, _| {
            (snow_top, 0.7 * smooth(10., 110., x))
        });
    }

    // The tree: its trunk, its tiers lit from the left, snow on each hem.
    p.shape((TREE_X - 9., TREE_BASE - 20., TREE_X + 9., TREE_BASE + 4.), |x, y| rbox(x, y, TREE_X, TREE_BASE - 7., 6., 10., 1.5), |x, _| {
        (mix(rgb(0x7a4a2a), rgb(0x3b2414), ((x - TREE_X) / 12. + 0.5).clamp(0., 1.)), 1.)
    });
    // Bottom to top: each tier over the one under it, its snowy hem in sight.
    for (k, tier) in tiers().into_iter().enumerate().rev() {
        let outline = tier_outline(tier);
        let (top, bottom, half) = tier;
        p.shape((TREE_X - half - 2., top - 1., TREE_X + half + 2., bottom + 6.), |x, y| polygon(x, y, &outline), |x, y| {
            let side = ((x - TREE_X) / half * 0.5 + 0.5).clamp(0., 1.);
            // The shadow of the tier above, the needles.
            let under = if k > 0 { 1. - smooth(top, top + 22., y) } else { 0. };
            let needles = rnd((x * 2.) as u32, (y * 2.) as u32) * 0.08 + (x * 1.7 + y * 0.9).sin() * 0.03;
            let mut c = mix(rgb(0x3fa06c), rgb(0x0e3a2a), side * 0.85 + under * 0.35);
            c = c.map(|v| (v + needles - 0.04).max(0.));
            (c, 1.)
        });
        // Snow on the hem, thicker on the bumps, and a little on the left boughs.
        let bumps = (half / 9.).round().max(2.);
        p.shape((TREE_X - half - 3., bottom - 10., TREE_X + half + 3., bottom + 6.), |x, y| {
            let u = (TREE_X + half - x) / (2. * half);
            if !(0. ..=1.).contains(&u) {
                return 1.;
            }
            let hem = bottom + 4.5 * (u * bumps * PI).sin().abs() - 2.;
            let thick = 2.2 + 1.8 * (u * bumps * PI).sin().abs() + 1.2 * (x * 0.5).sin().abs();
            (y - hem).max(hem - thick - y)
        }, |x, y| {
            let shade = ((x - TREE_X) / half * 0.5 + 0.5).clamp(0., 1.);
            (mix(rgb(0xffffff), rgb(0xb8cadb), shade * 0.6 + smooth(bottom - 6., bottom + 4., y) * 0.2), 0.96)
        });
    }

    // The garlands: gold beads, their shine.
    for k in 0..4 {
        let beads = 26 + k * 8;
        for i in 0..=beads {
            let (x, y) = garland(k, i as f32 / beads as f32);
            p.shape((x - 2., y - 2., x + 2., y + 2.), |px_, py_| circle(px_, py_, x, y, 1.15), |px_, py_| (ball(px_, py_, x, y, 1.15, rgb(0x9a6b1c), rgb(0xffe2a0), 0.7), 1.));
        }
    }

    // The baubles, shaded glass balls on their thread.
    let baubles: [(f32, f32, f32, u32, u32); 9] = [
        (272., 70., 4.2, 0x8f1028, 0xff5a76),
        (300., 84., 4.0, 0x1d4f8f, 0x7cc4ff),
        (262., 108., 4.6, 0x9a6b1c, 0xffd37a),
        (306., 118., 4.8, 0x8f1028, 0xff5a76),
        (284., 128., 4.2, 0x5b2a8f, 0xc49bff),
        (248., 150., 5.0, 0x1d4f8f, 0x7cc4ff),
        (322., 152., 5.0, 0x9a6b1c, 0xffd37a),
        (284., 160., 5.2, 0x8f1028, 0xff5a76),
        (234., 160., 4.2, 0x6b7b8c, 0xf2f6fb),
    ];
    for (bx, by, r, dark, light) in baubles {
        p.shape((bx - 1., by - r - 3., bx + 1., by - r + 0.5), |x, y| segment(x, y, (bx, by - r - 3.), (bx, by - r), 0.35), |_, _| (rgb(0xe8d6a8), 0.8));
        p.shape((bx - 1.6, by - r - 1.4, bx + 1.6, by - r + 0.6), |x, y| rbox(x, y, bx, by - r - 0.4, 1.3, 0.9, 0.3), |_, _| (rgb(0xd9b25c), 1.));
        p.shape((bx - r - 1., by - r - 1., bx + r + 1., by + r + 1.), |x, y| circle(x, y, bx, by, r), |x, y| (ball(x, y, bx, by, r, rgb(dark), rgb(light), 0.9), 1.));
    }

    // The star: five points, gold, lit from the top left, a halo.
    let (sx, sy) = star_center();
    let star: Vec<V> = (0..10)
        .map(|i| {
            let a = -PI / 2. + i as f32 * PI / 5.;
            let r = if i % 2 == 0 { 11. } else { 4.6 };
            (sx + r * a.cos(), sy + r * a.sin())
        })
        .collect();
    p.shape((sx - 30., sy - 30., sx + 30., sy + 30.), |_, _| -1., |x, y| (rgb(0xffe08a), 0.35 * (-(len(x - sx, y - sy) / 14.).powi(2)).exp()));
    p.shape((sx - 12., sy - 12., sx + 12., sy + 12.), |x, y| polygon(x, y, &star), |x, y| {
        let t = ((x - sx) * 0.6 + (y - sy)) / 14. * 0.5 + 0.5;
        (mix(rgb(0xfff4c2), rgb(0xd99a2b), t), 1.)
    });

    // The presents at the foot of the tree: box, lid, ribbons, bow.
    let presents: [(f32, f32, f32, f32, u32, u32); 4] = [
        (246., 176., 16., 12., 0xc0263d, 0xffd37a),
        (322., 178., 14., 10., 0x2563a8, 0xf2f6fb),
        (280., 184., 11., 8., 0x1f8a5a, 0xff4d6d),
        (348., 185., 9., 7., 0xe0a52e, 0xc0263d),
    ];
    for (cx, base, hw, hh, body, ribbon) in presents {
        let cy = base - hh;
        let (b, r) = (rgb(body), rgb(ribbon));
        p.shape((cx - hw - 1., cy - hh - 1., cx + hw + 1., cy + hh + 1.), |x, y| rbox(x, y, cx, cy, hw, hh, 1.5), |x, y| {
            let side = ((x - cx) / hw * 0.5 + 0.5).clamp(0., 1.);
            let mut c = mix(b, b.map(|v| v * 0.55), side * 0.7 + smooth(cy - hh, cy + hh, y) * 0.2);
            // The ribbons, crossing.
            if (x - cx).abs() < hw * 0.16 || (y - cy).abs() < hh * 0.18 {
                c = mix(r, r.map(|v| v * 0.7), side * 0.6);
            }
            (c, 1.)
        });
        // The lid, a little wider.
        p.shape((cx - hw - 2., cy - hh - 2., cx + hw + 2., cy - hh + 4.), |x, y| rbox(x, y, cx, cy - hh + 1., hw + 1.2, 2.6, 1.), |x, _| {
            let side = ((x - cx) / hw * 0.5 + 0.5).clamp(0., 1.);
            let mut c = mix(b.map(|v| (v * 1.15).min(1.)), b.map(|v| v * 0.6), side * 0.7);
            if (x - cx).abs() < hw * 0.16 {
                c = r;
            }
            (c, 1.)
        });
        // The bow: two loops and a knot.
        let top = cy - hh - 1.5;
        for dir in [-1., 1.] {
            let (lx, ly) = (cx + dir * 4.2, top - 2.2);
            p.shape((lx - 5., ly - 4., lx + 5., ly + 4.), |x, y| ellipse(x, y, lx, ly, 4., 2.6).max(-ellipse(x, y, lx + dir * 0.6, ly, 1.8, 1.)), |x, y| {
                (ball(x, y, lx, ly, 4., r.map(|v| v * 0.6), r, 0.4), 1.)
            });
        }
        p.shape((cx - 3., top - 4., cx + 3., top + 1.), |x, y| circle(x, y, cx, top - 1.8, 1.8), |x, y| (ball(x, y, cx, top - 1.8, 1.8, r.map(|v| v * 0.6), r, 0.5), 1.));
    }

    // The snowman: three balls of snow, his arms, coal and carrot, a scarf, a top hat.
    let sm = SNOWMAN_X;
    let snow = |x: f32, y: f32, cx: f32, cy: f32, r: f32| ball(x, y, cx, cy, r, rgb(0x8ea6bf), rgb(0xffffff), 0.15);
    let arms: [(V, V); 2] = [((sm - 13., 150.0_f32), (sm - 36., 133.)), ((sm + 13., 150.), (sm + 37., 136.0_f32))];
    for (a, b) in arms {
        p.shape((a.0.min(b.0) - 2., a.1.min(b.1) - 8., a.0.max(b.0) + 2., a.1.max(b.1) + 2.), |x, y| segment(x, y, a, b, 1.1), |_, _| (rgb(0x5a3a22), 1.));
        // A twig on each.
        let mid = (a.0 + (b.0 - a.0) * 0.72, a.1 + (b.1 - a.1) * 0.72);
        let tip = (mid.0 + (b.0 - a.0).signum() * 3., mid.1 - 6.);
        p.shape((mid.0.min(tip.0) - 2., tip.1 - 2., mid.0.max(tip.0) + 2., mid.1 + 2.), |x, y| segment(x, y, mid, tip, 0.8), |_, _| (rgb(0x5a3a22), 1.));
    }
    p.shape((sm - 26., 158., sm + 26., 206.), |x, y| circle(x, y, sm, 180., 23.), |x, y| (snow(x, y, sm, 180., 23.), 1.));
    p.shape((sm - 18., 134., sm + 18., 168.), |x, y| circle(x, y, sm, 151., 16.), |x, y| (snow(x, y, sm, 151., 16.), 1.));
    p.shape((sm - 13., 114., sm + 13., 140.), |x, y| circle(x, y, sm, 127., 11.5), |x, y| (snow(x, y, sm, 127., 11.5), 1.));
    for by in [146., 154., 162.] {
        p.shape((sm - 3., by - 3., sm + 3., by + 3.), |x, y| circle(x, y, sm, by, 1.6), |x, y| (ball(x, y, sm, by, 1.6, rgb(0x0b0f14), rgb(0x4a5563), 0.5), 1.));
    }
    for ex in [sm - 4., sm + 4.] {
        p.shape((ex - 2., 121., ex + 2., 126.), |x, y| circle(x, y, ex, 123.5, 1.5), |x, y| (ball(x, y, ex, 123.5, 1.5, rgb(0x0b0f14), rgb(0x4a5563), 0.6), 1.));
    }
    let nose = [(sm, 126.), (sm + 12., 129.2), (sm, 130.)];
    p.shape((sm - 1., 125., sm + 13., 131.), |x, y| polygon(x, y, &nose), |_, y| (mix(rgb(0xffa14a), rgb(0xd9621a), (y - 126.) / 4.), 1.));
    for (k, mx) in [sm - 5., sm - 2., sm + 1.5, sm + 5.].into_iter().enumerate() {
        let my = 133. + if k == 0 || k == 3 { -0.6 } else { 0.6 };
        p.shape((mx - 2., my - 2., mx + 2., my + 2.), |x, y| circle(x, y, mx, my, 0.8), |_, _| (rgb(0x1a1f26), 1.));
    }
    // The scarf: round his neck, its end hanging, stripes.
    let scarf = |x: f32, _y: f32| {
        let mut c = mix(rgb(0xd9334c), rgb(0x8f1028), ((x - sm) / 14. * 0.5 + 0.5).clamp(0., 1.));
        if ((x * 0.55).floor() as i32).rem_euclid(3) == 0 {
            c = mix(c, rgb(0xfff1d6), 0.65);
        }
        (c, 1.)
    };
    p.shape((sm - 14., 135., sm + 14., 143.), |x, y| rbox(x, y, sm, 139., 12.5, 3.2, 3.), scarf);
    p.shape((sm + 2., 138., sm + 12., 158.), |x, y| polygon(x, y, &[(sm + 4., 139.), (sm + 10., 139.), (sm + 11., 156.), (sm + 5.5, 157.)]), |x, y| {
        let (c, a) = scarf(x, y);
        (if y > 154. { mix(c, rgb(0xfff1d6), 0.5) } else { c }, a)
    });
    // The hat: brim, crown, a band with a sprig of holly.
    p.shape((sm - 16., 112., sm + 16., 119.), |x, y| rbox(x, y, sm, 115.5, 14., 2.2, 1.5), |x, _| (mix(rgb(0x2b3340), rgb(0x0b0f14), ((x - sm) / 14. * 0.5 + 0.5).clamp(0., 1.)), 1.));
    p.shape((sm - 11., 93., sm + 11., 116.), |x, y| rbox(x, y, sm, 104.5, 9., 10.5, 1.5), |x, y| {
        let side = ((x - sm) / 9. * 0.5 + 0.5).clamp(0., 1.);
        let mut c = mix(rgb(0x2b3340), rgb(0x0b0f14), side);
        if (110. ..113.).contains(&y) {
            c = mix(rgb(0xd9334c), rgb(0x8f1028), side);
        }
        (c, 1.)
    });
    for (lx, rot) in [(sm - 5., -0.5f32), (sm - 1.5, 0.5)] {
        let (c, s) = (rot.cos(), rot.sin());
        p.shape((lx - 5., 106., lx + 5., 114.), |x, y| {
            let (dx, dy) = (x - lx, y - 110.);
            ellipse(dx * c + dy * s, -dx * s + dy * c, 0., 0., 3.2, 1.4)
        }, |_, y| (mix(rgb(0x3fae6a), rgb(0x16583a), (y - 108.) / 4.), 1.));
    }
    for (bx, by) in [(sm - 3.6, 109.6), (sm - 2., 110.8), (sm - 4.6, 111.)] {
        p.shape((bx - 2., by - 2., bx + 2., by + 2.), |x, y| circle(x, y, bx, by, 1.1), |x, y| (ball(x, y, bx, by, 1.1, rgb(0x8f1028), rgb(0xff5a76), 0.8), 1.));
    }

    // The near drift over everyone's feet, its glints.
    p.shape(ALL, |x, y| front_drift(x) - y, |x, y| {
        let depth = ((y - front_drift(x)) / 22.).clamp(0., 1.);
        let mut c = mix(snow_top, snow_low, depth * 0.5);
        if rnd((x * 2.) as u32, (y * 2.) as u32 ^ 0x5bd1) < 0.012 {
            c = [1., 1., 1.];
        }
        (c, 0.9 * smooth(0., 110., x))
    });
    // The light on the drift's crest.
    p.shape(ALL, |x, y| (y - front_drift(x) - 1.).abs() - 0.8, |x, _| ([1., 1., 1.], 0.7 * smooth(0., 110., x)));
    let _ = snow_top;
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scene_is_painted_with_room_around() {
        let p = paint();
        assert_eq!((p.w, p.h), ((W * SCALE) as usize, (H * SCALE) as usize));
        // The tree's middle is opaque, the top left corner clear.
        let at = |x: f32, y: f32| p.px[(y * SCALE) as usize * p.w + (x * SCALE) as usize][3];
        assert!(at(TREE_X, 120.) > 0.95);
        assert!(at(2., 2.) < 0.05);
    }

    #[test]
    fn the_lights_hang_on_the_tree() {
        for (x, y) in light_spots() {
            assert!((x - TREE_X).abs() < TREE_HALF && y < TREE_BASE, "{x} {y}");
        }
    }
}
