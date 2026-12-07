//! Stranger Things: a small town in the eighties, at night. The painting (`assets/stranger/scene.jpg`): a
//! street at the edge of the woods in the fog, a red sky boiling over the trees, a kid by his bike at the
//! right, its lamp lit. Over it: lightning in the red clouds, the fog drifting, ash floating up, the
//! lamp and a porch light flickering. The creature (`assets/stranger/creature.png`, a thing of black
//! roots) climbs out of a rift opening red in the ground; the lights go out as it does. In front of
//! everything: a string of colored bulbs along the top, twinkling, panicking as the keys' rhythm rises.
//! Roots creep over the panes' corners while nothing is typed; the machine's load tips the window over
//! to the other side (a red veil, ash everywhere, lightning more often).

use std::f32::consts::PI;
use std::sync::Arc;

use gpui::{AnyElement, Bounds, Image, ImageFormat, PathBuilder, Pixels, Window, canvas, fill, point, prelude::*, px};

use super::colors::hex;
use super::live::{APPROACH, Frame, Kind, OUT, SETTLE, View, creature_at, disc, rand, smooth};

/// The painting, decoded once.
pub(super) fn scene() -> Arc<Image> {
    thread_local! {
        static SCENE: Arc<Image> = Arc::new(Image::from_bytes(ImageFormat::Jpeg, include_bytes!("../../../assets/stranger/scene.jpg").to_vec()));
    }
    SCENE.with(Arc::clone)
}

pub(super) fn creature() -> Arc<Image> {
    thread_local! {
        static CREATURE: Arc<Image> = Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../../assets/stranger/creature.png").to_vec()));
    }
    CREATURE.with(Arc::clone)
}

/// In the painting (fractions of it): the bike's lamp, the porch light, the street the creature comes
/// out of, the bottom of the red clouds.
const LAMP: (f32, f32) = (0.528, 0.761);
const PORCH: (f32, f32) = (0.987, 0.48);
pub(super) const GROUND: f32 = 0.86;
const CLOUDS: f32 = 0.36;

/// The lightning now: how bright (0 to 1), and which strike (for its shape).
fn lightning(f: &Frame) -> (f32, u32) {
    const SLOT: f32 = 1.6;
    let slot = (f.t / SLOT) as u32;
    // Rare in a calm night; often with the creature out or the load high.
    let chance = 0.05 + 0.45 * f.storm + if f.rise().is_some() { 0.4 } else { 0. };
    if rand(slot, 91) >= chance {
        return (0., slot);
    }
    // Two quick flashes, the second weaker.
    let p = (f.t / SLOT).fract();
    let pulse = |at: f32, k: f32| k * (-((p - at) / 0.025).powi(2)).exp();
    ((pulse(0.04, 1.) + pulse(0.14, 0.6)).min(1.), slot)
}

pub(super) fn paint(b: Bounds<Pixels>, f: Frame, window: &mut Window) {
    let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    let (flash, strike) = lightning(&f);
    if flash > 0.02 {
        bolt(&f.view, strike, flash, window);
    }
    fog(f.t, &f.view, window);
    lights(&f, window);
    sign(&f, window);
    rift(&f, window);
    ash(f.t, 50 + (90. * f.storm) as u32, 0.55, x0, y0, w, h, window);
}

