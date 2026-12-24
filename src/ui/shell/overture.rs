//! The Obsidienne theme's startup screen: a spotlight flickers on over a giant record, a slab for each tab
//! rises out of it, they draw together while it spins up, and burst apart as « Ronnie » strikes, cut in
//! metal; then the name flies to its place in the column. A click or a key skips it (see `splash`, which
//! times it and shows it).
//!
//! The floor (the record, the light, the glow) is worked out by the processor, pixel by pixel; the slabs
//! and the letters are shapes.

use std::f32::consts::TAU;
use std::sync::Arc;

use gpui::{Background, Bounds, ContentMask, Hsla, Path, PathBuilder, Pixels, Point, RenderImage, Window, linear_color_stop, linear_gradient, point, px, size};

use super::obsidian::{self, Face, Stroke, mix};
use super::{hex, slabs, with_alpha_hsla};
use crate::theme::Stone;
use crate::ui::colors::{stone, stone_rgb, stone_worn};

/// When the name strikes, and when all is over (seconds).
const HIT: f32 = 2.75;
pub(super) const END: f32 = 5.;
const EYE: f32 = 1100.;
/// The record: its radius, its groove's edge, its label's; how far under the eye's axis it lies.
const RIM: f32 = 640.;
const FACE: f32 = 628.;
const LABEL: f32 = 170.;
const UNDER: f32 = 170.;
/// The slabs: half their width, their height, half their depth.
const STONE: (f32, f32, f32) = (52., 270., 18.);
/// The colors of the slabs whose tab has none.
const COLORS: [u32; 8] = [0x9fd3e6, 0xc3adf2, 0x9ed9b4, 0xefabd0, 0xf2ae9c, 0xa9b9f7, 0x8fdcd3, 0xe6cd8c];
const DRACULA: [u32; 8] = [0xff79c6, 0xbd93f9, 0x50fa7b, 0x8be9fd, 0xffb86c, 0xd6acff, 0xf1fa8c, 0xff5555];

/// The dark around: in Dracula's, the violet of the aurora.
fn night() -> Hsla {
    if stone_worn() == Stone::Dracula { hex(0x33245e, 1.) } else { stone(0x050408) }
}

fn colors() -> [u32; 8] {
    if stone_worn() == Stone::Dracula { DRACULA } else { COLORS }
}

const DARK: u32 = 0x15121b;
/// The name's size, and how thick its letters are.
const LETTERS: f32 = 240.;
const THICK: f32 = 54.;

fn part(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0., 1.)
}

