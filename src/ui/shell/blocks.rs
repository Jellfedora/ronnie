//! The Obsidienne theme's PHP projects: each card the face of a block of stone standing out of the page,
//! seen from above its middle. The eye follows the pointer a little; the block under it comes nearer, the
//! one picked more. A block's top is lit by its project's state.
//!
//! The faces stay upright and flat, so they are the cards themselves (their text sharp, their buttons where
//! they show); only what is behind them is painted here, all the blocks of a grid in one pass.

use std::collections::HashMap;
use std::time::Instant;

use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, linear_color_stop, linear_gradient, point, px, size};
use uuid::Uuid;

use super::obsidian::{self, mix};
use super::slabs::Lean;
use crate::ui::colors::hex;

/// Between two blocks: room for their sides, and for their tops.
pub(super) const GAP: (f32, f32) = (28., 36.);
/// Above the first row, for its tops.
pub(super) const ABOVE: f32 = 18.;
pub(super) const HEIGHT: f32 = 150.;
pub(super) const RADIUS: f32 = 6.;
/// How deep a block is: how far its back goes towards the eye's middle, and the most it does, in points.
const DEPTH: (f32, f32) = (0.05, 0.026);
const MOST: (f32, f32) = (22., 30.);
/// How high the eye is over the page, how far it goes with the pointer.
const EYE: f32 = 260.;
const FOLLOW: (f32, f32) = (500., 260.);
/// How far a block comes out: under the pointer, against the one picked.
const HOVERED: f32 = 0.5;

/// What the blocks remember from a frame to the next.
#[derive(Default)]
pub(super) struct Blocks {
    pub hover: Option<Uuid>,
    pub lean: Lean,
    /// How far out each is (0 to 1); those not there are in their place.
    out: HashMap<Uuid, f32>,
    at: Option<Instant>,
}

impl Blocks {
    /// Once a frame; true while something moves.
    pub fn step(&mut self, picked: Option<Uuid>, now: Instant) -> bool {
        let leaning = self.lean.step(now);
        for id in self.hover.into_iter().chain(picked) {
            self.out.entry(id).or_insert(0.);
        }
        let dt = self.at.map_or(0.016, |at| (now - at).as_secs_f32().min(0.05));
        let k = 1. - (-dt * 14.).exp();
        let mut moving = false;
        let hover = self.hover;
        self.out.retain(|id, out| {
            let to = if picked == Some(*id) { 1. } else if hover == Some(*id) { HOVERED } else { 0. };
            if (to - *out).abs() < 0.005 {
                *out = to;
            } else {
                *out += (to - *out) * k;
                moving = true;
            }
            *out > 0. || to > 0.
        });
        self.at = moving.then_some(now);
        moving || leaning
    }

    pub fn out(&self, id: Uuid) -> f32 {
        self.out.get(&id).copied().unwrap_or(0.)
    }
}

/// A block of a grid: where its face is (from the grid's corner), how far out it is, its light.
#[derive(Clone, Copy)]
pub(super) struct Block {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub out: f32,
    pub light: Hsla,
    /// Its light strong (it runs, starts, failed or is picked), or only a gleam.
    pub lit: bool,
}

/// Where block `i` of a grid stands: `columns` a row, each `w` wide, `out` of its place. Nearer, it goes away
/// from the eye's middle.
pub(super) fn place(i: usize, columns: usize, w: f32, out: f32) -> (f32, f32) {
    let (c, r) = ((i % columns) as f32, (i / columns) as f32);
    let aside = c - (columns as f32 - 1.) / 2.;
    (c * (w + GAP.0) + aside.clamp(-2., 2.) * 2. * out, ABOVE + r * (HEIGHT + GAP.1) + 6. * out)
}

/// The height of a grid of `count` blocks.
pub(super) fn height(count: usize, columns: usize) -> f32 {
    let rows = count.div_ceil(columns) as f32;
    ABOVE + rows * HEIGHT + (rows - 1.).max(0.) * GAP.1 + 10.
}

/// Where the back of the block is, for the point (`x`, `y`) of its front.
fn back((x, y): (f32, f32), eye: (f32, f32), out: f32) -> (f32, f32) {
    let more = 1. + 0.35 * out;
    (x + ((eye.0 - x) * DEPTH.0 * more).clamp(-MOST.0, MOST.0), y + ((eye.1 - y) * DEPTH.1 * more).clamp(-MOST.1, MOST.1))
}

