//! The startup screen, in the Verre style, « Verre qui se forme » made big: the wallpaper's colors
//! light up and drift, shards of broken glass fly in from every side, spinning, and fit together into a
//! pane, its cracks heal, « Ronnie » strikes onto it with a flash, a glow and a shake, a wave of light and sparks burst
//! out of it, a reflection runs across; then the glass fades onto the interface. A click or a key
//! skips it. The Obsidienne theme has its own (see `overture`). (Settings › Démarrage.) Development: `RONNIE_GPUI_SPLASH_AT=<seconds>` holds it at a moment.

use std::f32::consts::PI;
use std::time::Instant;

use gpui::{AnyElement, BoxShadow, Context, Div, FontWeight, Hsla, Window, div, linear_color_stop, linear_gradient, point, prelude::*, px};

use super::{Shell, blob, glass_panel, with_alpha_hsla};
use crate::ui::Look;

/// When the glass starts fading out, and when it's gone (seconds).
const EXIT: f32 = 3.7;
const END: f32 = 4.2;
/// When the name strikes the glass.
const STRIKE: f32 = 1.3;

/// The glass pane's size.
const PW: f32 = 460.;
const PH: f32 = 220.;
const RADIUS: f32 = 32.;
/// How the pane is broken: cracks running out of a point of impact, crossed by uneven rings.
const IMPACT: (f32, f32) = (-34., -12.);
const SPOKES: usize = 11;
const RINGS: [f32; 5] = [0., 48., 112., 205., 420.];

/// One shard of the pane: its corners around the pane's middle, its ring (0 = at the impact).
struct Shard {
    points: Vec<(f32, f32)>,
    ring: usize,
}

/// The pane with its round corners, as a polygon (convex, counter-clockwise on screen).
fn pane_outline() -> Vec<(f32, f32)> {
    let (hw, hh, r) = (PW / 2., PH / 2., RADIUS);
    let mut out = Vec::new();
    for (cx, cy, from) in [(hw - r, hh - r, 0.), (-hw + r, hh - r, 0.5), (-hw + r, -hh + r, 1.), (hw - r, -hh + r, 1.5)] {
        for k in 0..=6 {
            let a = (from + k as f32 / 12.) * PI;
            out.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    out
}

/// `poly` cut to what lies inside the convex `clip` (Sutherland–Hodgman).
fn clip_to(poly: Vec<(f32, f32)>, clip: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out = poly;
    for e in 0..clip.len() {
        let (a, b) = (clip[e], clip[(e + 1) % clip.len()]);
        let inside = |p: (f32, f32)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) >= 0.;
        let cross = |p: (f32, f32), q: (f32, f32)| {
            let (d1, d2) = ((b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0), (b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0));
            let k = d1 / (d1 - d2);
            (p.0 + (q.0 - p.0) * k, p.1 + (q.1 - p.1) * k)
        };
        let input = std::mem::take(&mut out);
        for i in 0..input.len() {
            let (p, q) = (input[i], input[(i + 1) % input.len()]);
            match (inside(p), inside(q)) {
                (true, true) => out.push(q),
                (true, false) => out.push(cross(p, q)),
                (false, true) => {
                    out.push(cross(p, q));
                    out.push(q);
                }
                (false, false) => {}
            }
        }
        if out.is_empty() {
            break;
        }
    }
    out
}

/// The shards of the pane, always the same.
fn shards() -> Vec<Shard> {
    let angle = |i: usize| 2. * PI * i as f32 / SPOKES as f32 + (hash(i, 7.) - 0.5) * 0.4;
    let point = |ring: usize, i: usize| {
        let i = i % SPOKES;
        let r = if (1..RINGS.len() - 1).contains(&ring) { RINGS[ring] * (0.72 + 0.56 * hash(i + ring * 31, 8.)) } else { RINGS[ring] };
        let a = angle(i);
        (IMPACT.0 + r * a.cos(), IMPACT.1 + r * a.sin())
    };
    let outline = pane_outline();
    let mut out = Vec::new();
    for ring in 0..RINGS.len() - 1 {
        for i in 0..SPOKES {
            let poly = if ring == 0 { vec![IMPACT, point(1, i), point(1, i + 1)] } else { vec![point(ring, i), point(ring, i + 1), point(ring + 1, i + 1), point(ring + 1, i)] };
            let points = clip_to(poly, &outline);
            if points.len() >= 3 {
                out.push(Shard { points, ring });
            }
        }
    }
    out
}

/// 0 → 1 between `from` and `to`, eased.
fn ramp(t: f32, from: f32, to: f32) -> f32 {
    let k = ((t - from) / (to - from)).clamp(0., 1.);
    1. - (1. - k).powi(3)
}

/// 0 → 1 between `from` and `to`, overshooting a little before settling.
fn bounce(t: f32, from: f32, to: f32) -> f32 {
    let k = ((t - from) / (to - from)).clamp(0., 1.);
    let c = 1.9;
    1. + (c + 1.) * (k - 1.).powi(3) + c * (k - 1.).powi(2)
}

/// A steady pseudo-random number in 0..1 for `i`.
fn hash(i: usize, salt: f32) -> f32 {
    ((i as f32 * 12.9898 + salt * 78.233).sin() * 43758.547).fract().abs()
}

fn at(x: f32, y: f32, w: f32, h: f32) -> Div {
    div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h))
}

