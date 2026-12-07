//! The Christmas theme's touches on the « Verre » look: a winter night for the wallpaper (stars, the
//! moon, snowy hills and their fir trees, drawn once in its image), snow falling behind the glass,
//! fairy lights strung along the top of the window, and Santa's sleigh crossing the sky now and then.
//! The theme is put on by itself once each season (`ui::run`); its motion can be turned off in Settings
//! › Appearance.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{AnyElement, BoxShadow, Context, Div, Window, div, point, prelude::*, px};

use super::Shell;
use crate::ui::Look;
use crate::ui::colors::hex;

/// Set at start when the theme was just put on by itself: the first window says so.
pub static WELCOME: AtomicBool = AtomicBool::new(false);

/// About 30 frames a second: smooth enough for snow, half the work of the screen's rate.
const FRAME: Duration = Duration::from_millis(33);
/// The sleigh: its first crossing a little after the start, then every so often, how long one lasts.
const SLEIGH_FIRST: f32 = 7.;
const SLEIGH_EVERY: f32 = 150.;
const SLEIGH_TIME: f32 = 12.;
/// The fairy lights' colors: gold, cranberry, fir green, ice blue, warm white.
const BULBS: [u32; 5] = [0xffc95c, 0xff4d6d, 0x4ade80, 0x7dd3fc, 0xfff1d6];

/// The animation's clock, and whether a frame is already asked for.
pub(super) struct Motion {
    start: Instant,
    ticking: bool,
}

impl Default for Motion {
    fn default() -> Self {
        Self { start: Instant::now(), ticking: false }
    }
}

/// A number in [0, 1) for `i` and `k`, always the same: each flake, star and tree keeps its place.
fn rnd(i: u32, k: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b1) ^ k.wrapping_mul(0x85eb_ca77) ^ 0x27d4_eb2f;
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

