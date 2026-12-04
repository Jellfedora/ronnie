//! The startup screen, in the Verre style, « Verre qui se forme » made big: the wallpaper's colors
//! light up and drift, shards of glass fly in from every side and fit together into a pane, its seams
//! heal, « Ronnie » strikes onto it with a flash, a glow and a shake, a wave of light and sparks burst
//! out of it, a reflection runs across; then the glass fades onto the interface. A click or a key
//! skips it. (Settings › Démarrage.) Development: `RONNIE_GPUI_SPLASH_AT=<seconds>` holds it at a moment.

use std::f32::consts::PI;
use std::time::Instant;

use gpui::{AnyElement, BoxShadow, Context, Div, FontWeight, Hsla, Window, div, linear_color_stop, linear_gradient, point, prelude::*, px};

use super::{Shell, blob, glass_panel, with_alpha_hsla};
use crate::ui::Look;

/// When the glass starts fading out, and when it's gone (seconds).
const EXIT: f32 = 2.7;
const END: f32 = 3.2;
/// When the name strikes the glass.
const STRIKE: f32 = 1.3;

/// The glass pane's size.
const PW: f32 = 460.;
const PH: f32 = 220.;
const RADIUS: f32 = 32.;
/// Where the pane breaks into shards: uneven columns and rows.
const COLS: [f32; 8] = [0., 62., 128., 196., 250., 318., 392., PW];
const ROWS: [f32; 4] = [0., 70., 146., PH];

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
        if self.splash_time().is_some_and(|t| t >= END) {
            self.splash = None;
        }
        self.splash.is_some()
    }

    pub(super) fn skip_splash(&mut self, cx: &mut Context<Self>) -> bool {
        if self.splash.take().is_some() {
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn splash_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.splash_running() {
            return None;
        }
        let t = self.splash_time()?;
        window.request_animation_frame();
        let look = cx.global::<Look>().clone();
        let g = look.glass.clone();
        let strings = self.config.settings.language.strings();
        let vp = window.viewport_size();
        let (w, h) = (f32::from(vp.width), f32::from(vp.height));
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

        // The shards, flying in from every side, their seams catching the light as they land.
        if whole < 1. {
            let far = w.max(h) * 0.75;
            let mut n = 0;
            for r in 0..ROWS.len() - 1 {
                for c in 0..COLS.len() - 1 {
                    let i = n;
                    n += 1;
                    let (x, y) = (COLS[c], ROWS[r]);
                    let (sw, sh) = (COLS[c + 1] - x, ROWS[r + 1] - y);
                    let delay = 0.12 + hash(i, 4.) * 0.45;
                    let k = ramp(t, delay, delay + 0.5);
                    if k <= 0. {
                        continue;
                    }
                    // Away from the middle, a little off to the side.
                    let (mx, my) = (x + sw / 2. - PW / 2., y + sh / 2. - PH / 2.);
                    let angle = my.atan2(mx) + (hash(i, 5.) - 0.5) * 1.2;
                    let d = far * (0.7 + hash(i, 6.) * 0.5) * (1. - k);
                    let grow = 1. + 0.8 * (1. - k);
                    let (gw, gh) = (sw * grow, sh * grow);
                    let (sx, sy) = (px0 + x + sw / 2. + angle.cos() * d - gw / 2., py0 + y + sh / 2. + angle.sin() * d - gh / 2.);
                    let landed = ((t - delay - 0.5) / 0.25).clamp(0., 1.);
                    let seam = (1. - landed) * k;
                    let mut shard = at(sx, sy, gw, gh)
                        .opacity(k * (1. - whole))
                        .bg(with_alpha_hsla(g.panel, 0.6))
                        .border_1()
                        .border_color(with_alpha_hsla(g.text, 0.16 + 0.5 * seam))
                        .bg(linear_gradient(160., linear_color_stop(white(0.10 + 0.25 * seam), 0.), linear_color_stop(with_alpha_hsla(g.panel, 0.6), 0.8)))
                        .rounded(px(3.));
                    // The pane's round corners.
                    let last_c = c == COLS.len() - 2;
                    let last_r = r == ROWS.len() - 2;
                    let round = px(RADIUS * grow);
                    shard = match (c == 0, last_c, r == 0, last_r) {
                        (true, _, true, _) => shard.rounded_tl(round),
                        (_, true, true, _) => shard.rounded_tr(round),
                        (true, _, _, true) => shard.rounded_bl(round),
                        (_, true, _, true) => shard.rounded_br(round),
                        _ => shard,
                    };
                    layer = layer.child(shard);
                }
            }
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
            .child(div().opacity(credit).font_family(crate::ui::pane::MONO).text_size(px(13.)).text_color(g.muted).child(format!("v{}", crate::update::VERSION)))
            // Light from above, on the glass.
            .child(div().absolute().top_0().left_0().right_0().h(px(110.)).rounded_t(px(RADIUS)).bg(linear_gradient(180., linear_color_stop(white(0.10), 0.), linear_color_stop(white(0.), 1.))))
            // The flash, on the glass.
            .when(flash > 0., |d| d.child(div().absolute().top_0().left_0().size_full().rounded(px(RADIUS)).bg(white(0.45 * flash))))
            .children(band);

        // At the bottom: made with love, the heart beating.
        let beat = 1. + 0.18 * (t * 7.).sin().max(0.).powi(2);
        let credit_line = div()
            .absolute()
            .bottom(px(30.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .items_center()
            .gap(px(8.))
            .opacity(credit)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(g.muted)
            .child(strings.splash_made_with)
            .child(div().text_color(crate::ui::colors::danger()).text_size(px(13. * beat)).child("♥"))
            .child(strings.splash_by);

        // The whole screen flashing, lightly, at the strike.
        let screen_flash = (flash > 0.).then(|| div().absolute().top_0().left_0().size_full().bg(white(0.18 * flash * flash)));

        Some(layer.child(glass).child(credit_line).children(screen_flash).into_any_element())
    }
}

/// When a new window starts with its splash.
pub(super) fn start(show: bool) -> Option<Instant> {
    show.then(Instant::now)
}