fn white(a: f32) -> Hsla {
    gpui::hsla(0., 0., 1., a.clamp(0., 1.))
}

impl Shell {
    /// The moment of the splash, in seconds (held still for development).
    fn splash_time(&self) -> Option<f32> {
        let at = self.splash?;
        if cfg!(debug_assertions) && let Some(t) = std::env::var("RONNIE_GPUI_SPLASH_AT").ok().and_then(|s| s.parse::<f32>().ok()) {
            return Some(t);
        }
        Some(at.elapsed().as_secs_f32())
    }

    /// Whether the splash still shows (and asks for the next frame).
    pub(super) fn splash_running(&mut self) -> bool {
        let end = if self.pile_theme() { super::overture::END } else { END };
        if self.splash_time().is_some_and(|t| t >= end) {
            self.splash = None;
        }
        self.splash.is_some()
    }

    /// Whether the splash hides all the rest, which then needn't be drawn. (Not at the very start: the
    /// terminals learn their size from it.)
    pub(super) fn splash_covers(&self) -> bool {
        self.pile_theme() && self.splash_time().is_some_and(|t| (0.6..4.4).contains(&t))
    }

    pub(super) fn skip_splash(&mut self, cx: &mut Context<Self>) -> bool {
        if self.splash.take().is_some() {
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn splash_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let last = std::mem::take(&mut self.splash_images);
        if !self.splash_running() {
            for image in last {
                cx.drop_image(image, Some(window));
            }
            return None;
        }
        let t = self.splash_time()?;
        window.request_animation_frame();
        let look = cx.global::<Look>().clone();
        let g = look.glass.clone();
        let strings = self.config.settings.language.strings();
        let vp = window.viewport_size();
        let (w, h) = (f32::from(vp.width), f32::from(vp.height));
        if g.obsidian {
            for image in last {
                cx.drop_image(image, Some(window));
            }
            return Some(self.overture(t, w, h, cx));
        }
        let (cx0, cy0) = (w / 2., h / 2.);

        let out = ramp(t, EXIT, END);
        let lit = ramp(t, 0., 0.7);
        // The seams healing: the shards give way to the whole pane.
        let whole = ramp(t, 1.05, 1.3);
        let strike = ramp(t, STRIKE, STRIKE + 0.22);
        let since = (t - STRIKE).max(0.);
        let struck = t >= STRIKE;
        // The flash of the strike, and what's left of it.
        let flash = if struck { (1. - since / 0.35).max(0.) } else { 0. };
        let shine = ((t - 1.85) / 0.5).clamp(0., 1.);
        let credit = ramp(t, 1.9, 2.3);
        // The shake of the strike, dying out.
        let shake = if struck { (since * 70.).sin() * 7. * (1. - since / 0.3).max(0.) } else { 0. };
        let lift = out * 30.;

        let mut layer = div().id("splash").absolute().top_0().left_0().size_full().bg(g.base).opacity(1. - out).cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
            this.skip_splash(cx);
        }));
        // The wallpaper's colors drifting, flaring up at the strike.
        for (i, s) in crate::ui::colors::wallpaper(&look.wallpaper, g.dark).into_iter().enumerate() {
            let dx = (t * 0.9 + i as f32 * 2.1).sin() * 50.;
            let dy = (t * 0.7 + i as f32 * 1.3).cos() * 35.;
            layer = layer.child(blob(w * s.x + dx, h * s.y + dy, s.radius * (1. + 0.15 * flash), s.color, (s.alpha * lit * (1. + 0.6 * flash)).min(1.)));
        }

        // The glow behind the pane, lit by the strike and breathing after.
        let breathe = 0.5 + 0.12 * (since * 3.).sin();
        let glow = if struck { (flash * 0.9 + breathe * strike).min(1.) * (1. - out) } else { 0. };
        if glow > 0. {
            let a = g.accent;
            let mut halo = div().absolute().top_0().left_0().size_full();
            // Soft discs stacked, each blurred, so that no edge shows.
            const STEPS: usize = 10;
            for k in 0..STEPS {
                let r = 330. * (1. - k as f32 / STEPS as f32 * 0.8);
                let alpha = glow * 0.045;
                halo = halo.child(at(cx0 - r, cy0 - r, r * 2., r * 2.).rounded_full().bg(with_alpha_hsla(a, alpha)).shadow(vec![BoxShadow {
                    color: with_alpha_hsla(a, alpha),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(r * 0.6),
                    spread_radius: px(0.),
                }]));
            }
            layer = layer.child(halo);
        }

        // The waves of light, out of the pane.
        if struck && since < 1.1 {
            let far = w.max(h) * 0.95;
            for (k, delay) in [0., 0.12].into_iter().enumerate() {
                let p = ((since - delay) / 0.95).clamp(0., 1.);
                if p <= 0. || p >= 1. {
                    continue;
                }
                let rx = PW / 2. + p * far;
                let ry = PH / 2. + p * far * 0.7;
                let alpha = (1. - p).powi(2) * if k == 0 { 0.7 } else { 0.4 };
                let ring = at(cx0 - rx, cy0 - ry, rx * 2., ry * 2.).rounded_full().border_color(with_alpha_hsla(g.accent, alpha));
                layer = layer.child(if k == 0 { ring.border_2() } else { ring.border_1() });
            }
        }

        // The sparks, thrown out of the pane's edges.
        if struck && since < 0.9 {
            let p = since / 0.9;
            for i in 0..36 {
                let angle = hash(i, 1.) * 2. * PI;
                let speed = 180. + hash(i, 2.) * 320.;
                let (dx, dy) = (angle.cos(), angle.sin());
                // From the pane's edge, in that direction.
                let edge = (PW / 2. / dx.abs().max(1e-3)).min(PH / 2. / dy.abs().max(1e-3));
                let d = edge + speed * (1. - (1. - p).powi(2));
                let size = 2. + hash(i, 3.) * 3.5;
                let color = if i % 3 == 0 { white(1.) } else { g.accent };
                layer = layer.child(at(cx0 + dx * d - size / 2., cy0 + dy * d - size / 2. + p * p * 60., size, size).rounded_full().bg(with_alpha_hsla(color, (1. - p).powf(1.5))).shadow(vec![BoxShadow {
                    color: with_alpha_hsla(g.accent, 0.8 * (1. - p)),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(8.),
                    spread_radius: px(0.),
                }]));
            }
        }

        // The pane's place on the screen.
        let (px0, py0) = (cx0 - PW / 2. + shake, cy0 - PH / 2. - lift + shake * 0.4);

        // The shards of broken glass, flying in from every side and spinning, the outer ones first,
        // catching the light as they turn, their cracks shining as they land.
        if whole < 1. {
            let far = w.max(h) * 0.7;
            let (ox, oy) = (px0 + PW / 2., py0 + PH / 2.);
            let panel = with_alpha_hsla(g.panel, 0.62);
            let mut drawn: Vec<(Vec<(f32, f32)>, Hsla, Hsla, Hsla)> = Vec::new();
            for (i, shard) in shards().into_iter().enumerate() {
                let delay = 0.12 + (RINGS.len() - 2 - shard.ring) as f32 * 0.1 + hash(i, 4.) * 0.18;
                let k = ramp(t, delay, delay + 0.55);
                if k <= 0. {
                    continue;
                }
                let n = shard.points.len() as f32;
                let c = shard.points.iter().fold((0., 0.), |a, p| (a.0 + p.0 / n, a.1 + p.1 / n));
                let away = (c.1 - IMPACT.1).atan2(c.0 - IMPACT.0) + (hash(i, 5.) - 0.5) * 0.9;
                let d = far * (0.6 + hash(i, 6.) * 0.6) * (1. - k);
                let turn = (hash(i, 9.) - 0.5) * 5. * (1. - k);
                let grow = 1. + 0.5 * (1. - k);
                let (sin, cos) = turn.sin_cos();
                let points = shard
                    .points
                    .iter()
                    .map(|p| {
                        let (x, y) = ((p.0 - c.0) * grow, (p.1 - c.1) * grow);
                        (ox + c.0 + x * cos - y * sin + away.cos() * d, oy + c.1 + x * sin + y * cos + away.sin() * d)
                    })
                    .collect();
                let alpha = k * (1. - whole);
                let landed = ((t - delay - 0.55) / 0.3).clamp(0., 1.);
                let seam = (1. - landed) * k;
                let glint = 0.04 + 0.2 * (turn * 2. + i as f32).sin().abs() * (1. - k) + 0.06 * hash(i, 10.);
                drawn.push((points, with_alpha_hsla(panel, panel.a * alpha), white(glint * alpha), white((0.22 + 0.55 * seam) * alpha)));
            }
            layer = layer.child(
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let o = bounds.origin;
                        let at = |p: &(f32, f32)| point(o.x + px(p.0), o.y + px(p.1));
                        for (points, fill, glint, edge) in &drawn {
                            for (brush, color) in [(gpui::PathBuilder::fill(), *fill), (gpui::PathBuilder::fill(), *glint), (gpui::PathBuilder::stroke(px(1.)), *edge)] {
                                let mut path = brush;
                                path.move_to(at(&points[0]));
                                for p in &points[1..] {
                                    path.line_to(at(p));
                                }
                                path.close();
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, color);
                                }
                            }
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
        }

        // The name: struck onto the glass at once, from large, with a flash.
        let size = 88. * (1. + 0.7 * (1. - bounce(t, STRIKE, STRIKE + 0.32)));
        let name_color = if struck { gpui::hsla(g.accent.h, g.accent.s * flash, g.accent.l + (g.text.l - g.accent.l) * (1. - flash), 1.) } else { g.text };
        let name = div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(110.))
            .opacity(strike)
            .font_family("Metal Mania")
            .text_size(px(size))
            .text_color(if flash > 0. { name_color } else { g.text })
            .child("Ronnie");
        // The reflection: a band of light crossing the glass once.
        let band_x = 0.04 + shine * 0.66;
        let band = (shine > 0. && shine < 1.).then(|| {
            let lit = white(0.24 * (shine * PI).sin());
            let clear = white(0.);
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(gpui::relative(band_x))
                .w(px(150.))
                .flex()
                .child(div().flex_1().bg(linear_gradient(90., linear_color_stop(clear, 0.), linear_color_stop(lit, 1.))))
                .child(div().flex_1().bg(linear_gradient(90., linear_color_stop(lit, 0.), linear_color_stop(clear, 1.))))
        });
        let glass = glass_panel(&g)
            .absolute()
            .left(px(px0))
            .top(px(py0))
            .overflow_hidden()
            .w(px(PW))
            .h(px(PH))
            .rounded(px(RADIUS))
            .bg(with_alpha_hsla(g.panel, 0.55))
            .border_color(with_alpha_hsla(g.text, 0.18 + 0.5 * flash))
            .shadow(vec![
                BoxShadow { color: gpui::hsla(0., 0., 0., 0.4 * whole), offset: point(px(0.), px(30.)), blur_radius: px(80.), spread_radius: px(0.) },
                BoxShadow { color: with_alpha_hsla(g.accent, 0.55 * glow), offset: point(px(0.), px(0.)), blur_radius: px(40.), spread_radius: px(2.) },
            ])
            .opacity(whole)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .child(name)
            .child(div().opacity(credit).font_family(crate::ui::pane::mono_font()).text_size(px(13.)).text_color(g.muted).child(format!("v{}", crate::update::VERSION)))
            // Light from above, on the glass.
            .child(div().absolute().top_0().left_0().right_0().h(px(110.)).rounded_t(px(RADIUS)).bg(linear_gradient(180., linear_color_stop(white(0.10), 0.), linear_color_stop(white(0.), 1.))))
            // The flash, on the glass.
            .when(flash > 0., |d| d.child(div().absolute().top_0().left_0().size_full().rounded(px(RADIUS)).bg(white(0.45 * flash))))
            .children(band);

        let credit_line = credits(&g, strings, t, credit);

        // The whole screen flashing, lightly, at the strike.
        let screen_flash = (flash > 0.).then(|| div().absolute().top_0().left_0().size_full().bg(white(0.18 * flash * flash)));

        Some(layer.child(glass).child(credit_line).children(screen_flash).into_any_element())
    }

    /// The Obsidienne theme's: the record, the slabs named after the tabs, the name in metal.
    fn overture(&mut self, t: f32, w: f32, h: f32, cx: &mut Context<Self>) -> AnyElement {
        use super::overture::{Scene, names};
        let g = cx.global::<Look>().glass;
        let strings = self.config.settings.language.strings();
        let hue = |c: Option<ecolor::Color32>| c.map(crate::ui::colors::hsla);
        let tabs: Vec<_> = self.tabs.iter().map(|tab| (tab.title(cx).to_string(), hue(tab.color))).collect();
        let profiles = self.config.profiles.iter().map(|p| (p.name(strings.untitled).to_owned(), hue(p.tab.color)));
        // Few of them: what Ronnie has besides.
        let rest = [strings.srv_title, strings.music_nav, strings.notes, strings.cat_track, strings.cat_dev, strings.cat_projects, "Claude", strings.settings].map(|s| (s.to_owned(), None));
        // The name ends where it is in the column.
        let home = self.island_shown.then(|| (self.name_middle(), 38., 36.));
        let scene = Scene { t, light: g.accent, names: names(tabs.into_iter(), profiles.chain(rest)), home };
        let images = scene.images(w, h);
        self.splash_images = images.clone();
        let credit = ramp(t, 3.3, 3.8) * (1. - ramp(t, 4.2, 4.5));
        div()
            .id("splash")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.skip_splash(cx);
            }))
            .child(gpui::canvas(|_, _, _| {}, move |b, _, window, _| scene.paint(b, &images, window)).size_full())
            .child(credits(&g, strings, t, credit))
            .child(
                div().absolute().bottom(px(52.)).left_0().right_0().flex().justify_center().opacity(credit).font_family(crate::ui::pane::mono_font()).text_size(px(12.)).text_color(g.muted).child(format!("v{}", crate::update::VERSION)),
            )
            .child(
                div().absolute().right(px(24.)).bottom(px(24.)).h(px(36.)).px(px(16.)).rounded(px(9.)).flex().items_center().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(g.muted).bg(gpui::hsla(0.7, 0.18, 0.09, 0.7)).opacity(1. - ramp(t, 4.2, 4.5)).child(strings.tour_skip),
            )
            .into_any_element()
    }
}

/// At the bottom: made with love, the heart beating.
fn credits(g: &crate::ui::colors::Glass, strings: &crate::i18n::Strings, t: f32, seen: f32) -> Div {
    let beat = 1. + 0.18 * (t * 7.).sin().max(0.).powi(2);
    div()
        .absolute()
        .bottom(px(30.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .items_center()
        .gap(px(8.))
        .opacity(seen)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(g.muted)
        .child(strings.splash_made_with)
        .child(div().text_color(crate::ui::colors::danger()).text_size(px(13. * beat)).child("♥"))
        .child(strings.splash_by)
}

/// When a new window starts with its splash.
pub(super) fn start(show: bool) -> Option<Instant> {
    show.then(Instant::now)
}
