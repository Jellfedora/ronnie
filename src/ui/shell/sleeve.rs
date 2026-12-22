//! The Obsidienne theme's music: the album shown as its sleeve standing at an angle, its record coming out
//! of it while it plays, the songs on a slab beside.
//!
//! GPUI can't lean an image: the cover is put in perspective by the processor, off the main thread, once for
//! each angle it is seen at (`STEP` apart), then kept as long as the album shows. The rest is shapes.

use std::cell::Cell;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyElement, Bounds, Context, Hsla, PathBuilder, Pixels, Point, RenderImage, Window, div, linear_color_stop, linear_gradient, point, prelude::*, px, size};

use super::obsidian::{self, mix};
use super::slabs::{self, Lean};
use super::{Shell, with_alpha_hsla};
use crate::ui::colors::{Glass, hex};

/// The sleeve's side: all is worked out for it, then brought to the room there is.
const SIDE: f32 = 350.;
const HALF: f32 = SIDE / 2.;
const THICK: f32 = 14.;
/// The record, how far it is from the sleeve's middle: in it, out of it.
const DISC: f32 = 170.;
const HOME: f32 = 24.;
const OUT: f32 = 168.;
const SLIDE: Duration = Duration::from_millis(750);
/// How the sleeve stands, in degrees; how far it follows the pointer, by steps of how much.
const YAW: f32 = -28.;
const PITCH: f32 = 8.;
const LEAN: f32 = 4.;
const STEP: f32 = 0.5;
const STEPS: usize = (2. * LEAN / STEP) as usize + 1;
/// Where the eye is, from the sleeve's middle.
const EYE: [f32; 3] = [50., -190., 1300.];
/// The images' pixels for a point.
const SCALE: f32 = 2.;

type Vec3 = [f32; 3];

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The sleeve in the scene: its two sides' directions, and the one it faces.
#[derive(Clone, Copy)]
struct Stand {
    across: Vec3,
    down: Vec3,
    front: Vec3,
}

impl Stand {
    fn new(lean: f32) -> Self {
        let ((sy, cy), (sx, cx)) = ((YAW + lean).to_radians().sin_cos(), PITCH.to_radians().sin_cos());
        Self {
            across: [cy, sx * sy, -cx * sy],
            down: [0., cx, sx],
            front: [sy, -sx * cy, cx * cy],
        }
    }

    /// Where a point of the sleeve is seen, from its middle.
    fn at(&self, x: f32, y: f32, z: f32) -> (f32, f32) {
        let p: Vec3 = std::array::from_fn(|i| x * self.across[i] + y * self.down[i] + z * self.front[i]);
        let s = EYE[2] / (EYE[2] - p[2]);
        (EYE[0] + (p[0] - EYE[0]) * s, EYE[1] + (p[1] - EYE[1]) * s)
    }

    /// The other way: the point of the plane `z` seen there.
    fn seen(&self, x: f32, y: f32, z: f32) -> (f32, f32) {
        let ray = [x - EYE[0], y - EYE[1], -EYE[2]];
        let t = (z - dot(EYE, self.front)) / dot(ray, self.front);
        let hit: Vec3 = std::array::from_fn(|i| EYE[i] + ray[i] * t);
        (dot(hit, self.across), dot(hit, self.down))
    }

    /// The box around points seen: left, top, right, bottom.
    fn around(&self, points: impl IntoIterator<Item = (f32, f32, f32)>) -> [f32; 4] {
        points
            .into_iter()
            .map(|(x, y, z)| self.at(x, y, z))
            .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, (x, y)| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)])
    }

    fn face(&self) -> [f32; 4] {
        self.around([(-HALF, -HALF, 0.), (HALF, -HALF, 0.), (HALF, HALF, 0.), (-HALF, HALF, 0.)])
    }

    fn disc(&self, out: f32) -> [f32; 4] {
        self.around((0..64).map(|i| {
            let (sin, cos) = (i as f32 / 64. * TAU).sin_cos();
            (out + (DISC + 1.) * cos, (DISC + 1.) * sin, -THICK / 2.)
        }))
    }
}

