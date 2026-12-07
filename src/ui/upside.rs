//! The Stranger Things theme on the glass and inside the terminals (the painting behind the glass is
//! `shell::stranger`). In each terminal, behind the text: the wall of letters, a colored bulb over
//! each, the bulbs spelling a word now and then; spores rising, the other side's red glow at the foot.
//! On the glass: roots of the other side lying along the panes' top edges, their tendrils hanging,
//! the growth creeping in from the corners, a string of colored bulbs hanging under the header's
//! capsules. All of it goes dark as the creature comes out, and flickers with the keys' rhythm
//! (`set_mood`, from the painting's clock). Nothing here takes the pointer.

use std::f32::consts::PI;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use gpui::{AnyElement, Bounds, BoxShadow, PathBuilder, Window, canvas, div, fill, point, prelude::*, px, relative, size};

use super::colors::hex;

/// The bulbs' colors, as on the wall: red, green, blue, yellow, orange, pink.
const BULBS: [u32; 6] = [0xff3b3b, 0x3bff6b, 0x3b8bff, 0xffd23b, 0xff8a3b, 0xff3bd2];

/// The wall's three rows, as painted.
const ROWS: [&str; 3] = ["ABCDEFGH", "IJKLMNOPQ", "RSTUVWXYZ"];
/// What the bulbs spell, again and again.
const WORDS: [&str; 1] = ["MATHEO"];
/// A letter's place on the wall, a row's height.
const CELL: f32 = 30.;
const ROW: f32 = 50.;

static DARK: AtomicU32 = AtomicU32::new(0);
static RUSH: AtomicU32 = AtomicU32::new(0);

/// The mood of the night, set each frame by the painting's clock: how dark it is as the creature
/// comes out (0 to 1), how close the keys' rhythm is to drawing it (0 to 1).
pub fn set_mood(dark: f32, rush: f32) {
    DARK.store(dark.to_bits(), Ordering::Relaxed);
    RUSH.store(rush.to_bits(), Ordering::Relaxed);
}

fn dark() -> f32 {
    f32::from_bits(DARK.load(Ordering::Relaxed))
}

fn rush() -> f32 {
    f32::from_bits(RUSH.load(Ordering::Relaxed))
}

fn clock() -> f32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

/// A number in [0, 1) for `i` and `k`, always the same.
fn rnd(i: u32, k: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b1) ^ k.wrapping_mul(0x85eb_ca77) ^ 0x5b1d_0e7a;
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

/// How lit a bulb is (0 to 1) from its steady light: out in the dark, wild with a fast rhythm.
fn lit(steady: f32, i: u32, t: f32) -> f32 {
    let tick = (t * 12.) as u32;
    let mut on = steady;
    if rnd(i * 31 + tick, 151) < rush() * 0.7 {
        on = if rnd(i + tick * 7, 152) < 0.5 { 0.05 } else { 1. };
    }
    on * (1. - 0.95 * dark())
}

// ———————————————————————————————————————— in the terminals

/// The word being spelled and how far into it (seconds), if any: a word every 24 s, its letters
/// one by one.
fn spelling(t: f32) -> Option<(&'static str, f32)> {
    const EVERY: f32 = 24.;
    const FROM: f32 = 9.;
    let n = (t / EVERY) as usize;
    let q = t - n as f32 * EVERY - FROM;
    let word = WORDS[n % WORDS.len()];
    (q >= 0. && q < word.len() as f32 * LETTER + 1.).then_some((word, q))
}

/// Each letter of a word: lit this long, then the next.
const LETTER: f32 = 0.95;

/// The scene for a pane, behind its text: the glow at the foot, the spores, the wall of letters at the
/// bottom right.
pub fn scene() -> AnyElement {
    let t = clock();
    let mut layer = div().absolute().top_0().left_0().size_full().overflow_hidden();
    // The other side's glow along the foot.
    layer = layer.child(
        div()
            .absolute()
            .left_0()
            .bottom_0()
            .w_full()
            .h(px(60.))
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(hex(0xff1e32, 0.), 0.), gpui::linear_color_stop(hex(0xff1e32, 0.09 * (1. - 0.6 * dark())), 1.))),
    );
    // Spores rising slowly, swaying.
    for i in 0..28u32 {
        let speed = 0.012 + rnd(i, 1) * 0.02;
        let y = 1.04 - (rnd(i, 2) + t * speed) % 1.08;
        let x = (rnd(i, 5) + (t * (0.3 + rnd(i, 3) * 0.4) + rnd(i, 4) * 2. * PI).sin() * 0.015).rem_euclid(1.);
        let size = 1.4 + rnd(i, 6) * 2.4;
        let alpha = (0.14 + rnd(i, 7) * 0.24) * (0.6 + 0.4 * (t * 1.3 + rnd(i, 8) * 9.).sin().abs());
        layer = layer.child(div().absolute().left(relative(x)).top(relative(y)).size(px(size)).rounded_full().bg(hex(0xe8dcd4, alpha)));
    }
    layer.child(wall(t)).into_any_element()
}

