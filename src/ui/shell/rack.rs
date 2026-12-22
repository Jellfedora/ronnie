//! The Obsidienne theme's servers: a rack standing at an angle, a unit each, under a plate for each
//! group; the one picked pulled out of it like a drawer, its card on a slab beside. The wheel goes through
//! the rack; a double click connects, a right click opens the server's menu.
//!
//! Painted as shapes only, letters included (see `slabs` for why), in one pass over the window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{AnyElement, Bounds, Context, CursorStyle, Hsla, MouseButton, PathBuilder, Pixels, Point, Window, div, linear_color_stop, linear_gradient, point, prelude::*, px, size};
use uuid::Uuid;

use super::obsidian::{self, mix};
use super::slabs::{self, Lean};
use super::{Shell, with_alpha_hsla};
use crate::ui::colors::{Glass, hex};

const EYE: f32 = 1500.;
/// How the rack stands, in degrees; how deep it is, how thick its frame.
const TURN: f32 = 27.;
const DEPTH: f32 = 150.;
const FRAME: f32 = 12.;
/// Its height, against its room's: a drawer pulled at the very bottom still fits.
const TALL: f32 = 0.78;
/// A unit's height, a group's plate's, the gap between two.
const UNIT: f32 = 66.;
const PLATE: f32 = 24.;
const BETWEEN: f32 = 7.;
/// How far a unit stands out of the rack: in its place, pulled.
const HOME: f32 = 4.;
const PULLED: f32 = 108.;
const PULL: Duration = Duration::from_millis(750);

/// A row of the rack.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Row {
    /// A group's plate: its key (its name, empty for none), what it says, how many servers, folded.
    Group {
        key: String,
        label: String,
        count: usize,
        folded: bool,
    },
    Unit {
        id: Uuid,
        name: String,
        sub: String,
        led: Hsla,
        lit: bool,
    },
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Group { .. } => PLATE,
            Row::Unit { .. } => UNIT,
        }
    }
}

type Zones = Rc<RefCell<Vec<(Row, [Point<Pixels>; 4])>>>;

/// What the rack remembers from a frame to the next.
#[derive(Default)]
pub(super) struct Rack {
    /// The unit pulled out, the one before going back in, since when.
    pick: Option<Uuid>,
    was: Option<Uuid>,
    since: Option<Instant>,
    /// The first row shown, and what is left of the wheel's last turn.
    top: usize,
    wheel: f32,
    hover: Option<Uuid>,
    lean: Lean,
    /// Where each row was painted, the nearest last.
    zones: Zones,
    room: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Rack {
    fn at(&self, p: Point<Pixels>) -> Option<Row> {
        self.zones.borrow().iter().rev().find(|(_, corners)| slabs::within(corners, p)).map(|(row, _)| row.clone())
    }
}

/// The last first row there can be: from it, all the ones left fit in `room`.
fn last_top(rows: &[Row], room: f32) -> usize {
    let mut left = room + BETWEEN;
    let mut top = rows.len();
    while top > 0 && left >= rows[top - 1].height() + BETWEEN {
        left -= rows[top - 1].height() + BETWEEN;
        top -= 1;
    }
    top.min(rows.len().saturating_sub(1))
}

/// The rack in the scene.
struct Stand {
    middle: (f32, f32),
    eye: (f32, f32),
    w: f32,
    h: f32,
    turn: (f32, f32),
    tip: (f32, f32),
}

impl Stand {
    fn new(b: Bounds<Pixels>, lean: (f32, f32)) -> Self {
        let (x, y, w, h) = (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
        Self {
            middle: (x + w / 2. + w * 0.045, y + h * (0.07 + TALL / 2.)),
            eye: (x + w * 0.6, y - h * 0.1),
            w: (w * 0.80).min(430.),
            h: h * TALL,
            turn: (TURN + lean.0).to_radians().sin_cos(),
            tip: lean.1.to_radians().sin_cos(),
        }
    }

    /// Where a point is on screen: from the rack's top left corner, `z` out of its front.
    fn at(&self, x: f32, y: f32, z: f32) -> Point<Pixels> {
        let (x, y) = (x - self.w / 2., y - self.h / 2.);
        let (x, z) = (x * self.turn.1 + z * self.turn.0, z * self.turn.1 - x * self.turn.0);
        let (y, z) = (y * self.tip.1 - z * self.tip.0, y * self.tip.0 + z * self.tip.1);
        let s = EYE / (EYE - z);
        let on = |v: f32, eye: f32| px(eye + (v - eye) * s);
        point(on(self.middle.0 + x, self.eye.0), on(self.middle.1 + y, self.eye.1))
    }

    fn quads(&self, all: impl IntoIterator<Item = [(f32, f32, f32); 4]>) -> Option<gpui::Path<Pixels>> {
        let mut path = PathBuilder::fill();
        for corners in all {
            for (i, (x, y, z)) in corners.into_iter().enumerate() {
                if i == 0 { path.move_to(self.at(x, y, z)) } else { path.line_to(self.at(x, y, z)) }
            }
            path.close();
        }
        path.build().ok()
    }

    /// Discs on the plane `z`, small enough for eight sides to do.
    fn discs(&self, all: impl IntoIterator<Item = (f32, f32)>, r: f32, z: f32) -> Option<gpui::Path<Pixels>> {
        let mut path = PathBuilder::fill();
        for (x, y) in all {
            for i in 0..8 {
                let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4 + 0.4).sin_cos();
                let p = self.at(x + r * cos, y + r * sin, z);
                if i == 0 { path.move_to(p) } else { path.line_to(p) }
            }
            path.close();
        }
        path.build().ok()
    }
}

fn face(x: f32, y: f32, w: f32, h: f32, z: f32) -> [(f32, f32, f32); 4] {
    [(x, y, z), (x + w, y, z), (x + w, y + h, z), (x, y + h, z)]
}

/// A row, where it stands, how far out.
struct Placed<'a> {
    row: &'a Row,
    y: f32,
    out: f32,
}