fn between(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

fn out(x: f32) -> f32 {
    1. - (1. - x).powi(4)
}

fn both(x: f32) -> f32 {
    if x < 0.5 { 4. * x.powi(3) } else { 1. - (2. - 2. * x).powi(3) / 2. }
}

/// Goes past, then settles.
fn back(x: f32) -> f32 {
    1. + 2.4 * (x - 1.).powi(3) + 1.4 * (x - 1.).powi(2)
}

/// Through all the keys (moment, value), smoothly.
fn through(t: f32, keys: &[(f32, f32)]) -> f32 {
    let i = keys[1..keys.len() - 1].iter().take_while(|k| t > k.0).count();
    let (a, b) = (keys[i], keys[i + 1]);
    let h = b.0 - a.0;
    let u = ((t - a.0) / h).clamp(0., 1.);
    let leaving = if i > 0 { (b.1 - keys[i - 1].1) / (b.0 - keys[i - 1].0) * h } else { 0. };
    let arriving = keys.get(i + 2).map_or(0., |c| (c.1 - a.1) / (c.0 - a.0) * h);
    let (u2, u3) = (u * u, u * u * u);
    (2. * u3 - 3. * u2 + 1.) * a.1 + (u3 - 2. * u2 + u) * leaving + (3. * u2 - 2. * u3) * b.1 + (u3 - u2) * arriving
}

/// The spotlight, flickering as it comes on.
fn flicker(t: f32) -> f32 {
    match t {
        t if t < 0.12 => 0.,
        t if t < 0.18 => 0.7,
        t if t < 0.27 => 0.1,
        t if t < 0.33 => 0.85,
        t if t < 0.4 => 0.3,
        _ => 1.,
    }
}

/// A steady pseudo-random number in 0..1.
fn chance(n: f32) -> f32 {
    ((n * 127.1 + 11.7).sin() * 43758.547).rem_euclid(1.)
}

/// From the scene (its origin the record's middle, `y` down, `z` towards the eye) to the window.
#[derive(Clone, Copy)]
struct Camera {
    /// The turned axes, by columns, then where the origin is.
    axes: [[f32; 3]; 3],
    from: [f32; 3],
    fit: f32,
    mid: (f32, f32),
}

impl Camera {
    fn at(t: f32, w: f32, h: f32) -> Self {
        let pitch = through(t, &[(0., -5.), (1.1, -17.), (2.1, -30.), (HIT, -15.), (4.3, -10.), (5., -3.)]);
        let yaw = through(t, &[(0., -115.), (1.1, -62.), (2.1, -20.), (HIT, 0.), (4.3, 7.), (5., 10.)]);
        let near = through(t, &[(0., 420.), (1.1, 40.), (2.1, -330.), (HIT, 60.), (4.3, -90.), (5., 340.)]);
        let hit = t - HIT;
        let shake = if hit > 0. && hit < 0.5 { (1. - hit / 0.5).powi(2) * 14. } else { 0. };
        let (sy, cy) = yaw.to_radians().sin_cos();
        let (sp, cp) = pitch.to_radians().sin_cos();
        // Turned around the upright axis, then around the level one.
        let turn = |x: f32, y: f32, z: f32| {
            let (x, z) = (x * cy + z * sy, z * cy - x * sy);
            [x, y * cp - z * sp, y * sp + z * cp]
        };
        let o = turn(0., UNDER, 0.);
        Self {
            axes: [turn(1., 0., 0.), turn(0., 1., 0.), turn(0., 0., 1.)],
            from: [o[0] + (t * 91.).sin() * shake, o[1] + (t * 77.).cos() * shake, o[2] + near],
            fit: (w / 1440.).min(h / 900.),
            mid: (w / 2., h / 2.),
        }
    }

    fn turned(&self, (x, y, z): (f32, f32, f32)) -> [f32; 3] {
        std::array::from_fn(|i| self.axes[0][i] * x + self.axes[1][i] * y + self.axes[2][i] * z + self.from[i])
    }

    fn see(&self, p: (f32, f32, f32)) -> Point<Pixels> {
        let [x, y, z] = self.turned(p);
        let s = EYE / (EYE - z).max(40.) * self.fit;
        point(px(self.mid.0 + x * s), px(self.mid.1 + y * s))
    }

    /// From a point of the window to one of the record's plane (three numbers: divided by the last one, which
    /// is above 0 where the plane is in front of the eye), as rows of a matrix.
    fn plane(&self) -> [[f32; 3]; 3] {
        // The plane's points (u, 0, v) to the window: a matrix, to turn around.
        let (a, b, o) = (self.axes[0], self.axes[2], self.from);
        let row = |i: usize, mid: f32| [0, 1, 2].map(|k| [a, b, o][k][i] * self.fit - mid * [a, b, o][k][2] / EYE + if k == 2 { mid } else { 0. });
        let m = [row(0, self.mid.0), row(1, self.mid.1), [-a[2] / EYE, -b[2] / EYE, 1. - o[2] / EYE]];
        let co = |r: usize, c: usize| {
            let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let det: f32 = (0..3).map(|c| m[0][c] * co(0, c)).sum();
        std::array::from_fn(|r| std::array::from_fn(|c| co(c, r) / det))
    }
}

fn rgb(c: Hsla) -> [f32; 3] {
    let c = c.to_rgb();
    [c.r, c.g, c.b]
}

/// How far around (0 to 1) from the axis `b` towards `a`, close enough for a pixel: the real one costs too
/// much a million times an image.
#[inline]
fn around(a: f32, b: f32) -> f32 {
    let (p, q) = (a.abs(), b.abs());
    let k = p.min(q) / p.max(q).max(1e-9);
    let k2 = k * k;
    let angle = k * (0.999_866 + k2 * (-0.330_299_5 + k2 * (0.180_141 + k2 * (-0.085_156 + k2 * 0.020_845)))) / TAU;
    let angle = if p > q { 0.25 - angle } else { angle };
    let angle = if b < 0. { 0.5 - angle } else { angle };
    if a < 0. { 1. - angle } else { angle }
}

/// What is left of whole turns.
#[inline]
fn left(x: f32) -> f32 {
    let k = x - x as i32 as f32;
    if k < 0. { k + 1. } else { k }
}

#[inline]
fn far(a: f32, b: f32) -> f32 {
    (a * a + b * b).sqrt()
}

/// The floor's shades, in the stone of the theme worn.
struct Shades {
    night: [f32; 3],
    foot: [f32; 3],
    ring: [f32; 3],
    high: [f32; 3],
    low: [f32; 3],
    edge: [f32; 3],
    hub: [f32; 3],
}

impl Shades {
    fn worn() -> Self {
        Self {
            night: rgb(night()),
            foot: if stone_worn() == Stone::Dracula { rgb(hex(0x6b2a63, 1.)) } else { stone_rgb(0x14121c) },
            ring: stone_rgb(0x221f2b),
            high: stone_rgb(0x1a1722),
            low: stone_rgb(0x08070b),
            edge: stone_rgb(DARK),
            hub: stone_rgb(0x0b0a0f),
        }
    }
}

/// What the floor shows at a moment.
struct Floor {
    shades: Shades,
    light: [f32; 3],
    /// From a pixel to the record's plane.
    plane: [[f32; 3]; 3],
    beam: f32,
    /// How much of the record is seen, how much of its rim is lit, how far its label has turned.
    seen: f32,
    lit: f32,
    turn: f32,
    /// The wave of the strike: how far, how strong.
    wave: (f32, f32),
}

impl Floor {
    fn at(t: f32, light: Hsla, camera: &Camera) -> Self {
        let leave = both(part(t, 4.2, 4.8));
        let wave = if t > HIT {
            (between(0.08, 1.9, out(part(t, HIT, HIT + 0.9))), (1. - part(t, HIT, HIT + 0.8)) * 0.95)
        } else {
            (1., 0.)
        };
        Self {
            shades: Shades::worn(),
            light: rgb(light),
            plane: camera.plane(),
            beam: 0.8 * flicker(t) * (0.75 + 0.25 * part(t, HIT, HIT + 0.1)) * (1. - leave),
            seen: (flicker(t) * 1.1).min(1.) * (1. - part(t, 4.35, 4.72)),
            lit: t / 4.6,
            turn: (t * 70. + part(t, 1.8, HIT).powi(2) * 420. + out(part(t, HIT, 4.4)) * 200.) / 360.,
            wave,
        }
    }

    /// Where a point of the window is on the record's plane.
    #[inline]
    fn on(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let p = &self.plane;
        let k = p[2][0] * x + p[2][1] * y + p[2][2];
        (k > 1e-5).then(|| ((p[0][0] * x + p[0][1] * y + p[0][2]) / k, (p[1][0] * x + p[1][1] * y + p[1][2]) / k))
    }

    /// How much of the record a pixel covers there, the next one `step` away: its edges and its grooves are
    /// softened by it.
    fn foot(&self, x: f32, y: f32, step: f32) -> f32 {
        let r = |x: f32, y: f32| self.on(x, y).map_or(0., |(a, b)| far(a, b));
        let here = r(x, y);
        (r(x, y + step) - here).abs().max((r(x + step, y) - here).abs()).max(0.2)
    }

    /// One pixel, at `x`, `y` in the window `w` × `h`; `foot`: how much of the record one covers there.
    #[inline]
    fn pixel(&self, x: f32, y: f32, w: f32, h: f32, foot: f32) -> [f32; 3] {
        let (u, v) = (x / w, y / h);
        let mut c = self.shades.night;
        let lay = |c: &mut [f32; 3], over: [f32; 3], a: f32| {
            for i in 0..3 {
                c[i] += (over[i] - c[i]) * a;
            }
        };
        if v > 0.4 {
            lay(&mut c, self.shades.foot, (1. - far((u - 0.5) / 0.7, (v - 1.) / 0.6)).max(0.));
        }
        // The beam: a cone from above, gone by the bottom.
        let reach = y + h * 0.3;
        if v < 0.82 && self.beam > 0. && (x - w / 2.).abs() < reach * 0.6 {
            let angle = around((x - w / 2.).abs(), reach);
            lay(&mut c, self.light, 0.46 * (1. - angle / 0.085).max(0.) * (1. - v / 0.82) * self.beam);
        }
        if self.seen <= 0. {
            return c;
        }
        let Some((a, b)) = self.on(x, y) else { return c };
        let r = far(a, b);
        let gone = RIM * self.wave.0 * 1.1;
        if r > (RIM + 130.).max(if self.wave.1 > 0. { gone } else { 0. }) {
            return c;
        }
        let under = c;
        let within = |edge: f32| ((edge - r) / foot + 0.5).clamp(0., 1.);
        if r > RIM {
            lay(&mut c, self.light, 0.34 * (1. - (r - RIM) / 130.).max(0.).powi(2));
        }
        // From the far side, clockwise.
        let turn = around(a, -b);
        lay(&mut c, if turn < self.lit { self.light } else { self.shades.ring }, within(RIM));
        let face = within(FACE);
        if face > 0. {
            let groove = 0.5 + 0.5 * ((left(r * 0.1) * 4. - 2.).abs() * 2.8 - 2.8).clamp(-1., 1.) * (1. - foot / 9.).max(0.);
            let mut disc: [f32; 3] = std::array::from_fn(|i| between(self.shades.low[i], self.shades.high[i], groove));
            lay(&mut disc, self.light, 0.26 * (1. - r / 550.).max(0.));
            // Two gleams across it, from the far side again.
            let k = left(turn - 20. / 360.);
            let gleam = if k > 0.07 && k < 0.18 {
                0.24 * if k < 0.12 { (k - 0.07) / 0.05 } else { (0.18 - k) / 0.06 }
            } else if k > 0.56 && k < 0.70 {
                0.18 * if k < 0.63 { (k - 0.56) / 0.07 } else { (0.70 - k) / 0.07 }
            } else {
                0.
            };
            if gleam > 0. {
                lay(&mut disc, [1.; 3], gleam);
            }
            let label = within(LABEL);
            if label > 0. {
                let half = if left(turn - self.turn) < 0.5 {
                    self.light
                } else {
                    std::array::from_fn(|i| between(self.shades.edge[i], self.light[i], 0.52))
                };
                lay(&mut disc, half, label);
                let ring = ((5. - (r - 141.).abs()) / foot + 0.5).clamp(0., 1.);
                lay(&mut disc, self.shades.edge, ring);
                lay(&mut disc, self.shades.hub, within(22.));
            }
            lay(&mut c, disc, face);
        }
        if self.wave.1 > 0. {
            let k = r / self.wave.0 / 905.;
            if k < 0.70 {
                let white = part(k, 0.54, 0.66);
                let edge = part(k, 0.66, 0.68);
                let color = std::array::from_fn(|i| between(1., self.light[i], edge));
                lay(&mut c, color, white * (1. - part(k, 0.68, 0.70)) * self.wave.1);
            }
        }
        std::array::from_fn(|i| between(under[i], c[i], self.seen))
    }

    /// The whole of it, by as many threads as there are cores (up to eight), see-through by `alpha`.
    fn image(&self, w: f32, h: f32, fine: f32, alpha: f32) -> image::RgbaImage {
        let (iw, ih) = ((w * fine).ceil().max(1.) as u32, (h * fine).ceil().max(1.) as u32);
        let mut out = image::RgbaImage::new(iw, ih);
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8) as u32;
        let line = iw as usize * 4;
        // Lines dealt out in turn: those with the record take the longest.
        let mut shares: Vec<Vec<(usize, &mut [u8])>> = (0..threads).map(|_| Vec::new()).collect();
        for (y, bytes) in out.chunks_exact_mut(line).enumerate() {
            shares[y / 4 % threads as usize].push((y, bytes));
        }
        let a = (alpha * 255.) as u8;
        std::thread::scope(|scope| {
            for share in shares {
                scope.spawn(move || {
                    for (y, bytes) in share {
                        let mut foot = 1.;
                        for (x, p) in bytes.chunks_exact_mut(4).enumerate() {
                            let (px, py) = ((x as f32 + 0.5) / fine, (y as f32 + 0.5) / fine);
                            // (It changes slowly.)
                            if x % 4 == 0 {
                                foot = self.foot(px, py, 1. / fine);
                            }
                            let c = self.pixel(px, py, w, h, foot);
                            // A little noise, for no step between two shades to show.
                            let n = ((x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77)).wrapping_mul(0x2c1b_3c6d);
                            let noise = (n >> 24) as f32 / 255.;
                            p.copy_from_slice(&[(c[2] * 255. + noise) as u8, (c[1] * 255. + noise) as u8, (c[0] * 255. + noise) as u8, a]);
                        }
                    }
                });
            }
        });
        out
    }
}

/// The flash of the strike, stretched over the window.
fn flash(light: Hsla, strong: f32) -> image::RgbaImage {
    let light = rgb(light);
    let mut img = image::RgbaImage::new(96, 60);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let (u, v) = ((x as f32 + 0.5) / 96., (y as f32 + 0.5) / 60.);
        let d = ((u - 0.5) / 0.46).hypot((v - 0.52) / 0.52);
        let k = part(d, 0., 0.34);
        let c: [f32; 3] = std::array::from_fn(|i| between(1., light[i], k));
        let a = between(1., 0.7, k) * (1. - part(d, 0.34, 0.72)) * strong;
        *p = image::Rgba([(c[2] * 255.) as u8, (c[1] * 255.) as u8, (c[0] * 255.) as u8, (a * 255.) as u8]);
    }
    img
}