/// The wall: the letters painted in three rows, a wire along each, a bulb over each letter.
fn wall(t: f32) -> AnyElement {
    let wide = CELL * 9. + 24.;
    let high = ROW * 3. + 8.;
    let word = spelling(t);
    // The letter lit now in the word, if one.
    let now = word.and_then(|(w, q)| {
        let k = (q / LETTER) as usize;
        (k < w.len() && (q / LETTER).fract() < 0.78).then(|| w.as_bytes()[k])
    });
    let mut wall = div().absolute().right(px(18.)).bottom(px(12.)).w(px(wide)).h(px(high));
    // The wires, sagging between the bulbs.
    wall = wall.child(
        canvas(|_, _, _| {}, move |b, _, window, _| {
            let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
            for (r, row) in ROWS.iter().enumerate() {
                let y = y0 + 6. + r as f32 * ROW;
                let n = row.len() as f32;
                let left = x0 + 12. + (9. - n) * CELL / 2.;
                let mut wire = PathBuilder::stroke(px(1.1));
                wire.move_to(point(px(left - 8.), px(y)));
                let mut x = left - 8.;
                let end = left + n * CELL + 8.;
                while x <= end {
                    let u = ((x - left) / CELL).rem_euclid(1.);
                    wire.line_to(point(px(x), px(y + 4. * (PI * u).sin())));
                    x += 3.;
                }
                if let Ok(path) = wire.build() {
                    window.paint_path(path, hex(0x0c0a0c, 0.55));
                }
            }
        })
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    );
    for (r, row) in ROWS.iter().enumerate() {
        let n = row.len() as f32;
        let left = 12. + (9. - n) * CELL / 2.;
        for (k, ch) in row.bytes().enumerate() {
            let i = (r * 10 + k) as u32;
            let x = left + (k as f32 + 0.5) * CELL;
            let y = 6. + r as f32 * ROW;
            let color = BULBS[(i as usize * 5 + r) % BULBS.len()];
            let this = now == Some(ch);
            // Steady and faint, dimmer while a word is spelled, blazing on its letter.
            let steady = if this { 1. } else if word.is_some() { 0.12 } else { 0.32 + 0.1 * (t * (0.7 + rnd(i, 20)) + rnd(i, 21) * 6.).sin() };
            let on = lit(steady, i, t);
            // The socket, then the bulb.
            wall = wall.child(div().absolute().left(px(x - 1.5)).top(px(y - 1.)).w(px(3.)).h(px(4.)).bg(hex(0x141414, 0.8)));
            let bulb = div().absolute().left(px(x - 3.)).top(px(y + 2.)).w(px(6.)).h(px(9.)).rounded(px(3.)).bg(hex(color, 0.25 + 0.75 * on));
            wall = wall.child(if this && on > 0.3 { bulb.shadow(glow(color, 0.9 * on, 26., 4.)) } else { bulb.shadow(glow(color, 0.5 * on, 8., 0.)) });
            // The letter, painted: each a little off its line, lit by its bulb.
            let jitter = (rnd(i, 22) - 0.5) * 5.;
            let paint = if this { hex(0xfff2e0, 0.2 + 0.5 * on) } else { hex(0xefe6da, 0.16) };
            wall = wall.child(
                div()
                    .absolute()
                    .left(px(x - CELL / 2.))
                    .top(px(y + 15. + jitter))
                    .w(px(CELL))
                    .flex()
                    .justify_center()
                    .text_size(px(21. + rnd(i, 23) * 4.))
                    .font_weight(gpui::FontWeight::BLACK)
                    .text_color(paint)
                    .child(String::from(ch as char)),
            );
        }
    }
    wall.into_any_element()
}

// ———————————————————————————————————————— on the glass

