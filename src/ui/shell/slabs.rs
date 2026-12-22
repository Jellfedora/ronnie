//! The Obsidienne theme's slabs, standing in perspective: the panes piled up, in an arc around the eye or
//! side by side, and on their way from one place to another, their terminals live on them.
//!
//! GPUI can't tilt an element, so nothing here is one: each corner is projected and the slabs painted as
//! shapes; the text is cut in short pieces, each painted at the size and place the perspective gives
//! it. Upright letters on a slanted line: at these angles the eye doesn't tell.

use std::collections::HashMap;
use std::time::Instant;

use gpui::{Bounds, Corners, Font, FontWeight, Hsla, PathBuilder, Pixels, Point, TextRun, Window, font, linear_color_stop, linear_gradient, point, px, size};

use super::obsidian::{self, mix};
use super::with_alpha_hsla;
use crate::config::Stage;
use crate::pane::{Axis, Node, PaneId};
use crate::ui::colors::{Glass, hex};
use crate::ui::pane::Bit;

/// How far the eye is, how high it is over the scene, how thick the slabs are.
const EYE: f32 = 1600.;
const ABOVE: f32 = 200.;
const THICK: f32 = 26.;
pub(super) const RADIUS: f32 = 10.;
/// How far apart the slabs of the pile are.
const APART: f32 = 42.;
/// What shows of each slab behind in the pile, and the most they take together: with many panes, less
/// of each.
const STEP: f32 = 34.;
const STEP_MIN: f32 = 24.;
const BEHIND_MAX: f32 = 260.;
/// Room for the top side of the furthest slab.
const TOP: f32 = 12.;
/// The gallery's text.
const TEXT: f32 = 10.;
const LINE: f32 = 15.;
/// The titles' size.
const TITLE: f32 = 13.5;
/// The most characters painted together on a slanted line.
const PIECE: usize = 6;

/// Where a slab stands in the scene (in points, from its top left corner), and how it looks there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Pose {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Degrees around its upright axis.
    pub turn: f32,
    /// Towards the eye.
    pub near: f32,
    /// Its terminal's text: its size, a character's width, a line's height, the margin; how visible it is.
    pub text: f32,
    pub advance: f32,
    pub line: f32,
    pub pad: f32,
    pub ink: f32,
    /// Its folder and its addresses too, on its bar.
    pub wide: f32,
    /// How far it goes into the dark.
    pub dim: f32,
}

impl Pose {
    pub fn towards(self, to: Pose, k: f32) -> Pose {
        let v = |a: f32, b: f32| a + (b - a) * k;
        Pose {
            x: v(self.x, to.x),
            y: v(self.y, to.y),
            w: v(self.w, to.w),
            h: v(self.h, to.h),
            turn: v(self.turn, to.turn),
            near: v(self.near, to.near),
            text: v(self.text, to.text),
            advance: v(self.advance, to.advance),
            line: v(self.line, to.line),
            pad: v(self.pad, to.pad),
            // Gone sooner than it comes: the text of a slab leaving doesn't show through those before it.
            ink: if to.ink < self.ink { v(self.ink, to.ink).min(1. - 2. * k).max(0.) } else { v(self.ink, to.ink) },
            wide: v(self.wide, to.wide),
            dim: v(self.dim, to.dim),
        }
    }

    /// Where it comes from when it wasn't there: further, lower, in the dark.
    pub fn arriving(self) -> Pose {
        Pose {
            near: self.near - 170.,
            y: self.y + 34.,
            ink: 0.,
            dim: 0.75,
            ..self
        }
    }
}

/// The terminals' own text: its size, a character's width and height.
#[derive(Clone, Copy)]
pub(super) struct Type {
    pub text: f32,
    pub cell: [f32; 2],
}

/// The size, against the front one's, of what stands `z` behind it.
fn scale(z: f32) -> f32 {
    EYE / (EYE + z)
}

fn step(count: usize) -> f32 {
    (BEHIND_MAX / count.saturating_sub(1).max(1) as f32).clamp(STEP_MIN, STEP)
}