/// An image of what `shade` gives for each point seen in the box (BGRA).
fn bake(b: [f32; 4], shade: impl Fn(f32, f32) -> [f32; 4]) -> Arc<RenderImage> {
    let (w, h) = (((b[2] - b[0]) * SCALE).ceil().max(1.) as u32, ((b[3] - b[1]) * SCALE).ceil().max(1.) as u32);
    let mut out = image::RgbaImage::new(w, h);
    for (x, y, p) in out.enumerate_pixels_mut() {
        let at = |v: u32, all: u32, from: f32, to: f32| from + (v as f32 + 0.5) / all as f32 * (to - from);
        let c = shade(at(x, w, b[0], b[2]), at(y, h, b[1], b[3]));
        *p = image::Rgba([c[2], c[1], c[0], c[3]].map(|v| (v * 255.).round().clamp(0., 255.) as u8));
    }
    Arc::new(RenderImage::new([image::Frame::new(out)]))
}

/// A cover as the sleeve's face, leaning that much.
fn leaned(cover: &RenderImage, lean: f32) -> Option<Arc<RenderImage>> {
    let (w, h) = (cover.size(0).width.0 as usize, cover.size(0).height.0 as usize);
    let bytes = cover.as_bytes(0).filter(|b| w > 0 && h > 0 && b.len() >= w * h * 4)?;
    let stand = Stand::new(lean);
    // Not square: its middle.
    let side = w.min(h) as f32;
    let (left, top) = ((w as f32 - side) / 2., (h as f32 - side) / 2.);
    Some(bake(stand.face(), |x, y| {
        let (u, v) = stand.seen(x, y, 0.);
        let edge = (HALF - u.abs().max(v.abs())) * SCALE + 0.5;
        if edge <= 0. {
            return [0.; 4];
        }
        // Between the four pixels around.
        let (fx, fy) = (left + (u / SIDE + 0.5) * side - 0.5, top + (v / SIDE + 0.5) * side - 0.5);
        let (kx, ky) = (fx - fx.floor(), fy - fy.floor());
        let pixel = |dx: f32, dy: f32| ((fy.floor() + dy).clamp(0., h as f32 - 1.) as usize * w + (fx.floor() + dx).clamp(0., w as f32 - 1.) as usize) * 4;
        let (a, b, c, d) = (pixel(0., 0.), pixel(1., 0.), pixel(0., 1.), pixel(1., 1.));
        let mixed = |i: usize| ((bytes[a + i] as f32 * (1. - kx) + bytes[b + i] as f32 * kx) * (1. - ky) + (bytes[c + i] as f32 * (1. - kx) + bytes[d + i] as f32 * kx) * ky) / 255.;
        // Lit from above.
        let light = 1.04 - 0.2 * (v / SIDE + 0.5);
        [mixed(2) * light, mixed(1) * light, mixed(0) * light, edge.min(1.)]
    }))
}

/// The record's face, out of the sleeve at rest.
fn grooves() -> Arc<RenderImage> {
    let stand = Stand::new(0.);
    bake(stand.disc(OUT), |x, y| {
        let (u, v) = stand.seen(x, y, -THICK / 2.);
        let (u, r) = (u - OUT, (u - OUT).hypot(v));
        let edge = ((DISC - r) * SCALE + 0.5).clamp(0., 1.);
        let groove = 0.5 + 0.35 * (r * TAU / 4.).cos();
        let mut c = [0.035 + 0.071 * groove, 0.031 + 0.063 * groove, 0.047 + 0.086 * groove];
        // Two gleams across them, a thin rim.
        let turn = (u.atan2(-v) / TAU).rem_euclid(1.);
        let gleam = |at: f32, width: f32, a: f32| a * (1. - ((turn - at + 0.5).rem_euclid(1.) - 0.5).abs() / width).max(0.);
        let a = gleam(0.2, 0.06, 0.3) + gleam(0.7, 0.07, 0.22) + if r > DISC - 1.2 { 0.14 } else { 0. };
        c = c.map(|v| v + (1. - v) * a);
        [c[0], c[1], c[2], edge]
    })
}