/// A flat shape, its corners in order around it (convex).
fn shape(corners: &[Point<Pixels>]) -> Path<Pixels> {
    let mut path = Path::new(corners[0]);
    add(&mut path, corners);
    path
}

fn add(path: &mut Path<Pixels>, corners: &[Point<Pixels>]) {
    let st = point(0., 1.);
    for w in corners[1..].windows(2) {
        path.push_triangle((corners[0], w[0], w[1]), (st, st, st));
    }
}

fn down(from: Hsla, to: Hsla) -> Background {
    linear_gradient(180., linear_color_stop(from, 0.), linear_color_stop(to, 1.))
}

/// The slab `i` of 8 around the record: how far around (degrees), how far out, how high.
fn stands(i: usize, t: f32) -> (f32, f32, f32) {
    let i = i as f32;
    let rise = back(part(t, 0.45 + i * 0.15, 1. + i * 0.15));
    let pull = part(t, 1.95, HIT).powi(3);
    let burst = out(part(t, HIT, HIT + 0.85));
    let around = i * 45. + 360. * pull + (180. + (i - 3.5) * 21. - i * 45.) * burst;
    let far = between(between(340., 62., pull), 560., burst);
    let high = rise * between(1., 0.72, pull * (1. - burst)) * (1. + 0.25 * burst) * (1. - both(part(t, 4.25, 4.75)));
    (around, far, high)
}