/// Where the top of slab `i` of `count` shows in the pile (0: the front one).
pub(super) fn top_of(i: usize, count: usize) -> f32 {
    TOP + step(count) * (count - 1 - i) as f32
}

fn flat(x: f32, y: f32, w: f32, h: f32, t: Type) -> Pose {
    Pose {
        x,
        y,
        w,
        h,
        turn: 0.,
        near: 0.,
        text: t.text,
        advance: t.cell[0],
        line: t.cell[1],
        pad: crate::terminal::PADDING,
        ink: 1.,
        wide: 1.,
        dim: 0.,
    }
}

fn piled(i: usize, count: usize, (w, h): (f32, f32), t: Type) -> Pose {
    let near = -APART * i as f32;
    let y = (top_of(i, count) + ABOVE) / scale(-near) - ABOVE;
    Pose {
        y,
        near,
        ink: if i == 0 { 1. } else { 0. },
        dim: (i as f32 * 0.06).min(0.42),
        ..flat(0., 0., w, h - top_of(0, count), t)
    }
}

fn hung(i: usize, count: usize, (w, h): (f32, f32)) -> Pose {
    let cols = count.clamp(1, 4);
    let rows = count.div_ceil(cols);
    let (c, r) = (i % cols, i / cols);
    let off = c as f32 - (cols as f32 - 1.) / 2.;
    let width = if cols == 1 { 0.70 } else { 0.96 / cols as f32 - 0.024 };
    let gap = if cols == 1 { 0. } else { (1. - width * cols as f32) / (cols as f32 - 1.) };
    let each = 1. / rows as f32;
    Pose {
        x: w * if cols == 1 { 0.15 } else { c as f32 * (width + gap) },
        y: h * if rows == 1 { 0.14 } else { r as f32 * each * 1.02 + 0.01 },
        w: w * width,
        h: h * if rows == 1 { 0.66 } else { each - 0.045 },
        turn: -off * if cols == 2 { 22. } else { 15. },
        near: off * off * 22. - 110.,
        text: TEXT,
        advance: TEXT * 0.6,
        line: LINE,
        pad: 16.,
        ink: 1.,
        wide: 0.,
        dim: 0.,
    }
}

fn beside(node: &Node, x: f32, y: f32, w: f32, h: f32, t: Type, out: &mut HashMap<PaneId, Pose>) {
    match node {
        Node::Leaf(id) => {
            out.insert(*id, flat(x, y, w, h, t));
        }
        Node::Split { axis, ratio, a, b } => {
            let gap = super::GAP;
            if *axis == Axis::Horizontal {
                let first = (w - gap) * ratio;
                beside(a, x, y, first, h, t, out);
                beside(b, x + first + gap, y, w - gap - first, h, t, out);
            } else {
                let first = (h - gap) * ratio;
                beside(a, x, y, w, first, t, out);
                beside(b, x, y + first + gap, w, h - gap - first, t, out);
            }
        }
    }
}

/// Where each pane stands. `order`: from the front one, as in the pile.
pub(super) fn poses(stage: Stage, layout: &Node, order: &[PaneId], room: (f32, f32), t: Type) -> HashMap<PaneId, Pose> {
    match stage {
        Stage::Pile => order.iter().enumerate().map(|(i, id)| (*id, piled(i, order.len(), room, t))).collect(),
        Stage::Gallery => {
            let leaves = layout.leaves();
            leaves.iter().enumerate().map(|(i, id)| (*id, hung(i, leaves.len(), room))).collect()
        }
        Stage::Grid => {
            let mut out = HashMap::new();
            beside(layout, 0., 0., room.0, room.1, t, &mut out);
            out
        }
    }
}

/// The point is in the shape (its corners clockwise).
pub(super) fn within(corners: &[Point<Pixels>; 4], at: Point<Pixels>) -> bool {
    (0..4).all(|i| {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        f32::from(b.x - a.x) * f32::from(at.y - a.y) - f32::from(b.y - a.y) * f32::from(at.x - a.x) >= 0.
    })
}