impl Shell {
    /// While the theme's motion shows: the next frame in a moment, unless the window is in the
    /// background (it stays still there, and costs nothing).
    fn christmas_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.christmas.ticking || !window.is_window_active() {
            return;
        }
        self.christmas.ticking = true;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(FRAME).await;
            let _ = this.update(cx, |this, cx| {
                this.christmas.ticking = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// The theme just put on by itself: a toast says so, and how to go back.
    pub(super) fn christmas_welcome(&mut self) {
        if WELCOME.swap(false, Ordering::Relaxed) {
            let t = self.config.settings.language.strings();
            self.notice(true, t.christmas_welcome_title.to_owned(), t.christmas_welcome_body.to_owned(), None, true);
        }
    }

    /// The snow, behind the glass: three depths, the far flakes small and slow, the near ones big, soft
    /// and quick, all swaying in a light wind.
    pub(super) fn christmas_back(&mut self, w: f32, h: f32, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !cx.global::<Look>().christmas_motion {
            return None;
        }
        self.christmas_tick(window, cx);
        let t = self.christmas.start.elapsed().as_secs_f32();
        let count = ((w * h) / 9_000.).clamp(70., 190.) as u32;
        let mut layer = div().absolute().top_0().left_0().size_full().overflow_hidden();
        for i in 0..count {
            let depth = rnd(i, 1);
            // Far (half of them), middle, near.
            let (size, speed, alpha, soft) = if depth < 0.5 {
                (1.6 + rnd(i, 2) * 1.2, 16. + rnd(i, 3) * 12., 0.45 + rnd(i, 4) * 0.2, false)
            } else if depth < 0.86 {
                (2.8 + rnd(i, 2) * 1.6, 30. + rnd(i, 3) * 18., 0.7 + rnd(i, 4) * 0.25, false)
            } else {
                (7. + rnd(i, 2) * 6., 52. + rnd(i, 3) * 24., 0.16 + rnd(i, 4) * 0.1, true)
            };
            let span = h + 40.;
            let y = (rnd(i, 5) * span + t * speed) % span - 20.;
            let sway = (t * (0.35 + rnd(i, 6) * 0.5) + rnd(i, 7) * 2. * PI).sin() * (6. + rnd(i, 8) * 18.);
            // The wind takes them a little to the right, the near ones more.
            let x = (rnd(i, 9) * w + t * speed * 0.18 + sway).rem_euclid(w + 20.) - 10.;
            let mut flake = div().absolute().left(px(x - size / 2.)).top(px(y - size / 2.)).size(px(size)).rounded_full().bg(hex(0xf4f9ff, alpha));
            if soft {
                flake = flake.shadow(glow(0xf4f9ff, alpha, size * 0.9, 0.));
            }
            layer = layer.child(flake);
        }
        Some(layer.into_any_element())
    }

    /// Above everything but the menus: the fairy lights along the top of the window, and the sleigh when
    /// it crosses. Nothing here takes the pointer.
    pub(super) fn christmas_front(&self, w: f32, h: f32, cx: &Context<Self>) -> Option<AnyElement> {
        if !cx.global::<Look>().christmas_motion {
            return None;
        }
        let t = self.christmas.start.elapsed().as_secs_f32();
        let layer = div().absolute().top_0().left_0().size_full().child(garland(w, t)).children(sleigh(w, h, t));
        Some(layer.into_any_element())
    }
}

/// The wire's height at `x` in a span from `a` to `b`: hung from both ends, sagging in the middle.
fn wire_y(x: f32, a: f32, b: f32) -> f32 {
    const TOP: f32 = 1.;
    const SAG: f32 = 9.;
    let u = (2. * (x - a) / (b - a) - 1.).clamp(-1., 1.);
    TOP + SAG * (1. - u * u)
}

/// Fairy lights strung in swags along the top of the window, a wave of light running through them
/// and a bulb sparkling here and there.
fn garland(w: f32, t: f32) -> Div {
    let spans = ((w / 230.).round() as usize).max(2);
    let span_w = w / spans as f32;
    let mut layer = div().absolute().top_0().left_0().size_full();
    // The wire: small beads close together.
    let mut x = 0.;
    while x < w {
        let s = (x / span_w).floor();
        let y = wire_y(x, s * span_w, (s + 1.) * span_w);
        layer = layer.child(div().absolute().left(px(x)).top(px(y)).size(px(1.6)).rounded_full().bg(hex(0x9fb5ad, 0.55)));
        x += 3.;
    }
    // The bulbs, hanging from the wire, none on the hooks.
    const STEP: f32 = 34.;
    let mut i = 0u32;
    let mut x = STEP / 2.;
    while x < w {
        let s = (x / span_w).floor();
        let (a, b) = (s * span_w, (s + 1.) * span_w);
        if x - a > 12. && b - x > 12. {
            let color = BULBS[i as usize % BULBS.len()];
            // The chase: a wave going along, plus each bulb's own breathing.
            let wave = 0.5 + 0.5 * (t * 2.1 - i as f32 * 0.55).sin();
            let own = 0.5 + 0.5 * (t * (0.8 + rnd(i, 20) * 0.9) + rnd(i, 21) * 6.).sin();
            let mut lit = 0.3 + 0.5 * wave + 0.2 * own;
            // Now and then, a sparkle.
            let beat = (t * 0.7 + rnd(i, 22) * 40.).fract();
            if rnd(i, 23 + (t * 0.7 + rnd(i, 22) * 40.) as u32) < 0.08 && beat < 0.25 {
                lit = 1.15;
            }
            let lit = lit.min(1.15);
            let y = wire_y(x, a, b);
            // A little tilt, as hung by hand.
            let lean = (rnd(i, 24) - 0.5) * 2.;
            // The socket, dark, then the bulb glowing.
            layer = layer.child(div().absolute().left(px(x - 2. + lean * 0.3)).top(px(y)).w(px(4.)).h(px(3.)).rounded(px(1.)).bg(hex(0x2c3b38, 0.95)));
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(x - 3. + lean))
                    .top(px(y + 2.5))
                    .w(px(6.))
                    .h(px(9.))
                    .rounded_full()
                    .bg(hex(color, (0.45 + 0.55 * lit).min(1.)))
                    .shadow(glow(color, (0.75 * lit).min(0.9), 10. + 6. * lit, 1.)),
            );
            i += 1;
        }
        x += STEP;
    }
    layer
}