/// The slabs, the furthest first.
fn stones(t: f32, names: &[(String, Hsla)], camera: &Camera, seen: f32, window: &mut Window) {
    let mut all: Vec<_> = (0..names.len().min(8)).map(|i| (i, stands(i, t))).filter(|(_, (.., high))| *high > 0.01).collect();
    let depth = |around: f32, far: f32| {
        let (sin, cos) = around.to_radians().sin_cos();
        camera.turned((far * sin, 0., far * cos))[2]
    };
    all.sort_by(|a, b| depth(a.1.0, a.1.1).total_cmp(&depth(b.1.0, b.1.1)));
    // (They go dark rather than see-through: their own back would show.)
    let dim = |c: Hsla| mix(night(), c, seen);
    for (i, (around, far, high)) in all {
        let (name, color) = &names[i];
        let (sin, cos) = around.to_radians().sin_cos();
        let (w, h, d) = STONE;
        // On the slab: `x` across, `y` from its foot up (0 to -270), `z` through it, outwards.
        let see = |x: f32, y: f32, z: f32| {
            let z = z + far;
            camera.see((x * cos + z * sin, y * high, z * cos - x * sin))
        };
        let faces = |c: [(f32, f32, f32); 4]| c.map(|(x, y, z)| see(x, y, z));
        // Seen from outside: its corners go clockwise.
        let faced = |c: &[Point<Pixels>; 4]| {
            let cross = |a: Point<Pixels>, b: Point<Pixels>, c: Point<Pixels>| f32::from(b.x - a.x) * f32::from(c.y - a.y) - f32::from(b.y - a.y) * f32::from(c.x - a.x);
            cross(c[0], c[1], c[2]) + cross(c[0], c[2], c[3]) > 0.
        };
        for x in [1., -1.] {
            let side = faces([(x * w, -h, x * d), (x * w, -h, -x * d), (x * w, 0., -x * d), (x * w, 0., x * d)]);
            if faced(&side) {
                window.paint_path(shape(&side), down(dim(*color), dim(mix(stone(0x0b0a0f), *color, 0.25))));
            }
        }
        let top = faces([(-w, -h, -d), (w, -h, -d), (w, -h, d), (-w, -h, d)]);
        if faced(&top) {
            window.paint_path(shape(&top), dim(*color));
        }
        for z in [1., -1.] {
            let front = faces([(-w * z, -h, z * d), (w * z, -h, z * d), (w * z, 0., z * d), (-w * z, 0., z * d)]);
            if !faced(&front) {
                continue;
            }
            // Its edge lit, all around.
            window.paint_path(shape(&front), dim(*color));
            let inner = faces([
                (-(w - 1.3) * z, -h + 1.3, z * d),
                ((w - 1.3) * z, -h + 1.3, z * d),
                ((w - 1.3) * z, -1.3, z * d),
                (-(w - 1.3) * z, -1.3, z * d),
            ]);
            window.paint_path(
                shape(&inner),
                linear_gradient(180., linear_color_stop(dim(stone(0x35303f)), 0.), linear_color_stop(dim(stone(0x100e15)), 0.6)),
            );
            // As large as fits, down to a size under which it is cut.
            let wide: f32 = name.chars().map(|c| obsidian::letter(c).map_or(0.7, |(w, _)| w)).sum();
            let size = (82. / wide.max(1.)).clamp(9., 14.);
            let (text, _) = slabs::outline(|x, y| see((x - w) * z, y - h, z * d), name, 11., 27., 2. * w - 8., size);
            if let Some(text) = text {
                window.paint_path(text, dim(stone(0xeeebf3)));
            }
        }
    }
}