/// The light a cover gives: its liveliest color, clear enough. None: it has none (black, white, gray).
fn tint(cover: &RenderImage) -> Option<Hsla> {
    let bytes = cover.as_bytes(0)?;
    let n = bytes.len() / 4;
    let (mut sum, mut all) = ([0f32; 3], 0f32);
    for i in (0..n).step_by((n / 900).max(1)) {
        let c = [bytes[i * 4 + 2], bytes[i * 4 + 1], bytes[i * 4]].map(|v| v as f32 / 255.);
        let vivid = c.iter().copied().fold(0f32, f32::max) - c.iter().copied().fold(1f32, f32::min);
        let weight = vivid * vivid;
        all += weight;
        (0..3).for_each(|k| sum[k] += c[k] * weight);
    }
    // (All of it as a faint color, or a small part as a lively one.)
    if all / (n.min(900).max(1) as f32) < 0.004 {
        return None;
    }
    let [r, g, b] = sum.map(|v| v / all);
    let mut color: Hsla = gpui::Rgba { r, g, b, a: 1. }.into();
    (color.s, color.l) = (color.s.clamp(0.4, 0.72), 0.74);
    Some(color)
}

/// What the scene remembers from a frame to the next.
#[derive(Default)]
pub(super) struct Sleeve {
    /// The page shows it (no slab under the page then).
    pub on: bool,
    /// The record's slide: from, to, since when.
    slide: Option<(f32, f32, Instant)>,
    /// What it is of, to put its record back at once when another comes.
    of: String,
    lean: Lean,
    room: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The cover (its image's id) at each angle seen so far, and whether one is being made.
    baked: Option<(usize, Vec<Option<Arc<RenderImage>>>)>,
    baking: bool,
    tints: HashMap<usize, Option<Hsla>>,
}

impl Sleeve {
    /// Where the record is, now.
    fn out(&self) -> f32 {
        self.slide
            .map_or(HOME, |(from, to, at)| from + (to - from) * obsidian::ease((at.elapsed().as_secs_f32() / SLIDE.as_secs_f32()).min(1.)))
    }
}

/// What to paint.
struct Scene {
    lean: f32,
    out: f32,
    /// The label's turn, 0 to 1.
    turn: f32,
    face: Option<Arc<RenderImage>>,
    /// Written on it when it has no cover.
    title: Option<String>,
    light: Hsla,
}

thread_local! {
    static GROOVES: std::cell::OnceCell<Arc<RenderImage>> = const { std::cell::OnceCell::new() };
}

fn paint(b: Bounds<Pixels>, scene: &Scene, window: &mut Window, cx: &mut gpui::App) {
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    // As big as the room allows, the record out included.
    let k = (h / 440.).min(w / 540.).min(1.25);
    if k <= 0.1 {
        return;
    }
    let middle = (f32::from(b.origin.x) + w / 2. - 62. * k, f32::from(b.origin.y) + h / 2.);
    let stand = Stand::new(scene.lean);
    let to = |(x, y): (f32, f32)| -> Point<Pixels> { point(px(middle.0 + x * k), px(middle.1 + y * k)) };
    let at = |x: f32, y: f32, z: f32| to(stand.at(x, y, z));
    let bounds = |b: [f32; 4]| Bounds {
        origin: to((b[0], b[1])),
        size: size(px((b[2] - b[0]) * k), px((b[3] - b[1]) * k)),
    };
    let shape = |points: &[(f32, f32, f32)]| {
        let mut path = PathBuilder::fill();
        for (i, &(x, y, z)) in points.iter().enumerate() {
            if i == 0 { path.move_to(at(x, y, z)) } else { path.line_to(at(x, y, z)) }
        }
        path.close();
        path.build().ok()
    };
    fn fill(window: &mut Window, path: Option<gpui::Path<Pixels>>, color: impl Into<gpui::Background>) {
        if let Some(path) = path {
            window.paint_path(path, color);
        }
    }
    let solid = |c: u32| hex(c, 1.);
    let stop = linear_color_stop;
    let (light, z, all) = (scene.light, -THICK / 2., b.dilate(px(90.)));
    // The record's glow, the sleeve's shadow, the record.
    let disc = bounds(stand.disc(scene.out));
    window.paint_layer(all, |window| {
        let round = disc.dilate(disc.size.width * 0.42);
        let _ = window.paint_svg(round, "icons/glow.svg".into(), Default::default(), with_alpha_hsla(light, 0.7), cx);
    });
    window.paint_layer(all, |window| {
        let face = bounds(stand.face());
        let reach = 70. * k;
        let mut around = face.dilate(px(reach));
        around.origin.y += px(34. * k);
        let _ = window.paint_image(
            around,
            Default::default(),
            obsidian::shadow(f32::from(face.size.width), f32::from(face.size.height), reach, 0.75),
            0,
            false,
        );
    });
    window.paint_layer(all, |window| {
        let _ = window.paint_image(disc, Default::default(), GROOVES.with(|g| g.get_or_init(grooves).clone()), 0, false);
    });
    window.paint_layer(all, |window| {
        // Its label: two halves, turning, and a ring around.
        const ARC: usize = 24;
        for i in 0..2 {
            let mut points = vec![(scene.out, 0., z)];
            points.extend((0..=ARC).map(|j| {
                let (sin, cos) = ((scene.turn + (i as f32 + j as f32 / ARC as f32) / 2.) * TAU).sin_cos();
                (scene.out + 58. * cos, 58. * sin, z)
            }));
            fill(window, shape(&points), if i == 0 { light } else { obsidian::mix(solid(0x15121b), light, 0.52) });
        }
        for i in 0..48 {
            let on = |r: f32, i: usize| {
                let (sin, cos) = (i as f32 / 48. * TAU).sin_cos();
                (scene.out + r * cos, r * sin, z)
            };
            fill(window, shape(&[on(50., i), on(50., i + 1), on(47., i + 1), on(47., i)]), solid(0x15121b));
        }
        let hub: Vec<_> = (0..24).map(|i| (i as f32 / 24. * TAU).sin_cos()).map(|(sin, cos)| (scene.out + 7. * cos, 7. * sin, z)).collect();
        fill(window, shape(&hub), solid(0x0b0a0f));
        // The sleeve: its top, its right side, its face.
        fill(window, shape(&[(-HALF, -HALF, 0.), (-HALF, -HALF, -THICK), (HALF, -HALF, -THICK), (HALF, -HALF, 0.)]), light);
        fill(
            window,
            shape(&[(HALF, -HALF, 0.), (HALF, -HALF, -THICK), (HALF, HALF, -THICK), (HALF, HALF, 0.)]),
            linear_gradient(90., stop(solid(0x4b4455), 0.), stop(solid(0x0d0b12), 1.)),
        );
        fill(
            window,
            shape(&[(-HALF, -HALF, 0.), (HALF, -HALF, 0.), (HALF, HALF, 0.), (-HALF, HALF, 0.)]),
            linear_gradient(180., stop(solid(0x2a2430), 0.), stop(solid(0x100d15), 0.8)),
        );
        if scene.face.is_some() {
            return;
        }
        let Some(title) = &scene.title else { return };
        // No cover: circles rising from its foot, and its name.
        for i in 0..11 {
            let r = (60. + 26. * i as f32) * SIDE / 400.;
            let (near, far) = (r - 3., r + 3.);
            // Where each leaves the face, on its sides.
            let start = |r: f32| if r > HALF { (HALF / r).acos() } else { 0. };
            let arc = |r: f32, back: bool| {
                (0..=40).map(move |j| {
                    let j = if back { 40 - j } else { j };
                    let a = start(r) + (std::f32::consts::PI - 2. * start(r)) * j as f32 / 40.;
                    (r * a.cos(), HALF - r * a.sin(), 0.)
                })
            };
            let ring: Vec<_> = arc(near, false).chain(arc(far, true)).collect();
            fill(window, shape(&ring), with_alpha_hsla(light, 0.95 - 0.075 * i as f32));
        }
        for (i, words) in lines(title, 9., 3).iter().enumerate() {
            let (path, _) = slabs::outline(|x, y| at(x, y, 0.), words, 22. - HALF, 52. - HALF + 38. * i as f32, HALF - 12., 36.);
            fill(window, path, solid(0xf4f1f8));
        }
    });
    if let Some(face) = &scene.face {
        window.paint_layer(all, |window| {
            let _ = window.paint_image(bounds(stand.face()), Default::default(), face.clone(), 0, false);
        });
    }
    // The light on its upper edge.
    window.paint_layer(all, |window| {
        fill(
            window,
            shape(&[(-HALF, -HALF, 0.), (HALF, -HALF, 0.), (HALF, 1.6 - HALF, 0.), (-HALF, 1.6 - HALF, 0.)]),
            mix(light, gpui::white(), 0.45),
        )
    });
}

/// The words in lines no wider than `wide` (in letters' sizes), `most` at most.
fn lines(text: &str, wide: f32, most: usize) -> Vec<String> {
    let width = |s: &str| s.chars().map(|c| obsidian::letter(c).map_or(0.6, |(w, _)| w)).sum::<f32>();
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match out.last_mut() {
            Some(last) if width(last) + 0.25 + width(word) <= wide => {
                last.push(' ');
                last.push_str(word);
            }
            _ => out.push(word.to_owned()),
        }
    }
    out.truncate(most);
    out
}