/// Paints the blocks behind their faces. `b`: the grid; `top`: the page's top edge in the window.
pub(super) fn paint(b: Bounds<Pixels>, top: f32, blocks: &[Block], lean: (f32, f32), window: &mut Window) {
    let (ox, oy) = (f32::from(b.origin.x), f32::from(b.origin.y));
    let eye = (ox + f32::from(b.size.width) / 2. + lean.0 * FOLLOW.0, top - EYE + lean.1 * FOLLOW.1);
    let mask = window.content_mask().bounds;
    let (from, to) = (f32::from(mask.origin.y) - 80., f32::from(mask.origin.y + mask.size.height) + 80.);
    // Those out of sight aside.
    let shown: Vec<Block> = blocks.iter().map(|k| Block { x: ox + k.x, y: oy + k.y, ..*k }).filter(|k| k.y + HEIGHT > from && k.y < to).collect();
    let all = b.dilate(px(60.));
    // Their shadows on the page.
    window.paint_layer(all, |window| {
        for k in &shown {
            let reach = 26. + 14. * k.out;
            let image = obsidian::shadow(k.w, HEIGHT, reach, 0.7);
            let on = Bounds { origin: point(px(k.x), px(k.y + 10. + 8. * k.out)), size: size(px(k.w), px(HEIGHT)) };
            let _ = window.paint_image(on.dilate(px(reach)), Default::default(), image, 0, false);
        }
    });
    window.paint_layer(all, |window| {
        let quad = |corners: [(f32, f32); 4]| {
            let mut path = PathBuilder::fill();
            for (i, (x, y)) in corners.into_iter().enumerate() {
                let p: Point<Pixels> = point(px(x), px(y));
                if i == 0 { path.move_to(p) } else { path.line_to(p) }
            }
            path.close();
            path.build().ok()
        };
        let stop = linear_color_stop;
        let solid = |c: u32| hex(c, 1.);
        for k in &shown {
            // From where the face's rounded corners start: they don't show the page through.
            let r = RADIUS * 0.3;
            let (left, right, high, low) = (k.x + r, k.x + k.w - r, k.y + r, k.y + HEIGHT - r);
            let [a, c, d, e] = [(left, high), (right, high), (right, low), (left, low)];
            let [ba, bc, bd, be] = [a, c, d, e].map(|p| back(p, eye, k.out));
            let mut paint = |corners: [(f32, f32); 4], color: gpui::Background| {
                if let Some(path) = quad(corners) {
                    window.paint_path(path, color);
                }
            };
            // The side the eye sees, if any: the right one of those at its left, the left one of the others.
            let side = |angle: f32| linear_gradient(angle, stop(mix(solid(0x4a4458), k.light, if k.lit { 0.3 } else { 0.12 }), 0.), stop(solid(0x1c1924), 1.));
            if bc.0 > c.0 {
                paint([c, bc, bd, d], side(90.));
            }
            if ba.0 < a.0 {
                paint([a, ba, be, e], side(270.));
            }
            // Its top, the light running along its front edge; its underside, when the eye is lower.
            if ba.1 < a.1 {
                let (near, far) = if k.lit { (0.85, 0.3) } else { (0.35, 0.08) };
                let stone = solid(0x2a2633);
                paint([a, c, bc, ba], linear_gradient(0., stop(mix(stone, k.light, near), 0.), stop(mix(solid(0x1b1822), k.light, far), 1.)));
            } else {
                paint([e, d, bd, be], solid(0x09080c).into());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_shows_its_top_and_the_side_towards_the_middle() {
        let eye = (500., -260.);
        // At the left: its back is up and to the right; at the right, up and to the left.
        let (x, y) = back((100., 300.), eye, 0.);
        assert!(x > 100. && y < 300.);
        assert!(back((900., 300.), eye, 0.).0 < 900.);
        // However large the window, within the gap between two.
        for p in [(-4000., 6000.), (5000., 6000.)] {
            let q = back(p, eye, 1.);
            assert!((q.0 - p.0).abs() < GAP.0 && (q.1 - p.1).abs() < GAP.1);
        }
    }

    #[test]
    fn blocks_stand_apart_in_rows() {
        let at = |i| place(i, 3, 300., 0.);
        assert_eq!(at(0), (0., ABOVE));
        assert_eq!(at(1).0, 300. + GAP.0);
        assert_eq!(at(3), (0., ABOVE + HEIGHT + GAP.1));
        assert!(height(4, 3) >= at(3).1 + HEIGHT);
        // The one picked, out as far as it goes, doesn't touch the next.
        assert!(place(0, 3, 300., 1.).1 + HEIGHT < at(3).1 - 20.);
    }

    #[test]
    fn a_block_comes_out_and_goes_back_in() {
        let (id, mut blocks) = (Uuid::new_v4(), Blocks::default());
        let settle = |blocks: &mut Blocks, picked| {
            let mut now = Instant::now();
            for _ in 0..200 {
                now += std::time::Duration::from_millis(16);
                if !blocks.step(picked, now) {
                    return;
                }
            }
            panic!("still moving");
        };
        blocks.hover = Some(id);
        settle(&mut blocks, None);
        assert_eq!(blocks.out(id), HOVERED);
        settle(&mut blocks, Some(id));
        assert_eq!(blocks.out(id), 1.);
        blocks.hover = None;
        settle(&mut blocks, None);
        assert_eq!(blocks.out(id), 0.);
        assert!(blocks.out.is_empty());
    }
}