/// Wide letters from (`x`, `y`), no further than `max`, on the plane `p` puts on screen: their outline, and
/// where they end. Those not in the font: a question mark.
pub(super) fn outline(p: impl Fn(f32, f32) -> Point<Pixels>, text: &str, x: f32, y: f32, max: f32, size: f32) -> (Option<gpui::Path<Pixels>>, f32) {
    use obsidian::Stroke;
    let mut path = PathBuilder::fill();
    let mut at = x;
    for (wide, strokes) in text.chars().filter_map(|c| obsidian::letter(c).or_else(|| obsidian::letter('?'))) {
        if at + wide * size > max {
            break;
        }
        let p = |(u, v): (f32, f32)| p(at + u * size, y + v * size);
        for stroke in strokes.iter() {
            match *stroke {
                Stroke::Move(to) => path.move_to(p(to)),
                Stroke::Line(to) => path.line_to(p(to)),
                Stroke::Curve { by, to } => path.curve_to(p(to), p(by)),
                Stroke::Cubic { from, by, to } => path.cubic_bezier_to(p(to), p(from), p(by)),
                Stroke::Close => path.close(),
            }
        }
        at += wide * size;
    }
    (path.build().ok(), at)
}

/// How much a scene leans after the pointer, and how much it is to: it follows smoothly.
#[derive(Default)]
pub(super) struct Lean {
    pub now: (f32, f32),
    pub to: (f32, f32),
    at: Option<Instant>,
}

impl Lean {
    /// Once a frame; true while it moves.
    pub fn step(&mut self, now: Instant) -> bool {
        let gap = (self.to.0 - self.now.0, self.to.1 - self.now.1);
        if gap.0.abs() + gap.1.abs() <= 0.02 {
            (self.now, self.at) = (self.to, None);
            return false;
        }
        let dt = self.at.replace(now).map_or(0.016, |at| (now - at).as_secs_f32().min(0.05));
        let k = 1. - (-dt * 12.).exp();
        self.now = (self.now.0 + gap.0 * k, self.now.1 + gap.1 * k);
        true
    }
}

/// A slab in the scene: its points (from its top left corner, `z` towards the eye) to the window's.
#[derive(Clone, Copy)]
pub(super) struct Slab {
    origin: (f32, f32),
    mid: f32,
    foot: f32,
    pose: Pose,
    sin: f32,
    cos: f32,
    /// The whole scene leaning after the pointer: around its upright axis, then its level one.
    lean: [(f32, f32); 2],
}

impl Slab {
    /// `lean`: in degrees.
    pub fn new(b: Bounds<Pixels>, pose: Pose, lean: (f32, f32)) -> Self {
        let (sin, cos) = pose.turn.to_radians().sin_cos();
        Self {
            origin: (f32::from(b.origin.x), f32::from(b.origin.y)),
            mid: f32::from(b.size.width) / 2.,
            foot: f32::from(b.size.height) * 0.7,
            pose,
            sin,
            cos,
            lean: [lean.0.to_radians().sin_cos(), lean.1.to_radians().sin_cos()],
        }
    }

    /// Where the point is on screen, and how big things are there.
    fn at(&self, x: f32, y: f32, z: f32) -> (Point<Pixels>, f32) {
        let p = &self.pose;
        let x = x - p.w / 2.;
        let (mut sx, mut sy, mut sz) = (p.x + p.w / 2. - self.mid + x * self.cos + z * self.sin, p.y + y - self.foot, p.near - x * self.sin + z * self.cos);
        let [(ysin, ycos), (xsin, xcos)] = self.lean;
        (sy, sz) = (sy * xcos - sz * xsin, sy * xsin + sz * xcos);
        (sx, sz) = (sx * ycos + sz * ysin, sz * ycos - sx * ysin);
        let s = EYE / (EYE - sz);
        (point(px(self.origin.0 + self.mid + sx * s), px(self.origin.1 + (sy + self.foot + ABOVE) * s - ABOVE)), s)
    }

    fn p(&self, x: f32, y: f32) -> Point<Pixels> {
        self.at(x, y, 0.).0
    }

    fn slanted(&self) -> bool {
        self.sin.abs() > 0.001 || self.lean[0].0.abs() > 0.0001
    }