/// A bolt in the red clouds, and their glow around it.
fn bolt(view: &View, strike: u32, flash: f32, window: &mut Window) {
    let u0 = 0.08 + 0.84 * rand(strike, 92);
    let (gx, gy) = view.at(u0, CLOUDS * 0.4);
    disc(window, gx, gy, view.w * 0.22, hex(0xff3050, 0.16 * flash));
    disc(window, gx, gy, view.w * 0.09, hex(0xff9fb0, 0.18 * flash));
    let mut points = vec![view.at(u0, 0.0)];
    let (mut u, mut v) = (u0, 0.0);
    for k in 0..9 {
        u += (rand(strike * 16 + k, 93) - 0.5) * 0.05;
        v += CLOUDS / 9. * (0.7 + 0.6 * rand(strike * 16 + k, 94));
        points.push(view.at(u, v.min(CLOUDS)));
    }
    for (width, color) in [(7., hex(0xff4060, 0.3 * flash)), (2.2, hex(0xffe0ea, 0.95 * flash))] {
        let mut path = PathBuilder::stroke(px(width));
        path.move_to(point(px(points[0].0), px(points[0].1)));
        for &(x, y) in &points[1..] {
            path.line_to(point(px(x), px(y)));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
}

/// The fog drifting low over the street.
fn fog(t: f32, view: &View, window: &mut Window) {
    for i in 0..12 {
        let (r1, r2, r3) = (rand(i, 101), rand(i, 102), rand(i, 103));
        let u = (r1 + t * (0.004 + 0.006 * r2) * if i % 2 == 0 { 1. } else { -1. }).rem_euclid(1.2) - 0.1;
        let (x, y) = view.at(u, 0.78 + 0.2 * r3);
        disc(window, x, y, view.h * (0.12 + 0.1 * r2), hex(0x7f9aa4, 0.06));
    }
}

/// The bike's lamp and the porch light, flickering: now and then, more with the creature near, out.
fn lights(f: &Frame, window: &mut Window) {
    let near = if f.coming.is_some() { 0.45 } else { 0.008 };
    for (i, (u, v), size) in [(0, LAMP, 0.035), (1, PORCH, 0.03)] {
        let tick = (f.t * 11.) as u32;
        let on = if rand(tick * 2 + i, 33) < near { 0.15 } else { 0.95 + 0.05 * (f.t * 1.5 + i as f32).sin() };
        let (x, y) = f.view.at(u, v);
        // The bike's lamp: its beam through the fog, toward the woods on the left, wide enough to show
        // past the panes.
        if i == 0 {
            beam(f, x, y, on, window);
        }
        disc(window, x, y, f.view.w * size * 2.2, hex(0xfff0c8, 0.07 * on));
        disc(window, x, y, f.view.w * size, hex(0xfff4d8, 0.16 * on));
        disc(window, x, y, f.view.w * size * 0.25, hex(0xffffff, 0.35 * on));
    }
}

/// The lamp's beam: two cones from the lamp to the left (a wide soft one, a narrow bright one), fading
/// with the distance, the fog lit where it ends.
fn beam(f: &Frame, x: f32, y: f32, on: f32, window: &mut Window) {
    let (w, h) = (f.view.w, f.view.h);
    let sway = (f.t * 0.6).sin() * h * 0.004;
    for (reach, up, down, alpha) in [(0.55, 0.16, 0.13, 0.22), (0.42, 0.06, 0.05, 0.3)] {
        let far = x - w * reach;
        let mut cone = PathBuilder::fill();
        cone.move_to(point(px(x), px(y - h * 0.006)));
        cone.line_to(point(px(far), px(y - h * up + sway)));
        cone.line_to(point(px(far), px(y + h * down + sway)));
        cone.line_to(point(px(x), px(y + h * 0.006)));
        cone.close();
        if let Ok(path) = cone.build() {
            window.paint_path(path, gpui::linear_gradient(90., gpui::linear_color_stop(hex(0xfff2d0, 0.), 0.), gpui::linear_color_stop(hex(0xfff2d0, alpha * on), 1.)));
        }
    }
    // The fog lit along the beam.
    for k in 1..6 {
        let d = k as f32 / 6.;
        disc(window, x - w * 0.5 * d, y + sway * d, h * (0.04 + 0.1 * d), hex(0xfff0c8, 0.07 * (1. - d) * on));
    }
    disc(window, x, y, h * 0.03, hex(0xffffff, 0.6 * on));
}

/// Where the sign hangs in the painting (its middle), and its letters' height (of the painting's).
const SIGN: (f32, f32) = (0.5, 0.17);
const SIGN_HEIGHT: f32 = 0.06;

/// The sign's letters, as neon tubes: lines through points in a letter's box (0 to 1 down, its width
/// across), and each letter's width.
fn letters() -> Vec<(f32, Vec<Vec<(f32, f32)>>)> {
    let arc = |cx: f32, cy: f32, rx: f32, ry: f32, from: f32, to: f32| -> Vec<(f32, f32)> {
        (0..=16).map(|k| {
            let a = from + (to - from) * k as f32 / 16.;
            (cx + a.cos() * rx, cy + a.sin() * ry)
        }).collect()
    };
    let r = {
        let mut bowl = vec![(0., 1.), (0., 0.), (0.3, 0.)];
        bowl.extend(arc(0.3, 0.25, 0.27, 0.25, -PI / 2., PI / 2.));
        bowl.push((0., 0.5));
        vec![bowl, vec![(0.26, 0.5), (0.58, 1.)]]
    };
    let o = vec![arc(0.31, 0.5, 0.31, 0.5, 0., 2. * PI)];
    let n = vec![vec![(0., 1.), (0., 0.), (0.58, 1.), (0.58, 0.)]];
    let i = vec![vec![(0.0, 0.), (0.0, 1.)]];
    let e = vec![vec![(0.52, 0.), (0., 0.), (0., 1.), (0.52, 1.)], vec![(0., 0.5), (0.4, 0.5)]];
    vec![(0.58, r), (0.62, o), (0.58, n.clone()), (0.58, n), (0.0, i), (0.52, e)]
}

/// How lit each letter of the sign is (0 to 1): lighting up with a buzz at the start, a letter
/// stuttering now and then, sputtering with the keys' rhythm, dying as the creature comes, out while
/// it is, lit again after.
fn sign_lit(f: &Frame, k: u32) -> f32 {
    let buzz = |since: f32, length: f32| -> f32 {
        // Lighting up: each letter on and off at random, more and more on.
        if since >= length {
            return 1.;
        }
        if rand((f.t * 12.) as u32 * 7 + k, 171) < smooth(0., length, since) { 1. } else { 0.1 }
    };
    let mut lit = buzz(f.t, 2.5);
    if let Some((_, q)) = f.coming {
        let s = q - APPROACH;
        lit *= if s < 0. {
            if rand((f.t * 14.) as u32 * 5 + k, 172) < q / APPROACH * 0.7 { 0.08 } else { 1. }
        } else if s < OUT {
            0.04
        } else {
            buzz(s - OUT, SETTLE)
        };
    }
    let slot = (f.t / 3.) as u32;
    if rand(slot * 13 + k, 173) < 0.08 && (f.t / 3.).fract() < 0.15 && rand((f.t * 20.) as u32 + k, 174) < 0.5 {
        lit *= 0.15;
    }
    if rand((f.t * 12.) as u32 * 3 + k, 175) < f.rush * 0.45 {
        lit *= 0.1;
    }
    lit
}

/// The sign: « RONNIE » in neon tubes, hanging over the woods on two wires.
fn sign(f: &Frame, window: &mut Window) {
    let h = f.view.h * SIGN_HEIGHT;
    let gap = h * 0.24;
    let letters = letters();
    let total: f32 = letters.iter().map(|(w, _)| w * h).sum::<f32>() + gap * (letters.len() - 1) as f32;
    let (cx, cy) = f.view.at(SIGN.0, SIGN.1);
    let (left, top) = (cx - total / 2., cy - h / 2.);
    // The wires it hangs from.
    for x in [left + h * 0.2, left + total - h * 0.2] {
        let mut wire = PathBuilder::stroke(px(1.));
        wire.move_to(point(px(x), px(f.view.y)));
        wire.line_to(point(px(x), px(top - h * 0.2)));
        if let Ok(path) = wire.build() {
            window.paint_path(path, hex(0x08080a, 0.7));
        }
    }
    let mut x = left;
    for (k, (width, strokes)) in letters.iter().enumerate() {
        let lit = sign_lit(f, k as u32);
        let layers = [
            (0.42, hex(0xff2d55, 0.07 * lit)),
            (0.2, hex(0xff2d55, 0.22 * lit)),
            (0.085, if lit > 0.5 { hex(0xff4a6e, 1.) } else { hex(0x3a1420, 0.9) }),
            (0.03, hex(0xffe0e8, 0.9 * lit)),
        ];
        for (thick, color) in layers {
            for line in strokes {
                let mut tube = PathBuilder::stroke(px(h * thick));
                tube.move_to(point(px(x + line[0].0 * h), px(top + line[0].1 * h)));
                for &(u, v) in &line[1..] {
                    tube.line_to(point(px(x + u * h), px(top + v * h)));
                }
                if let Ok(path) = tube.build() {
                    window.paint_path(path, color);
                }
            }
        }
        x += width * h + gap;
    }
    // Its light on the sky around it.
    let glow: f32 = (0..letters.len() as u32).map(|k| sign_lit(f, k)).sum::<f32>() / letters.len() as f32;
    disc(window, cx, cy, total * 0.7, hex(0xff2d55, 0.06 * glow));
}

/// The rift: a red crack opening in the street, embers rising from it; wide open while the creature is
/// out, closing after.
fn rift(f: &Frame, window: &mut Window) {
    let Some((n, q)) = f.coming else { return };
    let (xr, ground) = creature_at(Kind::Stranger, n, f.view);
    let big = f.view.h / 1000.;
    let open = if q < APPROACH { smooth(0., APPROACH, q) } else { 1. - smooth(APPROACH + OUT * 0.85, APPROACH + OUT + SETTLE, q) };
    if open <= 0. {
        return;
    }
    let half = (30. + 190. * open) * big;
    let salt = n * 100;
    let mut points = Vec::new();
    for k in 0..=14 {
        let a = k as f32 / 14.;
        let jag = (rand(salt + k, 111) - 0.5) * 12. * big * (1. - (2. * a - 1.).abs());
        points.push((xr - half + a * 2. * half, ground + jag));
    }
    let pulse = 0.85 + 0.15 * (f.t * 6.).sin();
    disc(window, xr, ground, half * 1.3, hex(0xff1830, 0.18 * open * pulse));
    for (width, color) in [(14. * big, hex(0xff1a2a, 0.35 * open)), (4. * big, hex(0xff5a4a, 0.95 * open)), (1.5 * big, hex(0xffd8c8, open))] {
        let mut path = PathBuilder::stroke(px(width.max(1.)));
        path.move_to(point(px(points[0].0), px(points[0].1)));
        for &(x, y) in &points[1..] {
            path.line_to(point(px(x), px(y)));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
    // Embers rising out of it.
    for i in 0..40 {
        let (r1, r2, r3) = (rand(i + salt, 121), rand(i + salt, 122), rand(i + salt, 123));
        let life = (q * (0.4 + 0.5 * r1) + r2).fract();
        let x = xr + (r3 - 0.5) * 2. * half + (life * 9. + r1 * 6.).sin() * 10. * big;
        let y = ground - life * (120. + 200. * r1) * big;
        disc(window, x, y, (1.5 + 2. * r2) * big, hex(0xff6a3a, 0.8 * (1. - life) * open));
    }
}

/// Ash floating up slowly, swaying.
#[allow(clippy::too_many_arguments)]
fn ash(t: f32, count: u32, strength: f32, x0: f32, y0: f32, w: f32, h: f32, window: &mut Window) {
    let span = h + 40.;
    for i in 0..count {
        let (r1, r2, r3, r4) = (rand(i, 131), rand(i, 132), rand(i, 133), rand(i, 134));
        let up = (r1 * span + t * (5. + 10. * r2)).rem_euclid(span);
        let x = x0 + r3 * w + (t * 0.5 + r4 * 6.).sin() * 30.;
        let y = y0 + h + 20. - up;
        let a = (0.25 + 0.45 * r4) * strength * (0.6 + 0.4 * (t * 1.7 + r1 * 9.).sin().abs());
        let r = 0.8 + 1.8 * r2;
        disc(window, x, y, r, hex(0xd8cec8, a));
    }
}

/// In front of everything: the other side's veil, ash and the lightning's light when the load is high,
/// the dark as the creature comes out, the string of bulbs along the top.
pub(super) fn front(b: Bounds<Pixels>, f: Frame, window: &mut Window) {
    let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    if f.storm > 0.01 {
        window.paint_quad(fill(b, hex(0x5a0812, 0.2 * f.storm)));
        ash(f.t + 50., (140. * f.storm) as u32, f.storm, x0, y0, w, h, window);
    }
    let (flash, _) = lightning(&f);
    if flash > 0.02 {
        window.paint_quad(fill(b, hex(0xff5068, 0.06 * flash * (0.4 + f.storm))));
    }
    // The lights go out as the creature comes out, then flicker back.
    let dark = f.coming.map_or(0., |(_, q)| {
        let s = q - APPROACH;
        if (0. ..1.8).contains(&s) { 1. - smooth(1.0, 1.8, s) } else { 0. }
    });
    if dark > 0. {
        let flicker = if rand((f.t * 14.) as u32, 141) < 0.25 { 0.5 } else { 1. };
        window.paint_quad(fill(b, hex(0x000000, 0.42 * dark * flicker)));
    }
    bulbs(&f, dark, x0, y0, w, window);
}

/// The string of colored bulbs along the top: twinkling, flickering wildly as the keys' rhythm rises,
/// out when the creature comes out.
fn bulbs(f: &Frame, dark: f32, x0: f32, y0: f32, w: f32, window: &mut Window) {
    const COLORS: [u32; 6] = [0xff3b3b, 0x3bff6b, 0x3b8bff, 0xffd23b, 0xff8a3b, 0xff3bd2];
    const SPAN: f32 = 280.;
    const STEP: f32 = 46.;
    let sag = |x: f32| y0 + 5. + 16. * (PI * (x / SPAN).fract()).sin();
    let mut wire = PathBuilder::stroke(px(1.3));
    wire.move_to(point(px(x0), px(sag(0.))));
    let mut x = 4.;
    while x <= w {
        wire.line_to(point(px(x0 + x), px(sag(x))));
        x += 4.;
    }
    if let Ok(path) = wire.build() {
        window.paint_path(path, hex(0x0c0c0e, 0.85));
    }
    let tick = (f.t * 12.) as u32;
    for i in 0..(w / STEP) as u32 + 1 {
        let x = STEP * 0.5 + i as f32 * STEP;
        let y = sag(x) + 3.;
        // Steady, breathing a little.
        let mut on = 0.9 + 0.1 * (f.t * 0.8 + i as f32 * 1.7).sin();
        if rand(i * 31 + tick, 151) < f.rush * 0.7 {
            on = if rand(i + tick * 7, 152) < 0.5 { 0.05 } else { 1. };
        }
        on *= 1. - 0.95 * dark;
        let color = COLORS[i as usize % COLORS.len()];
        window.paint_quad(fill(Bounds::new(point(px(x0 + x - 2.), px(y - 3.)), gpui::size(px(4.), px(4.))), hex(0x1a1a1a, 0.95)));
        disc(window, x0 + x, y + 5., 16., hex(color, 0.16 * on));
        disc(window, x0 + x, y + 5., 4., hex(color, 0.25 + 0.75 * on));
        disc(window, x0 + x - 1., y + 4., 1.4, hex(0xffffff, 0.6 * on));
    }
}

/// Roots creeping over a pane from its bottom corners, `drift` long (0 to 1), stirring slowly.
pub(super) fn drift(drift: f32, t: f32) -> AnyElement {
    canvas(|_, _, _| {}, move |b, _, window, _| {
        let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        for i in 0..12u32 {
            let (r1, r2, r3) = (rand(i, 161), rand(i, 162), rand(i, 163));
            // Four from each corner, four from the bottom edge.
            let (sx, base) = match i / 4 {
                0 => (r1 * 30., -PI / 2. + 0.4 + 0.7 * r2),
                1 => (w - r1 * 30., -PI / 2. - 0.4 - 0.7 * r2),
                _ => (w * (0.15 + 0.7 * r1), -PI / 2. + (r2 - 0.5) * 0.8),
            };
            let reach = drift * (70. + 150. * r3) * if i / 4 == 2 { 0.5 } else { 1. };
            const STEPS: usize = 14;
            let mut points = vec![(x0 + sx, y0 + h + 2.)];
            let mut a = base;
            for k in 1..=STEPS {
                a += 0.22 * ((k as f32 * 0.7 + i as f32 + t * 0.35).sin());
                let (px_, py_) = points[k - 1];
                points.push((px_ + a.cos() * reach / STEPS as f32, py_ + a.sin() * reach / STEPS as f32));
            }
            // Thick at the root, thin at the tip.
            for k in 0..STEPS {
                let width = 1. + 5. * (1. - k as f32 / STEPS as f32) * (0.5 + 0.5 * drift);
                let mut seg = PathBuilder::stroke(px(width));
                seg.move_to(point(px(points[k].0), px(points[k].1)));
                seg.line_to(point(px(points[k + 1].0), px(points[k + 1].1)));
                if let Ok(path) = seg.build() {
                    window.paint_path(path, hex(0x140609, 0.92));
                }
            }
            // A red vein along it.
            let mut vein = PathBuilder::stroke(px(0.8));
            vein.move_to(point(px(points[0].0 + 1.), px(points[0].1)));
            for &(x, y) in &points[1..STEPS] {
                vein.line_to(point(px(x + 1.), px(y)));
            }
            if let Ok(path) = vein.build() {
                window.paint_path(path, hex(0xc01a2a, 0.45));
            }
        }
    })
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}