fn fill(window: &mut Window, path: Option<gpui::Path<Pixels>>, color: gpui::Background) {
    if let Some(path) = path {
        window.paint_path(path, color);
    }
}

fn paint(b: Bounds<Pixels>, s: &Stand, rows: &[Placed], hover: Option<Uuid>, slider: Option<(f32, f32)>, g: &Glass, window: &mut Window, cx: &mut gpui::App) -> Vec<(Row, [Point<Pixels>; 4])> {
    let light = g.accent;
    let stop = linear_color_stop;
    let (w, h) = (s.w, s.h);
    let (left, wide) = (FRAME + 6., w - 2. * (FRAME + 6.));
    let mut zones = Vec::new();
    // Its shadow on the ground.
    let all = b.dilate(px(60.));
    window.paint_layer(all, |window| {
        let (a, c) = (s.at(0., 0., -DEPTH), s.at(w, h, 0.));
        let on = Bounds {
            origin: a,
            size: size(c.x - a.x, c.y - a.y),
        };
        let image = obsidian::shadow(f32::from(on.size.width), f32::from(on.size.height), 60., 0.8);
        let mut around = on.dilate(px(60.));
        around.origin.y += px(24.);
        let _ = window.paint_image(around, Default::default(), image, 0, false);
    });
    window.paint_layer(all, |window| {
        let solid = |c: u32| hex(c, 1.);
        // The rack: its left side and the slits in it, its top, its front, the hollow.
        fill(
            window,
            s.quads([[(0., 0., 0.), (0., 0., -DEPTH), (0., h, -DEPTH), (0., h, 0.)]]),
            linear_gradient(270., stop(solid(0x2d2937), 0.), stop(solid(0x15121b), 1.)),
        );
        let slits = ((h - 120.) / 18.).max(0.) as usize;
        fill(
            window,
            s.quads((0..slits).map(|i| {
                let y = 60. + i as f32 * 18.;
                [(0., y, -30.), (0., y, -120.), (0., y + 4., -120.), (0., y + 4., -30.)]
            })),
            gpui::black().opacity(0.5).into(),
        );
        fill(
            window,
            s.quads([[(0., 0., 0.), (0., 0., -DEPTH), (w, 0., -DEPTH), (w, 0., 0.)]]),
            linear_gradient(0., stop(light, 0.), stop(mix(solid(0x211d29), light, 0.35), 0.7)),
        );
        fill(window, s.quads([face(0., 0., w, h, 0.)]), solid(0x2a2633).into());
        fill(
            window,
            s.quads([face(FRAME - 1., FRAME - 1., w - 2. * FRAME + 2., h - 2. * FRAME + 2., 0.)]),
            mix(solid(0x2a2633), light, 0.6).into(),
        );
        fill(
            window,
            s.quads([face(FRAME, FRAME, w - 2. * FRAME, h - 2. * FRAME, 0.)]),
            linear_gradient(180., stop(solid(0x020103), 0.), stop(solid(0x08070c), 1.)),
        );
        // Where it is, on its right post.
        if let Some((from, long)) = slider {
            let room = h - 2. * FRAME;
            fill(window, s.quads([face(w - FRAME * 0.72, FRAME, 4., room, 0.)]), gpui::black().opacity(0.45).into());
            fill(window, s.quads([face(w - FRAME * 0.72, FRAME + from * room, 4., long * room, 0.)]), light.into());
        }
        let shape = |window: &mut Window, text: &str, x: f32, y: f32, z: f32, max: f32, size: f32, color: Hsla| {
            let (path, end) = slabs::outline(|u, v| s.at(u, v, z), text, x, y, max, size);
            fill(window, path, color.into());
            end
        };
        // A blank panel where no unit fits.
        let filled = rows.last().map_or(FRAME, |r| r.y + r.row.height()) + BETWEEN;
        let blank = h - FRAME - BETWEEN - filled;
        if blank > 12. {
            fill(window, s.quads([face(left, filled, wide, blank, 0.)]), linear_gradient(180., stop(solid(0x1b1822), 0.), stop(solid(0x131118), 1.)));
            fill(window, s.quads([face(left, filled, wide, 1.4, 0.)]), mix(solid(0x1b1822), light, 0.35).into());
            let screws = [left + 10., left + wide - 10.].into_iter().map(|x| (x, filled + blank / 2.));
            fill(window, s.discs(screws, 3., 0.), solid(0x050408).into());
        }
        let mut order: Vec<&Placed> = rows.iter().collect();
        order.sort_by(|a, b| a.out.total_cmp(&b.out));
        for r in order {
            let (y, z) = (r.y, r.out);
            match r.row {
                Row::Group { label, count, folded, .. } => {
                    let end = shape(window, &label.to_uppercase(), left + 20., y + 16., 0., left + wide - 40., 10.5, hex(0xb3adc0, 1.));
                    shape(window, &count.to_string(), end + 9., y + 16., 0., left + wide, 10.5, with_alpha_hsla(light, 0.9));
                    let (x, m) = (left + 8., y + 12.);
                    let mark = if *folded {
                        [(x - 2., m - 4., 0.), (x + 3., m, 0.), (x + 3., m, 0.), (x - 2., m + 4., 0.)]
                    } else {
                        [(x - 4., m - 2., 0.), (x + 4., m - 2., 0.), (x, m + 3., 0.), (x, m + 3., 0.)]
                    };
                    if let Some(path) = s.quads([mark]) {
                        window.paint_path(path, hex(0xb3adc0, 1.));
                    }
                }
                Row::Unit { id, name, sub, led, .. } => {
                    let out = z > HOME + 0.5;
                    let share = ((z - HOME) / PULLED).clamp(0., 1.);
                    if out {
                        // The shade it drops on the one under it, then its side and its top.
                        fill(
                            window,
                            s.quads([[(left, y + UNIT, HOME), (left + wide, y + UNIT, HOME), (left + wide, y + UNIT + 44., HOME), (left, y + UNIT + 44., HOME)]]),
                            linear_gradient(180., stop(gpui::black().opacity(0.75 * share), 0.), stop(gpui::black().opacity(0.), 1.)),
                        );
                        fill(
                            window,
                            s.quads([[(left, y, z), (left, y, HOME - 12.), (left, y + UNIT, HOME - 12.), (left, y + UNIT, z)]]),
                            linear_gradient(270., stop(solid(0x35303f), 0.), stop(solid(0x17141d), 1.)),
                        );
                        fill(
                            window,
                            s.quads([[(left, y, z), (left, y, HOME - 12.), (left + wide, y, HOME - 12.), (left + wide, y, z)]]),
                            linear_gradient(0., stop(mix(solid(0x2a2633), light, 0.8), 0.), stop(solid(0x211d29), 1.)),
                        );
                    }
                    let lift = if hover == Some(*id) { 0.07 } else { 0. };
                    let stone = |home: u32, pulled: u32| mix(mix(solid(home), solid(pulled), share), gpui::white(), lift);
                    let front = face(left, y, wide, UNIT, z);
                    fill(window, s.quads([front]), mix(solid(0x0b0a0f), gpui::white(), 0.10).into());
                    fill(
                        window,
                        s.quads([face(left + 1., y + 1., wide - 2., UNIT - 2., z)]),
                        linear_gradient(180., stop(stone(0x2a2633, 0x474152), 0.), stop(stone(0x1a1721, 0x2b2734), 1.)),
                    );
                    fill(window, s.quads([face(left, y, wide, 1.4, z)]), mix(light, gpui::white(), 0.15).into());
                    // Its vent.
                    let (cols, lines) = (if wide < 300. { 3 } else { 10 }, 5);
                    let (x0, y0) = (left + wide - 18. - cols as f32 * 9., y + (UNIT - 40.) / 2. + 2.);
                    fill(
                        window,
                        s.discs((0..cols * lines).map(|i| (x0 + 4.5 + (i % cols) as f32 * 9., y0 + (i / cols) as f32 * 9.)), 2.6, z),
                        solid(0x050408).into(),
                    );
                    fill(window, s.discs([(left + 23., y + UNIT / 2.)], 5., z), (*led).into());
                    let max = x0 - 12.;
                    shape(window, name, left + 42., y + UNIT / 2. - 1., z, max, 16., hex(0xf4f1f8, 1.));
                    shape(window, sub, left + 42., y + UNIT / 2. + 16., z, max, 10., hex(0xc3bdd0, 1.));
                    zones.push((r.row.clone(), front.map(|(x, y, z)| s.at(x, y, z))));
                    continue;
                }
            }
            zones.push((r.row.clone(), face(left, y, wide, PLATE, 0.).map(|(x, y, z)| s.at(x, y, z))));
        }
    });
    // The glow of the lamps, but under a drawer.
    window.paint_layer(all, |window| {
        for r in rows {
            let Row::Unit { id, led, lit: true, .. } = r.row else { continue };
            let at = s.at(left + 23., r.y + UNIT / 2., r.out);
            if zones
                .iter()
                .rev()
                .find(|(_, c)| slabs::within(c, at))
                .is_some_and(|(row, _)| matches!(row, Row::Unit { id: over, .. } if over == id))
            {
                let round = Bounds {
                    origin: point(at.x - px(17.), at.y - px(17.)),
                    size: size(px(34.), px(34.)),
                };
                let _ = window.paint_svg(round, "icons/glow.svg".into(), Default::default(), with_alpha_hsla(*led, 0.85), cx);
            }
        }
    });
    zones
}