/// « Ronnie » around its middle, its curves cut in straight lines: one list of points per outline.
fn letters() -> Vec<Vec<(f32, f32)>> {
    const CUTS: usize = 5;
    let gap = 0.02;
    let glyphs: Vec<_> = "Ronnie".chars().filter_map(|c| obsidian::letter_in(Face::Logo, c)).collect();
    let mut x = -glyphs.iter().map(|(w, _)| w + gap).sum::<f32>() / 2.;
    // The line's middle to its base, in this font.
    let base = 0.323;
    let mut all: Vec<Vec<(f32, f32)>> = Vec::new();
    for (wide, strokes) in &glyphs {
        let put = |(u, v): (f32, f32)| ((x + u) * LETTERS, (base + v) * LETTERS);
        for stroke in strokes.iter() {
            if let Stroke::Move(to) = stroke {
                all.push(vec![put(*to)]);
                continue;
            }
            let Some(line) = all.last_mut() else { continue };
            let from = *line.last().unwrap();
            match *stroke {
                Stroke::Line(to) => line.push(put(to)),
                Stroke::Curve { by, to } => {
                    let (b, c) = (put(by), put(to));
                    line.extend((1..=CUTS).map(|i| {
                        let k = i as f32 / CUTS as f32;
                        let at = |a: f32, b: f32, c: f32| (1. - k) * (1. - k) * a + 2. * k * (1. - k) * b + k * k * c;
                        (at(from.0, b.0, c.0), at(from.1, b.1, c.1))
                    }));
                }
                Stroke::Cubic { to, .. } => line.push(put(to)),
                Stroke::Move(_) | Stroke::Close => {}
            }
        }
        x += wide + gap;
    }
    all
}