/// Santa's sleigh crossing the sky along an arc, a trail of gold dust behind it, once in a while.
fn sleigh(w: f32, h: f32, t: f32) -> Option<Div> {
    let since = if t < SLEIGH_FIRST { return None } else { (t - SLEIGH_FIRST) % SLEIGH_EVERY };
    if since > SLEIGH_TIME {
        return None;
    }
    let (sw, sh) = (128., 36.);
    let place = |p: f32| {
        let x = -sw - 40. + p * (w + sw + 80.);
        let y = h * 0.22 - (p * PI).sin() * h * 0.13 + (p * 26.).sin() * 3.;
        (x, y)
    };
    let p = since / SLEIGH_TIME;
    let (x, y) = place(p);
    // In and out softly at the edges.
    let fade = (p * 12.).min((1. - p) * 12.).clamp(0., 1.);
    let mut layer = div().absolute().top_0().left_0().size_full();
    // The trail: where the sleigh was a moment ago, from its runners, the dust thinning out and
    // twinkling.
    const DUST: u32 = 34;
    for k in 1..=DUST {
        let back = k as f32 * 0.0045;
        if p - back < 0. {
            break;
        }
        let (dx, dy) = place(p - back);
        let fall = k as f32 * 0.9;
        let jitter = (rnd(k, 30) - 0.5) * 10.;
        let left = 1. - k as f32 / DUST as f32;
        let twinkle = 0.55 + 0.45 * (t * 9. + k as f32 * 1.7).sin();
        let size = 1.5 + 3. * left * rnd(k, 31).max(0.4);
        let color = if k % 3 == 0 { 0xfff6e0 } else { 0xffd37a };
        layer = layer.child(
            div()
                .absolute()
                .left(px(dx + 8. + jitter))
                .top(px(dy + sh - 6. + fall + jitter * 0.4))
                .size(px(size))
                .rounded_full()
                .bg(hex(color, left * twinkle * fade))
                .shadow(glow(color, 0.6 * left * fade, 6., 0.)),
        );
    }
    // A warm glow around it, and the silhouette in gold.
    layer = layer.child(div().absolute().left(px(x + 10.)).top(px(y + 4.)).w(px(sw - 20.)).h(px(sh - 8.)).rounded_full().shadow(glow(0xffc95c, 0.28 * fade, 36., 4.)));
    layer = layer.child(div().absolute().left(px(x)).top(px(y)).child(crate::ui::icons::icon("sleigh", sw, hex(0xffe3a3, 0.95 * fade)).w(px(sw)).h(px(sh))));
    Some(layer)
}

/// The winter night drawn in the wallpaper's image: what of it is at each point, for a window of
/// `w` × `h` points.
pub(super) struct Night {
    w: f32,
    h: f32,
    /// The bright stars, with a soft halo: x, y, size.
    stars: Vec<(f32, f32, f32)>,
    /// The fir trees: middle x, base y, height, and how dark (the far ones lighter, in the haze).
    trees: Vec<(f32, f32, f32, f32)>,
}

impl Night {
    pub(super) fn new(w: f32, h: f32) -> Self {
        let stars = (0..18).map(|i| (rnd(i, 40) * w, rnd(i, 41) * h * 0.55, 1.2 + rnd(i, 42) * 1.6)).collect();
        let mut trees = Vec::new();
        // On the far hill, in groups; on the near one, a few big ones.
        let far = (w / 30.) as u32;
        for i in 0..far {
            if rnd(i, 50) < 0.38 {
                continue;
            }
            let x = (i as f32 + 0.5 + (rnd(i, 51) - 0.5) * 0.8) * w / far as f32;
            let height = 16. + rnd(i, 52) * 26.;
            trees.push((x, far_hill(x, w, h) + 5., height, 0.5));
        }
        let near = (w / 120.) as u32;
        for i in 0..near {
            if rnd(i, 60) < 0.3 {
                continue;
            }
            let x = (i as f32 + 0.5 + (rnd(i, 61) - 0.5) * 0.7) * w / near as f32;
            let height = 44. + rnd(i, 62) * 40.;
            trees.push((x, near_hill(x, w, h) + 8., height, 0.78));
        }
        Self { w, h, stars, trees }
    }