    /// The point of the window is on its face.
    fn covers(&self, at: Point<Pixels>) -> bool {
        let (w, h) = (self.pose.w, self.pose.h);
        within(&[self.p(0., 0.), self.p(w, 0.), self.p(w, h), self.p(0., h)], at)
    }

    /// The box around it on screen.
    pub fn bounds(&self) -> Bounds<Pixels> {
        let (w, h) = (self.pose.w, self.pose.h);
        let corners = [self.p(0., 0.), self.p(w, 0.), self.p(0., h), self.p(w, h)];
        let (mut low, mut high) = (corners[0], corners[0]);
        for c in corners {
            low = low.min(&c);
            high = high.max(&c);
        }
        Bounds::from_corners(low, high)
    }

    /// The front face, its corners rounded; down to `h`.
    fn face(&self, mut path: PathBuilder, h: f32) -> Option<gpui::Path<Pixels>> {
        let (w, r) = (self.pose.w, RADIUS);
        path.move_to(self.p(r, 0.));
        path.line_to(self.p(w - r, 0.));
        path.curve_to(self.p(w, r), self.p(w, 0.));
        path.line_to(self.p(w, h - r));
        path.curve_to(self.p(w - r, h), self.p(w, h));
        path.line_to(self.p(r, h));
        path.curve_to(self.p(0., h - r), self.p(0., h));
        path.line_to(self.p(0., r));
        path.curve_to(self.p(r, 0.), self.p(0., 0.));
        path.close();
        path.build().ok()
    }

    /// A title from (`x`, `y`), no further than `max`, leaning with the slab: its outline, and where it
    /// ends. None: a letter isn't in the font.
    fn title(&self, text: &str, x: f32, y: f32, max: f32, size: f32) -> Option<(Option<gpui::Path<Pixels>>, f32)> {
        text.chars().all(|c| obsidian::letter(c).is_some()).then(|| outline(|u, v| self.p(u, v), text, x, y, max, size))
    }

    fn quad(&self, corners: [(f32, f32, f32); 4]) -> Option<gpui::Path<Pixels>> {
        let mut path = PathBuilder::fill();
        for (i, (x, y, z)) in corners.into_iter().enumerate() {
            let p = self.at(x, y, z).0;
            if i == 0 { path.move_to(p) } else { path.line_to(p) }
        }
        path.close();
        path.build().ok()
    }
}

/// What a slab shows.
pub(super) struct Card {
    pub id: PaneId,
    pub title: String,
    pub program: Option<String>,
    pub node: Option<String>,
    pub url: Option<String>,
    pub cwd: Option<String>,
    pub focused: bool,
    pub hovered: bool,
    /// Its face is a real element, over what is painted here: only its shadow and its top side.
    pub real: bool,
    /// Another stands right behind it: it casts its shade on it.
    pub before: bool,
    /// Only its bar shows, the slab before it hiding the rest.
    pub bar_only: bool,
    pub bits: Vec<Bit>,
}

/// A page's slab, its face drawn by the page itself.
pub(super) fn alone(b: Bounds<Pixels>) -> (Card, Pose) {
    let card = Card {
        id: 0,
        title: String::new(),
        program: None,
        node: None,
        url: None,
        cwd: None,
        focused: false,
        hovered: false,
        real: true,
        before: false,
        bar_only: false,
        bits: Vec::new(),
    };
    (card, flat(0., 0., f32::from(b.size.width), f32::from(b.size.height), Type { text: 13., cell: [8., 19.] }))
}

/// How far a title may go.
fn title_end(p: &Pose) -> f32 {
    p.w * if p.wide > 0.5 { 0.4 } else { 0.85 }
}

/// How a line of text is written.
struct Pen<'a> {
    slab: &'a Slab,
    /// Its line's height, for the letters to stand in its middle.
    line: f32,
    /// On its way: fewer sizes, each drawn by the system the first time.
    moving: bool,
}