impl Shell {
    /// The server picked: the one clicked, else the first shown.
    pub(super) fn rack_pick(&self, shown: &[Uuid]) -> Option<Uuid> {
        self.rack.pick.filter(|id| shown.contains(id)).or(shown.first().copied())
    }

    /// The rack, `pick` pulled out of it.
    pub(super) fn rack_view(&mut self, g: &Glass, rows: Vec<Row>, pick: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        let rack = &mut self.rack;
        if rack.pick != pick {
            (rack.was, rack.pick, rack.since) = (rack.pick, pick, Some(now));
        }
        let k = rack.since.map_or(1., |at| (at.elapsed().as_secs_f32() / PULL.as_secs_f32()).min(1.));
        if k >= 1. {
            (rack.since, rack.was) = (None, None);
        }
        if rack.lean.step(now) || rack.since.is_some() {
            window.request_animation_frame();
        }
        let room = |b: Bounds<Pixels>| Stand::new(b, (0., 0.)).h - 2. * FRAME - 2. * BETWEEN;
        let most = rack.room.get().map_or(usize::MAX, |b| last_top(&rows, room(b)));
        rack.top = rack.top.min(most);
        let (top, was, hover, lean) = (rack.top, rack.was, rack.hover, rack.lean.now);
        let (zones, bounds) = (rack.zones.clone(), rack.room.clone());
        let g = *g;
        let canvas = gpui::canvas(
            |_, _, _| {},
            move |b, _, window, cx| {
                // Its height worked out from another size: once more.
                if bounds.replace(Some(b)) != Some(b) {
                    window.on_next_frame(|window, _| window.refresh());
                }
                let s = Stand::new(b, lean);
                let mut y = FRAME + BETWEEN;
                let end = s.h - FRAME - BETWEEN;
                let k = obsidian::ease(k);
                let mut placed = Vec::new();
                for row in rows.iter().skip(top) {
                    if y + row.height() > end + 0.5 {
                        break;
                    }
                    let out = match row {
                        Row::Unit { id, .. } if Some(*id) == pick => HOME + PULLED * k,
                        Row::Unit { id, .. } if Some(*id) == was => HOME + PULLED * (1. - k),
                        Row::Unit { .. } => HOME,
                        Row::Group { .. } => 0.,
                    };
                    placed.push(Placed { row, y, out });
                    y += row.height() + BETWEEN;
                }
                let slider = (placed.len() < rows.len()).then(|| (top as f32 / rows.len() as f32, placed.len() as f32 / rows.len() as f32));
                *zones.borrow_mut() = paint(b, &s, &placed, hover, slider, &g, window, cx);
            },
        );
        div()
            .id("rack")
            .relative()
            .size_full()
            .when(self.rack.hover.is_some(), |d| d.cursor(CursorStyle::PointingHand))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                let Some(b) = this.rack.room.get().filter(|b| b.contains(&ev.position)) else { return };
                let at = |v: Pixels, from: Pixels, all: Pixels| (v - from) / all - 0.5;
                this.rack.lean.to = (at(ev.position.x, b.origin.x, b.size.width) * 10., -at(ev.position.y, b.origin.y, b.size.height) * 4.);
                this.rack.hover = match this.rack.at(ev.position) {
                    Some(Row::Unit { id, .. }) => Some(id),
                    _ => None,
                };
                cx.notify();
            }))
            .on_hover(cx.listener(|this, on: &bool, _, cx| {
                if !on {
                    this.rack.hover = None;
                    this.rack.lean.to = (0., 0.);
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                    match this.rack.at(ev.position) {
                        Some(Row::Unit { id, .. }) if ev.click_count >= 2 => this.open_item(id, window, cx),
                        Some(Row::Unit { id, .. }) => this.pick_server(id),
                        Some(Row::Group { key, .. }) => {
                            if !this.servers_folded.remove(&key) {
                                this.servers_folded.insert(key);
                            }
                        }
                        None => {}
                    }
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                    if let Some(Row::Unit { id, .. }) = this.rack.at(ev.position) {
                        this.pick_server(id);
                        this.open_item_menu(id, ev.position, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _, cx| {
                const NOTCH: f32 = 42.;
                let rack = &mut this.rack;
                rack.wheel -= f32::from(ev.delta.pixel_delta(px(NOTCH)).y);
                let steps = (rack.wheel / NOTCH).trunc();
                rack.wheel -= steps * NOTCH;
                let top = (rack.top as f32 + steps).clamp(0., most as f32) as usize;
                if top != rack.top {
                    rack.top = top;
                    cx.notify();
                }
            }))
            .child(canvas.absolute().top_0().left_0().size_full())
            .into_any_element()
    }

    fn pick_server(&mut self, id: Uuid) {
        if self.rack.pick != Some(id) {
            (self.rack.was, self.rack.pick, self.rack.since) = (self.rack.pick, Some(id), Some(Instant::now()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit() -> Row {
        Row::Unit {
            id: Uuid::new_v4(),
            name: "apache11".into(),
            sub: "Debian 11".into(),
            led: gpui::white(),
            lit: true,
        }
    }

    #[test]
    fn the_last_rows_fill_the_rack() {
        let rows: Vec<Row> = (0..10).map(|_| unit()).collect();
        assert_eq!(last_top(&rows, 3. * UNIT + 2. * BETWEEN), 7);
        assert_eq!(last_top(&rows, 2000.), 0);
        // Not even one fits: the last one all the same.
        assert_eq!(last_top(&rows, 10.), 9);
        assert_eq!(last_top(&[], 500.), 0);
    }

    #[test]
    fn a_drawer_pulled_comes_nearer_and_the_side_shows() {
        let b = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(520.), px(560.)),
        };
        let s = Stand::new(b, (0., 0.));
        let wide = |z: f32| s.at(s.w, 100., z).x - s.at(0., 100., z).x;
        assert!(wide(PULLED) > wide(HOME));
        // The left side goes away to the left; the right edge, further than the left one, is shorter.
        assert!(s.at(0., 0., -DEPTH).x < s.at(0., 0., 0.).x);
        assert!(s.at(s.w, s.h, 0.).y - s.at(s.w, 0., 0.).y < s.at(0., s.h, 0.).y - s.at(0., 0., 0.).y);
        // All of it within its room, a drawer pulled at each end included.
        for (x, y, z) in [(0., 0., -DEPTH), (0., s.h, 0.), (s.w, 0., PULLED), (s.w, s.h, PULLED), (0., s.h, PULLED)] {
            let p = s.at(x, y, z);
            assert!(b.contains(&p), "{x} {y} {z}: {p:?}");
        }
    }
}