    /// The night at a point over `c`, the wallpaper's color there (0 to 1 each).
    pub(super) fn paint(&self, x: f32, y: f32, c: &mut [f32; 3]) {
        let (w, h) = (self.w, self.h);
        let over = |c: &mut [f32; 3], color: u32, a: f32| {
            let a = a.clamp(0., 1.);
            let [r, g, b] = [(color >> 16) & 0xff, (color >> 8) & 0xff, color & 0xff].map(|v| v as f32 / 255.);
            *c = [c[0] + (r - c[0]) * a, c[1] + (g - c[1]) * a, c[2] + (b - c[2]) * a];
        };
        // The sky a little deeper at the top.
        over(c, 0x02070c, 0.35 * (1. - y / h).max(0.));
        // Stars: one in a few hundred points, fewer toward the hills.
        let sky = (1. - y / (h * 0.75)).clamp(0., 1.);
        if sky > 0. {
            let (cx_, cy_) = ((x / 2.) as u32, (y / 2.) as u32);
            let r = rnd(cx_, cy_.wrapping_add(7_919));
            if r < 0.0042 * sky {
                over(c, 0xf2f6ff, (0.35 + rnd(cx_, cy_ ^ 0x55) * 0.6) * sky);
            }
        }
        for &(sx, sy, size) in &self.stars {
            let d = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt();
            if d < size * 6. {
                over(c, 0xf6f8ff, (-(d / size).powi(2) * 0.9).exp() * 0.95);
            }
        }
        // The moon: a crescent, the rest of its disk faintly lit, a halo around.
        let (mx, my, mr) = (w * 0.80, h * 0.15, 24.);
        let d = ((x - mx).powi(2) + (y - my).powi(2)).sqrt();
        if d < mr + 260. {
            over(c, 0xfff2d6, 0.2 * (-(d - mr).max(0.) / 70.).exp());
            if d < mr + 1. {
                let edge = (mr + 1. - d).min(1.);
                let shade = ((x - mx - 9.).powi(2) + (y - my + 6.).powi(2)).sqrt();
                let lit = ((shade - mr + 1.5) / 2.).clamp(0., 1.);
                over(c, 0xfff6e2, edge * (0.12 + 0.83 * lit));
            }
        }
        // The far hill, in the haze, its ridge catching the moonlight.
        let hf = far_hill(x, w, h);
        if y > hf {
            over(c, 0x8ea6b6, 0.24);
            over(c, 0xdbe8f2, 0.3 * (1. - (y - hf) / 3.).max(0.));
        }
        // The near hill, all snow, lighter at the top.
        let hn = near_hill(x, w, h);
        if y > hn {
            over(c, 0xdfeaf3, 0.36 - 0.14 * ((y - hn) / (h - hn).max(1.)));
            over(c, 0xffffff, 0.35 * (1. - (y - hn) / 2.5).max(0.));
            // Glints in the snow.
            if rnd((x / 2.) as u32, (y / 2.) as u32 ^ 0xabc) < 0.006 {
                over(c, 0xffffff, 0.55);
            }
        }
        // The fir trees, dark against the snow, snow on their branches.
        for &(tx, base, height, dark) in &self.trees {
            let half = height * 0.36;
            if (x - tx).abs() > half || y > base || y < base - height {
                continue;
            }
            // The trunk.
            if y > base - height * 0.12 && (x - tx).abs() < height * 0.04 {
                over(c, 0x081316, dark);
                continue;
            }
            // Three tiers, each a triangle a little wider than the one above.
            for k in 0..3 {
                let top = base - height + k as f32 * height * 0.25;
                let bottom = top + height * 0.42;
                if y < top || y > bottom {
                    continue;
                }
                let reach = (y - top) / (bottom - top) * half * (0.62 + 0.19 * k as f32);
                if (x - tx).abs() < reach {
                    over(c, 0x06120f, dark);
                    // The snow on the tier's lower edge.
                    if bottom - y < 1.8 + height * 0.02 {
                        over(c, 0xeef5fa, 0.55 * dark);
                    }
                    break;
                }
            }
        }
    }
}

fn far_hill(x: f32, w: f32, h: f32) -> f32 {
    let u = x / w;
    h * (0.79 + 0.035 * (u * 5.3 + 0.7).sin() + 0.018 * (u * 12.1 + 2.).sin())
}

fn near_hill(x: f32, w: f32, h: f32) -> f32 {
    let u = x / w;
    h * (0.885 + 0.03 * (u * 3.4 + 2.2).sin() + 0.014 * (u * 9.7 + 0.4).sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_flake_keeps_its_place() {
        assert_eq!(rnd(3, 5), rnd(3, 5));
        assert_ne!(rnd(3, 5), rnd(4, 5));
        assert!((0..1000).all(|i| (0.0..1.0).contains(&rnd(i, 9))));
    }

    #[test]
    fn the_garland_hangs_from_both_ends() {
        assert!((wire_y(0., 0., 200.) - wire_y(200., 0., 200.)).abs() < 1e-3);
        assert!(wire_y(100., 0., 200.) > wire_y(10., 0., 200.));
    }

    #[test]
    fn the_sleigh_comes_by_now_and_then() {
        assert!(sleigh(1200., 800., SLEIGH_FIRST - 1.).is_none());
        assert!(sleigh(1200., 800., SLEIGH_FIRST + SLEIGH_TIME / 2.).is_some());
        assert!(sleigh(1200., 800., SLEIGH_FIRST + SLEIGH_TIME + 5.).is_none());
        assert!(sleigh(1200., 800., SLEIGH_FIRST + SLEIGH_EVERY + 1.).is_some());
    }

    #[test]
    fn the_night_has_snow_at_the_bottom_and_sky_at_the_top() {
        let night = Night::new(1200., 800.);
        let mut sky = [0.05, 0.08, 0.09];
        night.paint(300., 40., &mut sky);
        let mut snow = [0.05, 0.08, 0.09];
        night.paint(600., 795., &mut snow);
        assert!(snow[0] > sky[0] + 0.2, "{snow:?} {sky:?}");
    }
}