impl Pen<'_> {
    /// Text along a slab's line, from `x`, no further than `max`: where it ended. `advance`: a
    /// character's width, all the same (the terminals' font); else measured.
    #[allow(clippy::too_many_arguments)]
    fn write(&self, x: f32, y: f32, max: f32, text: &str, size: f32, advance: Option<f32>, face: &Font, color: Hsla, window: &mut Window, cx: &mut gpui::App) -> f32 {
        let slab = self.slab;
        let whole = !slab.slanted() && !self.moving;
        let mut at = x;
        let mut rest = text;
        while at < max && !rest.is_empty() {
            let ((origin, s), (ahead, _)) = (slab.at(at, y, 0.), slab.at(at + size, y, 0.));
            // How much wider or narrower it shows there, and how much the line climbs by character.
            let wide = f32::from(ahead.x - origin.x) / size;
            let climb = f32::from(ahead.y - origin.y).abs() * 0.6;
            // Pieces short enough for the line not to show steps.
            let count = if whole { usize::MAX } else { ((0.6 / climb.max(0.01)) as usize).clamp(1, PIECE) };
            let count = count.min(((max - at) / advance.unwrap_or(size * 0.5)).ceil().max(1.) as usize);
            let cut = rest.char_indices().nth(count).map_or(rest.len(), |(i, _)| i);
            let (piece, after) = rest.split_at(cut);
            rest = after;
            let count = piece.chars().count() as f32;
            if let Some(a) = advance.filter(|_| piece.trim().is_empty()) {
                at += a * count;
                continue;
            }
            // A few sizes only, for the glyphs kept by the system.
            let grain = if self.moving { 2. } else { 8. };
            let shown = if whole { size * wide } else { (size * wide * grain).round() / grain };
            let run = TextRun {
                len: piece.len(),
                font: face.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(piece.to_owned().into(), px(shown), &[run], None);
            at += advance.map_or(f32::from(line.width) / wide, |a| a * count);
            let _ = line.paint(origin, px(self.line * s), window, cx);
        }
        at
    }
}