/// The name, cut in metal, `home`: where it flies to in the end, its middle and its letters' size (none: it
/// fades where it is).
fn logo(t: f32, light: Hsla, home: Option<(f32, f32, f32)>, w: f32, h: f32, window: &mut Window) {
    if t <= HIT {
        return;
    }
    thread_local!(static LETTERS_CUT: Vec<Vec<(f32, f32)>> = letters());
    let fit = (w / 1440.).min(h / 900.);
    let gone = both(part(t, 4.2, 4.8));
    let leave = if home.is_some() { gone } else { 0. };
    let seen = if home.is_some() { 1. - part(t, 4.93, 5.) } else { 1. - gone };
    let grow = between(0.35, 1., back(part(t, HIT, HIT + 0.6))) * between(1., 1.06, part(t, HIT, 4.3)) * fit;
    let (hx, hy, hs) = home.unwrap_or((w / 2., h / 2., LETTERS));
    let s = between(grow, hs / LETTERS, leave);
    let (x, y) = (between(0., hx - w / 2., leave), between(-30. * fit, hy - h / 2., leave));
    let swing = ((t - 3.4).max(0.) * 2.2).sin() * 9.;
    let yaw = between(between(-115., 0., out(part(t, HIT, HIT + 0.95))) + swing, 0., leave);
    let pitch = between(between(24., -5., out(part(t, HIT, HIT + 0.9))), 0., leave);
    let ((sy, cy), (sp, cp)) = (yaw.to_radians().sin_cos(), pitch.to_radians().sin_cos());
    let see = |u: f32, v: f32, z: f32| {
        let (a, c) = (u * cy + z * sy, z * cy - u * sy);
        let (b, c) = (v * cp - c * sp, v * sp + c * cp);
        let k = EYE / (EYE - c * s).max(40.);
        point(px(w / 2. + (x + a * s) * k), px(h / 2. + (y + b * s) * k))
    };
    LETTERS_CUT.with(|lines| {
        // Its thickness, in slices, from the furthest to the nearest.
        const SLICES: usize = 6;
        let behind = cy < 0.;
        for i in 0..SLICES {
            let i = if behind { SLICES - 1 - i } else { i };
            let (far, near) = (-THICK * (1. - i as f32 / SLICES as f32), -THICK * (1. - (i + 1) as f32 / SLICES as f32));
            let mut path = Path::new(see(0., 0., far));
            for line in lines {
                for (a, b) in line.iter().zip(line.iter().cycle().skip(1)) {
                    add(&mut path, &[see(a.0, a.1, far), see(b.0, b.1, far), see(b.0, b.1, near), see(a.0, a.1, near)]);
                }
            }
            window.paint_path(path, with_alpha_hsla(mix(stone(DARK), light, 0.10 + 0.62 * i as f32 / (SLICES - 1) as f32), seen));
        }
        let front = if behind { -THICK } else { 0. };
        let mut path = PathBuilder::fill();
        let (mut top, mut foot, mut left, mut right) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for line in lines {
            for (i, p) in line.iter().enumerate() {
                let p = see(p.0, p.1, front);
                (top, foot) = (top.min(p.y.into()), foot.max(p.y.into()));
                (left, right) = (left.min(p.x.into()), right.max(p.x.into()));
                if i == 0 { path.move_to(p) } else { path.line_to(p) }
            }
            path.close();
        }
        let Ok(path) = path.build() else { return };
        if behind {
            window.paint_path(path, with_alpha_hsla(mix(stone(DARK), light, 0.10), seen));
            return;
        }
        // The metal: four shades down the letters, one band after the other.
        let level = |k: f32| f32::from(see(0., (k - 0.5) * LETTERS * 1.1, front).y);
        let stops = [(0.24, 0xffffff), (0.48, 0xc3bccf), (0.53, 0x7d758c), (0.72, 0xe9e5ef)];
        let mask = |x0: f32, y0: f32, x1: f32, y1: f32| {
            Some(ContentMask {
                bounds: Bounds {
                    origin: point(px(x0), px(y0)),
                    size: size(px((x1 - x0).max(0.)), px((y1 - y0).max(0.))),
                },
            })
        };
        let color = |c: u32| with_alpha_hsla(stone(c), seen);
        let (x0, x1) = (left - 4., right + 4.);
        // (Bands meet on whole points: no thin line between them.)
        let edges: Vec<f32> = stops.iter().map(|(k, _)| level(*k).round()).collect();
        window.with_content_mask(mask(x0, top - 4., x1, edges[0]), |w| w.paint_path(path.clone(), color(stops[0].1)));
        // (A gradient spreads over what the mask lets through.)
        for i in 0..3 {
            window.with_content_mask(mask(x0, edges[i], x1, edges[i + 1]), |w| {
                w.paint_path(
                    path.clone(),
                    linear_gradient(180., linear_color_stop(color(stops[i].1), 0.), linear_color_stop(color(stops[i + 1].1), 1.)),
                );
            });
        }
        window.with_content_mask(mask(x0, edges[3], x1, foot + 4.), |w| w.paint_path(path.clone(), color(stops[3].1)));
        // A light runs across it once.
        let sweep = both(part(t, 3.25, 4.15));
        if sweep > 0. && sweep < 1. {
            const ROWS: usize = 8;
            let (tall, wide) = (foot - top, 150. * s);
            for i in 0..ROWS {
                let (y0, y1) = ((top + tall * i as f32 / ROWS as f32).round(), (top + tall * (i + 1) as f32 / ROWS as f32).round());
                // Slanted: further along the lower it is... the other way up.
                let mid = w / 2. + x * leave + between(-1100., 1100., sweep) * s - ((y0 + y1) / 2. - (top + foot) / 2.) * 0.27;
                for (from, to, up) in [(mid - wide, mid, true), (mid, mid + wide, false)] {
                    let (a, b) = (from.max(left - 2.).round(), to.min(right + 2.).round());
                    if b <= a {
                        continue;
                    }
                    let (low, high) = (a.max(left), b.min(right));
                    let at = |x: f32| (x - low) / (high - low).max(1.);
                    let (clear, lit) = (hex(0xffffff, 0.), hex(0xffffff, 0.95 * seen));
                    let (c0, c1) = if up { (clear, lit) } else { (lit, clear) };
                    window.with_content_mask(mask(a, y0, b, y1), |w| {
                        w.paint_path(path.clone(), linear_gradient(90., linear_color_stop(c0, at(from)), linear_color_stop(c1, at(to))))
                    });
                }
            }
        }
    });
}