/// A root: a line through `points`, thick at its start, thin at its end, as one shape.
fn root(window: &mut Window, points: &[(f32, f32)], from: f32, to: f32, color: gpui::Hsla) {
    if points.len() < 2 {
        return;
    }
    let n = points.len();
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    for k in 0..n {
        let (a, b) = (points[k.saturating_sub(1)], points[(k + 1).min(n - 1)]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt().max(0.001);
        let half = (from + (to - from) * k as f32 / (n - 1) as f32) / 2.;
        let (nx, ny) = (-dy / l * half, dx / l * half);
        left.push((points[k].0 + nx, points[k].1 + ny));
        right.push((points[k].0 - nx, points[k].1 - ny));
    }
    let mut path = PathBuilder::fill();
    path.move_to(point(px(left[0].0), px(left[0].1)));
    for &(x, y) in left.iter().skip(1).chain(right.iter().rev()) {
        path.line_to(point(px(x), px(y)));
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn line(window: &mut Window, points: &[(f32, f32)], width: f32, color: gpui::Hsla) {
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(point(px(points[0].0), px(points[0].1)));
    for &(x, y) in &points[1..] {
        path.line_to(point(px(x), px(y)));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn disc(window: &mut Window, x: f32, y: f32, r: f32, color: gpui::Hsla) {
    window.paint_quad(fill(Bounds::new(point(px(x - r), px(y - r)), size(px(r * 2.), px(r * 2.))), color).corner_radii(px(r)));
}

/// A tendril from `start`, heading `angle`, `reach` long, curling as it goes and stirring slowly.
fn tendril(start: (f32, f32), angle: f32, reach: f32, curl: f32, seed: u32, t: f32) -> Vec<(f32, f32)> {
    const STEPS: usize = 10;
    let mut points = vec![start];
    let mut a = angle;
    for k in 1..=STEPS {
        a += curl / STEPS as f32 + 0.12 * (k as f32 * 0.8 + seed as f32 + t * 0.4).sin();
        let (x, y) = points[k - 1];
        points.push((x + a.cos() * reach / STEPS as f32, y + a.sin() * reach / STEPS as f32));
    }
    points
}

const ROOT: u32 = 0x150709;
const VEIN: u32 = 0xd0202e;

/// Roots of the other side lying along a pane of glass's top edge, rising over it a little, their
/// tendrils hanging on the glass, a red vein pulsing in them. `seed` makes each panel's its own. Put
/// among the panel's children (out of a panel that clips: see the terminals').
pub fn vines(seed: u32) -> AnyElement {
    canvas(|_, _, _| {}, move |b, _, window, _| {
        let t = clock();
        let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
        let w = f32::from(b.size.width);
        // The edge of the glass, in the strip.
        let edge = y0 + 9.;
        let along = |x: f32| edge + 2.2 * (x * 0.045 + seed as f32).sin() + 1.4 * (x * 0.13 + seed as f32 * 0.7).sin();
        // Two roots along the edge, twisting round each other, thin toward the ends.
        for (k, lift) in [(0u32, -1.5f32), (1, 1.5)] {
            let mut points = Vec::new();
            let mut x = 0.;
            while x <= w {
                points.push((x0 + x, along(x) + lift * (x * 0.06 + k as f32 * 2.).sin()));
                x += 6.;
            }
            let half = points.len() / 2;
            root(window, &points[..=half].iter().rev().copied().collect::<Vec<_>>(), 4.2, 1., hex(ROOT, 0.92));
            root(window, &points[half..], 4.2, 1., hex(ROOT, 0.92));
        }
        // The tendrils: hanging on the glass, a few curling up over the edge.
        let pulse = 0.5 + 0.5 * (t * 1.4 + seed as f32).sin();
        let count = ((w / 70.) as u32).clamp(3, 18);
        for i in 0..count {
            let u = (i as f32 + 0.2 + 0.6 * rnd(seed, i * 5)) / count as f32;
            let x = x0 + u * w;
            let up = rnd(seed, i * 5 + 1) < 0.25;
            let reach = if up { 6. + 8. * rnd(seed, i * 5 + 2) } else if rnd(seed, i * 5 + 3) < 0.2 { 20. + 8. * rnd(seed, i * 5 + 2) } else { 7. + 9. * rnd(seed, i * 5 + 2) };
            let angle = if up { -PI / 2. } else { PI / 2. } + (rnd(seed, i * 5 + 4) - 0.5) * 1.1;
            let curl = (rnd(seed, i * 5 + 3) - 0.5) * 2.4;
            let points = tendril((x, along(x - x0)), angle, reach, curl, seed * 31 + i, t);
            root(window, &points, 3., 0.6, hex(ROOT, 0.9));
            let tip = points[points.len() - 1];
            if !up {
                disc(window, tip.0, tip.1, 2.6, hex(VEIN, 0.2 * pulse));
            }
        }
        // The vein, glowing in the thickest root.
        let mut vein = Vec::new();
        let mut x = w * 0.08;
        while x <= w * 0.92 {
            vein.push((x0 + x, along(x) - 1.5 * (x * 0.06).sin()));
            x += 6.;
        }
        if vein.len() > 1 {
            line(window, &vein, 0.9, hex(VEIN, 0.35 + 0.3 * pulse));
        }
    })
    .absolute()
    .top(px(-9.))
    .left(px(18.))
    .right(px(18.))
    .h(px(40.))
    .into_any_element()
}

/// The growth creeping in from the top left and bottom right corners of a pane of glass: roots
/// branching on it, a red haze, stirring slowly. Behind the panel's content, clipped by its corners.
pub fn corners() -> AnyElement {
    canvas(|_, _, _| {}, move |b, _, window, _| {
        let t = clock();
        let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let fade = 1. - 0.6 * dark();
        // From each corner: where, which way into the glass.
        for (c, (cx, cy), into) in [(0u32, (x0, y0), PI / 4.), (1, (x0 + w, y0 + h), PI * 1.25)] {
            disc(window, cx, cy, 110., hex(0x8a0f1c, 0.07 * fade));
            disc(window, cx, cy, 50., hex(0x8a0f1c, 0.08 * fade));
            for i in 0..6u32 {
                let s = c * 100 + i;
                let angle = into + (i as f32 / 5. - 0.5) * 1.5 + (rnd(s, 40) - 0.5) * 0.25;
                let reach = 60. + 90. * rnd(s, 41);
                let points = tendril((cx, cy), angle, reach, (rnd(s, 42) - 0.5) * 1.6, s, t * 0.5);
                root(window, &points, 5., 0.7, hex(ROOT, 0.7));
                // A branch from its middle.
                let k = 4 + (rnd(s, 43) * 3.) as usize;
                let side = if rnd(s, 44) < 0.5 { -1. } else { 1. };
                let branch = tendril(points[k], angle + side * (0.6 + 0.5 * rnd(s, 45)), reach * 0.45, side * 0.8, s + 7, t * 0.5);
                root(window, &branch, 2.4, 0.5, hex(ROOT, 0.65));
                // Its vein.
                line(window, &points[..8], 0.7, hex(VEIN, 0.28 * fade));
            }
        }
    })
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// A string of colored bulbs hanging under a pane of glass (the header's capsules), out of it:
/// twinkling, wild with a fast rhythm, out as the creature comes out.
pub fn bulbs(seed: u32) -> AnyElement {
    canvas(|_, _, _| {}, move |b, _, window, _| {
        let t = clock();
        let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
        let w = f32::from(b.size.width);
        const STEP: f32 = 34.;
        let n = ((w / STEP) as usize).max(2);
        let step = w / n as f32;
        // The wire, sagging between the hooks under the glass.
        let sag = |x: f32| y0 + 1. + 7. * (PI * (x / step).rem_euclid(1.)).sin();
        let mut wire = PathBuilder::stroke(px(1.2));
        wire.move_to(point(px(x0), px(sag(0.))));
        let mut x = 3.;
        while x <= w {
            wire.line_to(point(px(x0 + x), px(sag(x))));
            x += 3.;
        }
        if let Ok(path) = wire.build() {
            window.paint_path(path, hex(0x0c0c0e, 0.9));
        }
        for i in 0..n {
            let x = (i as f32 + 0.5) * step;
            let y = sag(x) + 2.;
            let k = seed * 17 + i as u32;
            let on = lit(0.85 + 0.15 * (t * (0.8 + rnd(k, 60)) + rnd(k, 61) * 6.).sin(), k, t);
            let color = BULBS[(seed as usize + i) % BULBS.len()];
            window.paint_quad(fill(Bounds::new(point(px(x0 + x - 2.), px(y - 2.)), size(px(4.), px(4.))), hex(0x1a1a1a, 0.95)));
            disc(window, x0 + x, y + 5., 13., hex(color, 0.14 * on));
            disc(window, x0 + x, y + 5., 3.5, hex(color, 0.3 + 0.7 * on));
            disc(window, x0 + x - 1., y + 4., 1.2, hex(0xffffff, 0.6 * on));
        }
    })
    .absolute()
    .left(px(22.))
    .right(px(22.))
    .bottom(px(-20.))
    .h(px(20.))
    .into_any_element()
}