impl Shell {
    /// The light of a cover, worked out once.
    pub(super) fn cover_light(&mut self, cover: Option<&Arc<RenderImage>>) -> Option<Hsla> {
        let cover = cover?;
        *self.sleeve.tints.entry(cover.id.0).or_insert_with(|| tint(cover))
    }

    /// The sleeve of `of` (what tells it from another), its record out while it plays, `seconds` into the song.
    pub(super) fn sleeve_view(&mut self, g: &Glass, of: &str, title: &str, cover: Option<Arc<RenderImage>>, playing: bool, seconds: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        let sleeve = &mut self.sleeve;
        if sleeve.of != of {
            (sleeve.of, sleeve.slide) = (of.to_owned(), None);
        }
        let aim = if playing { OUT } else { HOME };
        if sleeve.slide.map_or(HOME, |(_, to, _)| to) != aim {
            sleeve.slide = Some((sleeve.out(), aim, now));
        }
        if sleeve.lean.step(now) || sleeve.slide.is_some_and(|(_, _, at)| at.elapsed() < SLIDE) {
            window.request_animation_frame();
        }
        let lean = sleeve.lean.now.0.clamp(-LEAN, LEAN);
        let face = cover.as_ref().and_then(|cover| self.leaning(cover, lean, window, cx));
        let title = cover.is_none().then(|| title.to_owned());
        let scene = Scene {
            lean,
            out: self.sleeve.out(),
            turn: (seconds / obsidian::TURN).rem_euclid(1.),
            face,
            title,
            light: g.accent,
        };
        let room = self.sleeve.room.clone();
        div()
            .id("sleeve")
            .relative()
            .size_full()
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                let Some(b) = this.sleeve.room.get().filter(|b| b.contains(&ev.position)) else { return };
                this.sleeve.lean.to = (((ev.position.x - b.origin.x) / b.size.width - 0.5) * 2. * LEAN, 0.);
                cx.notify();
            }))
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                if !on {
                    this.sleeve.lean.to = (0., 0.);
                    cx.notify();
                }
            }))
            .child(
                gpui::canvas(
                    |_, _, _| {},
                    move |b, _, window, cx| {
                        room.set(Some(b));
                        paint(b, &scene, window, cx);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }

    /// The cover leaning that much: made in the background the first time, the nearest one meanwhile.
    fn leaning(&mut self, cover: &Arc<RenderImage>, lean: f32, window: &mut Window, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let id = cover.id.0;
        if self.sleeve.baked.as_ref().is_none_or(|(of, _)| *of != id) {
            for old in self.sleeve.baked.take().into_iter().flat_map(|(_, all)| all).flatten() {
                cx.drop_image(old, Some(window));
            }
            self.sleeve.baked = Some((id, vec![None; STEPS]));
        }
        let all = &self.sleeve.baked.as_ref()?.1;
        let step = (((lean + LEAN) / STEP).round() as usize).min(STEPS - 1);
        let nearest = (0..STEPS).filter(|i| all[*i].is_some()).min_by_key(|i| i.abs_diff(step)).and_then(|i| all[i].clone());
        if all[step].is_none() && !self.sleeve.baking {
            self.sleeve.baking = true;
            let cover = cover.clone();
            // (Not readable: itself, straight.)
            let made = cx.background_executor().spawn(async move { leaned(&cover, step as f32 * STEP - LEAN).unwrap_or(cover) });
            cx.spawn(async move |this, cx| {
                let made = made.await;
                let _ = this.update(cx, |this, cx| {
                    this.sleeve.baking = false;
                    if let Some((of, all)) = this.sleeve.baked.as_mut()
                        && *of == id
                    {
                        all[step] = Some(made);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        nearest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(color: [u8; 3], side: u32) -> RenderImage {
        RenderImage::new([image::Frame::new(image::RgbaImage::from_pixel(side, side, image::Rgba([color[2], color[1], color[0], 255])))])
    }

    #[test]
    fn a_point_seen_is_found_back() {
        for lean in [-LEAN, 0., LEAN] {
            let stand = Stand::new(lean);
            for (x, y, z) in [(-HALF, -HALF, 0.), (HALF, HALF, 0.), (OUT, 40., -7.)] {
                let seen = stand.at(x, y, z);
                let (u, v) = stand.seen(seen.0, seen.1, z);
                assert!((u - x).abs() < 0.05 && (v - y).abs() < 0.05, "{x} {y}: {u} {v}");
            }
        }
        // Its right side is the nearest: the tallest.
        let stand = Stand::new(0.);
        let tall = |x: f32| stand.at(x, HALF, 0.).1 - stand.at(x, -HALF, 0.).1;
        assert!(tall(HALF) > tall(-HALF));
    }

    #[test]
    fn a_cover_leans_whole() {
        let image = leaned(&plain([200, 100, 50], 40), 0.).unwrap();
        let (w, h) = (image.size(0).width.0 as usize, image.size(0).height.0 as usize);
        let at = |x: usize, y: usize| &image.as_bytes(0).unwrap()[(y * w + x) * 4..][..4];
        let middle = at(w / 2, h / 2);
        assert!(middle[3] == 255 && middle[2] > middle[1] && middle[1] > middle[0], "{middle:?}");
        // The left side, further, is shorter: nothing at its lower corner.
        assert_eq!(at(0, h - 1)[3], 0);
    }

    #[test]
    fn the_light_of_a_cover() {
        assert_eq!(tint(&plain([128, 128, 128], 30)), None);
        assert_eq!(tint(&plain([0, 0, 0], 30)), None);
        let blue = tint(&plain([20, 40, 160], 30)).unwrap();
        assert!((0.55..0.72).contains(&blue.h) && blue.l > 0.7, "{blue:?}");
    }

    #[test]
    fn a_name_is_cut_between_words() {
        assert_eq!(lines("Decades", 9., 3), ["Decades"]);
        let cut = lines("Decades: An Archive of Song 1996", 9., 3);
        assert!(cut.len() > 1 && cut.iter().all(|l| !l.is_empty()));
        assert!(lines("", 9., 3).is_empty());
    }
}