/// The dust in the light, and the sparks of the strike.
fn embers(t: f32, w: f32, h: f32, window: &mut Window) {
    const SHADES: usize = 5;
    let fit = (w / 1440.).min(h / 900.);
    let leave = both(part(t, 4.2, 4.8));
    // One shape per color and strength.
    let mut all: std::collections::HashMap<(u32, usize), Path<Pixels>> = Default::default();
    let mut put = |color: u32, a: f32, corners: [Point<Pixels>; 4]| {
        let a = (a.clamp(0., 1.) * SHADES as f32).round() as usize;
        if a > 0 {
            add(all.entry((color, a)).or_insert_with(|| Path::new(corners[0])), &corners);
        }
    };
    for i in 0..46 {
        let i = i as f32;
        let d = chance(i) * 2. - 1.;
        let high = (chance(i + 90.) + t * (0.02 + chance(i + 40.) * 0.04)).rem_euclid(1.);
        let (x, y, r) = (w / 2. + d * w * (0.06 + high * 0.3) + (t + i).sin() * 12., high * h, 1. + chance(i + 7.) * 1.4);
        // (Twice as strong as it looks here: the shades are coarse.)
        put(
            0xdff3fa,
            flicker(t) * (1. - leave) * (1. - d.abs()) * 0.5 * (1. - high),
            [point(px(x - r), px(y)), point(px(x), px(y - r)), point(px(x + r), px(y)), point(px(x), px(y + r))],
        );
    }
    let hit = t - HIT;
    if hit > 0. && t < 4.9 {
        for n in 0..190 {
            let i = n as f32;
            let k = hit / (0.7 + chance(i + 3.) * 1.3);
            if k >= 1. {
                continue;
            }
            let (sin, cos) = (chance(i + 200.) * TAU).sin_cos();
            let speed = (260. + chance(i + 400.) * 1150.) * fit;
            let at = |u: f32| {
                let far = speed * (1. - (-2.6 * u).exp()) / 2.6;
                (w / 2. + cos * far, h * 0.54 + sin * far * 0.62 - 60. * fit * u + 190. * fit * u * u)
            };
            let (a, b) = (at((hit - 0.035).max(0.)), at(hit));
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let long = dx.hypot(dy).max(0.5);
            let half = (1. + chance(i + 600.) * 2.4) * fit / 2.;
            let (nx, ny) = (-dy / long * half, dx / long * half);
            let color = if n % 3 == 0 { 0xffffff } else { colors()[n % 8] };
            put(
                color,
                (1. - k).powf(1.4) * (1. - leave),
                [
                    point(px(a.0 + nx), px(a.1 + ny)),
                    point(px(b.0 + nx), px(b.1 + ny)),
                    point(px(b.0 - nx), px(b.1 - ny)),
                    point(px(a.0 - nx), px(a.1 - ny)),
                ],
            );
        }
    }
    for ((color, a), path) in all {
        window.paint_path(path, hex(color, a as f32 / SHADES as f32));
    }
}

/// The slabs' names and colors: the tabs open first, then `others`; eight at most.
pub(super) fn names(tabs: impl Iterator<Item = (String, Option<Hsla>)>, others: impl Iterator<Item = (String, Option<Hsla>)>) -> Vec<(String, Hsla)> {
    let mut all: Vec<(String, Hsla)> = Vec::new();
    for (name, color) in tabs.chain(others) {
        if all.len() < 8 && !name.is_empty() && !all.iter().any(|(n, _)| *n == name) {
            let color = color.unwrap_or_else(|| hex(colors()[all.len()], 1.));
            all.push((name, color));
        }
    }
    all
}