/// Paints the slabs, the furthest first. In three layers, whatever their number: all the shadows, then all
/// the shapes (each batch of shapes takes a pass over the window), then all the texts.
pub(super) fn paint(b: Bounds<Pixels>, cards: &[(Card, Pose)], lean: (f32, f32), moving: bool, g: &Glass, window: &mut Window, cx: &mut gpui::App) {
    let light = g.accent;
    let stop = linear_color_stop;
    let mut slabs: Vec<(Slab, &Card)> = cards.iter().map(|(c, pose)| (Slab::new(b, *pose, lean), c)).collect();
    slabs.sort_by(|a, b| a.0.pose.near.total_cmp(&b.0.pose.near));
    let all = b.dilate(px(120.));
    window.paint_layer(all, |window| {
        for (s, c) in &slabs {
            if c.bar_only {
                continue;
            }
            const REACH: f32 = 46.;
            let on = s.bounds();
            let image = obsidian::shadow(f32::from(on.size.width), f32::from(on.size.height), REACH, 0.62 * (1. - s.pose.dim));
            // Falling below it, hardly over what is above (the tab's name).
            let mut around = on.dilate(px(REACH));
            around.origin.y += px(36.);
            around.size.height -= px(16.);
            let _ = window.paint_image(around, Corners::default(), image, 0, false);
        }
    });
    let bar = super::PANE_HEAD;
    // Where each title ends (none: not in its font, written with the rest).
    let mut ends = vec![None; slabs.len()];
    window.paint_layer(all, |window| {
        for (i, (s, c)) in slabs.iter().enumerate() {
            let (w, h) = (s.pose.w, s.pose.h);
            let into = |c: Hsla| mix(c, g.base, s.pose.dim);
            let lit = if c.focused || c.hovered { 1. } else { 0.8 };
            // The shade it casts on what stands behind.
            if c.before
                && let Some(path) = s.quad([(18., -30., -THICK), (w - 18., -30., -THICK), (w - 18., 4., 0.), (18., 4., 0.)])
            {
                window.paint_path(path, linear_gradient(180., stop(gpui::black().opacity(0.), 0.), stop(gpui::black().opacity(0.5), 1.)));
            }
            // Its thickness: the side turned to the middle of the room, then the top, lit from above, in two
            // halves (a gradient has two colors).
            let edge = if s.sin > 0. { w } else { 0. };
            if s.sin.abs() > 0.01
                && let Some(path) = s.quad([(edge, 8., 0.), (edge, 8., -THICK), (edge, h - 8., -THICK), (edge, h - 8., 0.)])
            {
                window.paint_path(path, linear_gradient(180., stop(into(mix(hex(0x17141d, 1.), light, 0.30)), 0.), stop(into(hex(0x0d0b11, 1.)), 0.6)));
            }
            let stone = hex(0x2a2633, 1.);
            let (inner, outer) = (into(mix(stone, light, 0.68 * lit)), into(mix(hex(0x1c1922, 1.), light, 0.2 * lit)));
            for (from, to, angle) in [(w / 2. + 0.5, 7., 270.), (w / 2. - 0.5, w - 7., 90.)] {
                if let Some(path) = s.quad([(from, 0.5, 0.), (from, 0., -THICK), (to, 0., -THICK), (to, 0.5, 0.)]) {
                    window.paint_path(path, linear_gradient(angle, stop(inner, 0.), stop(outer, 1.)));
                }
            }
            if c.real {
                continue;
            }
            let h = if c.bar_only { bar + 12. } else { h };
            let lift = if c.hovered { 0.10 } else { 0. };
            let stone = |c: u32| into(mix(hex(c, 1.), gpui::white(), lift));
            if let Some(path) = s.face(PathBuilder::fill(), h) {
                window.paint_path(path, linear_gradient(180., stop(stone(0x2b2734), 0.), stop(stone(0x15131b), (60. / h).min(1.))));
            }
            if let Some(path) = s.face(PathBuilder::stroke(px(1.)), h) {
                let rim = mix(light, gpui::white(), 0.12);
                window.paint_path(
                    path,
                    linear_gradient(
                        180.,
                        stop(into(with_alpha_hsla(rim, 0.95 * lit)), 0.),
                        stop(if c.focused { with_alpha_hsla(light, 0.35) } else { hex(0xffffff, 0.09) }, (16. / h).min(0.4)),
                    ),
                );
            }
            // Its title, as a shape too: it leans with the slab, and what stands before hides it.
            let title = s.title(&c.title, 36., bar / 2. + TITLE * 0.35, title_end(&s.pose), TITLE);
            if let Some((path, end)) = title {
                ends[i] = Some(end);
                if let Some(path) = path {
                    window.paint_path(path, into(g.text));
                }
            }
        }
    });
    let mut bold = font(obsidian::WIDE);
    bold.weight = FontWeight::NORMAL;
    let plain = font(crate::ui::ui_font());
    let mono = font(crate::ui::pane::mono_font());
    window.paint_layer(all, |window| {
        for (i, (s, c)) in slabs.iter().enumerate().filter(|(_, (_, c))| !c.real) {
            // On their way they cross: what one hides of those behind isn't written (at rest, nothing is).
            let hidden = |x: f32, y: f32| moving && slabs[i + 1..].iter().any(|(over, _)| over.covers(s.at(x, y, 0.).0));
            let p = &s.pose;
            let into = |c: Hsla| mix(c, g.base, p.dim);
            let color = into(if c.program.is_some() { light } else { g.muted });
            if !hidden(20., bar / 2. + 8.) {
                let (middle, k) = s.at(20., bar / 2., 0.);
                let round = |r: f32| Bounds {
                    origin: point(middle.x - px(r * k * s.cos), middle.y - px(r * k)),
                    size: size(px(2. * r * k * s.cos), px(2. * r * k)),
                };
                if c.program.is_some() && !moving {
                    let _ = window.paint_svg(round(15.), "icons/glow.svg".into(), Default::default(), with_alpha_hsla(color, 0.8), cx);
                }
                window.paint_quad(gpui::fill(round(4.5), color).corner_radii(px(4.5 * k)));
                let pen = Pen { slab: s, line: 20., moving };
                let y = bar / 2. - 10.;
                let end = ends[i].unwrap_or_else(|| pen.write(36., y, title_end(p), &c.title, TITLE, None, &bold, into(g.text), window, cx));
                if p.wide > 0.05 {
                    let faint = |c: Hsla| with_alpha_hsla(into(c), p.wide);
                    let limit = p.w * 0.7;
                    let mut end = end;
                    for (text, color) in [(&c.program, hex(0xc3bdd0, 1.)), (&c.node, crate::ui::colors::success()), (&c.url, light)] {
                        if let Some(text) = text {
                            end = pen.write(end + 14., y, limit, text, 12., None, &plain, faint(color), window, cx);
                        }
                    }
                    if let Some(cwd) = &c.cwd {
                        let wide = cwd.chars().count() as f32 * 7.2;
                        if end + 16. + wide < p.w - 16. && !hidden(p.w - 16. - wide, bar / 2.) {
                            pen.write(p.w - 16. - wide, y, p.w, cwd, 12., Some(7.2), &mono, faint(g.muted), window, cx);
                        }
                    }
                }
            }
            if p.ink < 0.05 {
                continue;
            }
            let pen = Pen { slab: s, line: p.line, moving };
            for bit in &c.bits {
                let mut face = mono.clone();
                if bit.bold {
                    face.weight = FontWeight::BOLD;
                }
                let y = bar + p.pad + bit.row as f32 * p.line;
                if y + p.line < p.h && !hidden(p.pad + bit.col as f32 * p.advance, y + p.line / 2.) {
                    pen.write(
                        p.pad + bit.col as f32 * p.advance,
                        y,
                        p.w - p.pad,
                        &bit.text,
                        p.text,
                        Some(p.advance),
                        &face,
                        with_alpha_hsla(bit.color, bit.color.a * p.ink),
                        window,
                        cx,
                    );
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Type = Type { text: 13., cell: [7.8, 19.] };
    const ROOM: (f32, f32) = (1200., 800.);

    fn scene() -> Bounds<Pixels> {
        Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(ROOM.0), px(ROOM.1)),
        }
    }

    #[test]
    fn hung_slabs_turn_towards_the_eye_and_stay_apart() {
        for count in 2..=8 {
            let cols = count.min(4);
            let slab = |i| Slab::new(scene(), hung(i, count, ROOM), (0., 0.));
            for i in 0..count {
                let s = slab(i);
                let (left, right) = (s.at(0., 0., 0.), s.at(s.pose.w, 0., 0.));
                // The edge away from the middle is the nearest: the bigger.
                let off = (i % cols) as f32 - (cols as f32 - 1.) / 2.;
                if off < 0. {
                    assert!(left.1 > right.1, "{i} of {count}");
                } else if off > 0. {
                    assert!(left.1 < right.1, "{i} of {count}");
                }
                if i % cols + 1 < cols && i + 1 < count {
                    assert!(right.0.x < slab(i + 1).at(0., 0., 0.).0.x, "{i} of {count}");
                }
            }
        }
    }

    #[test]
    fn piled_slabs_show_one_step_each_the_front_one_whole() {
        for count in 1..=10 {
            for i in 0..count {
                let b = Slab::new(scene(), piled(i, count, ROOM, T), (0., 0.)).bounds();
                assert!((f32::from(b.origin.y) - top_of(i, count)).abs() < 0.1, "{i} of {count}");
                if i == 0 {
                    assert!((f32::from(b.size.width) - ROOM.0).abs() < 0.1 && (f32::from(b.bottom()) - ROOM.1).abs() < 0.1);
                }
            }
        }
    }

    #[test]
    fn the_front_slab_hides_the_foot_of_those_behind() {
        let slab = |i| Slab::new(scene(), piled(i, 4, ROOM, T), (0., 0.));
        let (front, behind) = (slab(0), slab(1));
        assert!(!front.covers(behind.p(20., 10.)));
        assert!(front.covers(behind.p(20., 300.)));
        assert!(!front.covers(point(px(-50.), px(400.))));
    }

    #[test]
    fn a_slab_goes_from_its_place_to_the_other() {
        let (a, b) = (hung(0, 8, ROOM), piled(0, 8, ROOM, T));
        assert_eq!(a.towards(b, 0.).x, a.x);
        assert!((a.towards(b, 1.).w - b.w).abs() < 0.01);
    }
}
