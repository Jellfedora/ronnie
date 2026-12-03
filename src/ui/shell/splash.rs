//! The startup screen, in the Verre style: the wallpaper's colors light up, a pane of frosted glass
//! slides into the middle, « Ronnie » is engraved on it letter by letter and a reflection runs across;
//! then the glass fades onto the interface. A click or a key skips it. (Settings › Démarrage.)

use std::time::Instant;

use gpui::{AnyElement, BoxShadow, Context, FontWeight, Window, div, linear_color_stop, linear_gradient, point, prelude::*, px};

use super::{Shell, blob, glass_panel, with_alpha_hsla};
use crate::ui::Look;

/// When the glass starts fading out, and when it's gone (seconds).
const EXIT: f32 = 2.0;
const END: f32 = 2.5;

/// 0 → 1 between `from` and `to`, eased.
fn ramp(t: f32, from: f32, to: f32) -> f32 {
    let k = ((t - from) / (to - from)).clamp(0., 1.);
    1. - (1. - k).powi(3)
}

impl Shell {
    /// Whether the splash still shows (and asks for the next frame).
    pub(super) fn splash_running(&mut self) -> bool {
        if self.splash.is_some_and(|at| at.elapsed().as_secs_f32() >= END) {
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
        let t = self.splash?.elapsed().as_secs_f32();
        window.request_animation_frame();
        let look = cx.global::<Look>().clone();
        let g = look.glass.clone();
        let strings = self.config.settings.language.strings();
        let vp = window.viewport_size();
        let (w, h) = (f32::from(vp.width), f32::from(vp.height));

        let out = ramp(t, EXIT, END);
        let lit = ramp(t, 0., 0.6);
        let plate = ramp(t, 0.2, 0.75);
        let shine = ((t - 1.15) / 0.5).clamp(0., 1.);
        let credit = ramp(t, 1.25, 1.7);

        let mut layer = div().id("splash").absolute().top_0().left_0().size_full().bg(g.base).opacity(1. - out).cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
            this.skip_splash(cx);
        }));
        for s in crate::ui::colors::wallpaper(&look.wallpaper, g.dark) {
            layer = layer.child(blob(w * s.x, h * s.y, s.radius, s.color, s.alpha * lit));
        }

        // The name, engraved letter by letter.
        let letters = "Ronnie".chars().enumerate().map(|(i, c)| {
            let k = ramp(t, 0.6 + i as f32 * 0.07, 0.95 + i as f32 * 0.07);
            div().opacity(k).mt(px((1. - k) * 14.)).text_color(g.text).child(c.to_string())
        });
        // The reflection: a band of light crossing the glass once.
        // Inside the glass all along (its corners are round), brightest halfway.
        let band_x = 0.04 + shine * 0.66;
        let band = (shine > 0. && shine < 1.).then(|| {
            let white = gpui::hsla(0., 0., 1., 0.2 * (shine * std::f32::consts::PI).sin());
            let clear = gpui::hsla(0., 0., 1., 0.);
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(gpui::relative(band_x))
                .w(px(140.))
                .flex()
                .child(div().flex_1().bg(linear_gradient(90., linear_color_stop(clear, 0.), linear_color_stop(white, 1.))))
                .child(div().flex_1().bg(linear_gradient(90., linear_color_stop(white, 0.), linear_color_stop(clear, 1.))))
        });
        let glass = glass_panel(&g)
            .relative()
            .overflow_hidden()
            .w(px(460.))
            .h(px(220.))
            .rounded(px(32.))
            .bg(with_alpha_hsla(g.panel, 0.55))
            .border_color(with_alpha_hsla(g.text, 0.18))
            .shadow(vec![BoxShadow { color: gpui::hsla(0., 0., 0., 0.4 * plate), offset: point(px(0.), px(30.)), blur_radius: px(80.), spread_radius: px(0.) }])
            .opacity(plate)
            .mt(px((1. - plate) * 40. - out * 30.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .child(div().flex().items_end().h(px(110.)).font_family("Metal Mania").text_size(px(88.)).children(letters))
            .child(div().opacity(credit).font_family(crate::ui::pane::MONO).text_size(px(13.)).text_color(g.muted).child(format!("v{}", crate::update::VERSION)))
            // Light from above, on the glass.
            .child(div().absolute().top_0().left_0().right_0().h(px(110.)).rounded_t(px(32.)).bg(linear_gradient(180., linear_color_stop(gpui::hsla(0., 0., 1., 0.10), 0.), linear_color_stop(gpui::hsla(0., 0., 1., 0.), 1.))))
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

        Some(layer.child(div().absolute().top_0().left_0().size_full().flex().items_center().justify_center().child(glass)).child(credit_line).into_any_element())
    }
}

/// When a new window starts with its splash.
pub(super) fn start(show: bool) -> Option<Instant> {
    show.then(Instant::now)
}