/// What is shown at a moment.
pub(super) struct Scene {
    pub t: f32,
    pub light: Hsla,
    pub names: Vec<(String, Hsla)>,
    pub home: Option<(f32, f32, f32)>,
}

impl Scene {
    /// Its images, worked out before painting: the floor, the flash if any.
    pub fn images(&self, w: f32, h: f32) -> Vec<Arc<RenderImage>> {
        let frozen = |i: image::RgbaImage| Arc::new(RenderImage::new([image::Frame::new(i)]));
        let camera = Camera::at(self.t, w, h);
        // One pixel a point, a little less in a large window, and less again on a computer too slow for it.
        thread_local!(static SLOW: std::cell::Cell<f32> = const { std::cell::Cell::new(1.) });
        let fine = (1_100_000. / (w * h)).sqrt().min(1.) * SLOW.get();
        let since = std::time::Instant::now();
        let mut all = vec![frozen(Floor::at(self.t, self.light, &camera).image(w, h, fine, 1. - both(part(self.t, 4.62, 5.))))];
        if since.elapsed().as_millis() > 9 {
            SLOW.set((SLOW.get() * 0.88).max(0.4));
        }
        let hit = self.t - HIT;
        if hit > -0.05 && hit < 0.5 {
            all.push(frozen(flash(self.light, if hit < 0. { 0.5 } else { (1. - hit / 0.5).powi(2) })));
        }
        all
    }

    pub fn paint(&self, b: Bounds<Pixels>, images: &[Arc<RenderImage>], window: &mut Window) {
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        let camera = Camera::at(self.t, w, h);
        let seen = (flicker(self.t) * 1.1).min(1.) * (1. - part(self.t, 4.35, 4.72));
        // (A layer each: its shapes then go in as few passes as can be.)
        window.paint_layer(b, |window| {
            let _ = window.paint_image(b, Default::default(), images[0].clone(), 0, false);
        });
        if seen > 0. {
            window.paint_layer(b, |window| stones(self.t, &self.names, &camera, seen, window));
        }
        if let Some(flash) = images.get(1) {
            window.paint_layer(b, |window| {
                let _ = window.paint_image(b, Default::default(), flash.clone(), 0, false);
            });
        }
        window.paint_layer(b, |window| {
            logo(self.t, self.light, self.home, w, h, window);
            embers(self.t, w, h, window);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_of_the_window_finds_its_place_on_the_record() {
        for t in [0.5, 1.6, 2.8, 4.] {
            let camera = Camera::at(t, 1500., 950.);
            let m = camera.plane();
            for (u, v) in [(0., 0.), (300., -200.), (-500., 100.)] {
                let p = camera.see((u, 0., v));
                let [a, b, k] = m.map(|r| r[0] * f32::from(p.x) + r[1] * f32::from(p.y) + r[2]);
                assert!(k > 0.);
                assert!((a / k - u).abs() < 1. && (b / k - v).abs() < 1., "{t}: {u} {v} -> {} {}", a / k, b / k);
            }
        }
    }

    #[test]
    fn the_slabs_rise_one_after_the_other_and_end_in_an_arc_behind_the_name() {
        assert!(stands(0, 1.).2 > 0.9 && stands(7, 1.).2 <= 0.01);
        assert!((0..8).all(|i| stands(i, 1.95).2 > 0.9));
        let ends: Vec<_> = (0..8).map(|i| stands(i, 4.).0).collect();
        assert!(ends.windows(2).all(|w| (w[1] - w[0] - 21.).abs() < 0.01));
        assert!(stands(3, 4.8).2 < 0.01);
    }

    #[test]
    fn the_tabs_name_the_slabs_first() {
        let tab = |s: &str| (s.to_owned(), None);
        let all = names(
            [tab("Acqpa"), tab("")].into_iter(),
            (0..20).map(|i| tab(if i == 0 { "Acqpa" } else { ["a", "b", "c", "d", "e", "f", "g", "h", "i"][i % 9] })),
        );
        assert_eq!(all.len(), 8);
        assert_eq!(all[0].0, "Acqpa");
        assert_eq!(all.iter().filter(|(n, _)| n == "Acqpa").count(), 1);
    }

    #[test]
    fn the_name_stands_around_its_middle() {
        let all: Vec<_> = letters().into_iter().flatten().collect();
        let edge = |f: fn(f32, f32) -> f32, i: f32, x: bool| all.iter().map(|p| if x { p.0 } else { p.1 }).fold(i, f);
        assert!((edge(f32::min, 0., true) + edge(f32::max, 0., true)).abs() < 30.);
        assert!(edge(f32::min, 0., false) < -60. && edge(f32::max, 0., false) > 40.);
    }
}
