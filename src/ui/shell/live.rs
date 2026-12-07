//! The live themes: a painting in the wallpaper's place, things drawn over it each frame, and touches in
//! front of the panes. What they share is here: the clock (about 30 frames a second, 8 when the window
//! isn't the active one), the creature coming now and then by itself or drawn by a fast rhythm on the
//! keys (an approach, then it rises out of the ground in the painting, then it goes back), the window
//! shaking as it comes out, what piles up on the panes while nothing is typed, the storm raised by the
//! machine's load. What each one draws is in its own module (`stranger`).

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyElement, Bounds, Context, Image, Window, canvas, div, fill, img, point, prelude::*, px, size};

use super::{Shell, stranger};
use crate::ui::Look;

/// The live theme worn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Stranger,
}

/// The paintings' size (both are drawn at it), and the creatures' (their width over their height).
const SCENE_W: f32 = 2048.;
const SCENE_H: f32 = 1152.;
const CREATURE_RATIO: f32 = 768. / 1024.;

impl Kind {
    pub(super) fn of(theme: &crate::theme::Theme) -> Option<Self> {
        theme.stranger.then_some(Self::Stranger)
    }

    pub(super) fn scene(self) -> Arc<Image> {
        match self {
            Self::Stranger => stranger::scene(),
        }
    }

    fn creature(self) -> Arc<Image> {
        match self {
            Self::Stranger => stranger::creature(),
        }
    }

    /// Where the creature comes out, in the painting (fractions of it): across, the line of the ground,
    /// and how tall it stands (of the painting's height).
    fn creature_place(self, n: u32) -> (f32, f32, f32) {
        match self {
            Self::Stranger => (0.16 + 0.16 * rand(n, 77), stranger::GROUND, 0.62),
        }
    }
}

/// How many keys in `RHYTHM` seconds draw the creature.
const RHYTHM: f32 = 6.;
const RHYTHM_KEYS: usize = 32;
/// The creature's first coming by itself, after this many seconds.
const FIRST: f32 = 8.;
/// Its approach, its time out, then what it leaves settling.
pub(super) const APPROACH: f32 = 4.;
pub(super) const OUT: f32 = 8.;
pub(super) const SETTLE: f32 = 3.;
const ALL: f32 = APPROACH + OUT + SETTLE;

/// The live theme's state.
#[derive(Default)]
pub(super) struct LiveClock {
    kind: Option<Kind>,
    start: Option<Instant>,
    ticking: bool,
    /// The time of the last frame (seconds on the clock).
    last: f32,
    /// The creature under way: which one, when it started (seconds on the clock).
    creature: Option<(u32, f32)>,
    comings: u32,
    /// When it comes by itself next.
    next: f32,
    /// The times of the keys pressed lately, the last one.
    keys: VecDeque<f32>,
    last_key: f32,
    /// What piled up on the panes (0 to 1), the storm's strength (0 to 1).
    drift: f32,
    storm: f32,
}

impl LiveClock {
    fn now(&self) -> f32 {
        self.start.map_or(0., |s| s.elapsed().as_secs_f32())
    }

    /// The creature under way: which one, how far into its coming (seconds).
    fn coming(&self, t: f32) -> Option<(u32, f32)> {
        self.creature.map(|(n, at)| (n, t - at)).filter(|&(_, q)| (0. ..ALL).contains(&q))
    }

    fn summon(&mut self, t: f32) {
        self.creature = Some((self.comings, t));
        self.comings += 1;
        self.next = t + ALL + 50. + 40. * rand(self.comings, 5);
    }

    /// A key pressed: what piled up on the panes goes, and the rhythm is counted.
    pub(super) fn key(&mut self) {
        if self.start.is_none() {
            return;
        }
        let t = self.now();
        self.last_key = t;
        self.keys.push_back(t);
        while self.keys.front().is_some_and(|&k| t - k > RHYTHM) {
            self.keys.pop_front();
        }
        if self.keys.len() >= RHYTHM_KEYS && self.coming(t).is_none() && self.creature.is_none_or(|(_, at)| t - at > ALL + 10.) {
            self.keys.clear();
            self.summon(t);
        }
    }

    /// The window's shake as the creature comes out (points).
    pub(super) fn shake(&self) -> Option<(f32, f32)> {
        let t = self.now();
        let (_, q) = self.coming(t)?;
        let s = q - APPROACH;
        // Rumbling as it comes, shaking as it breaks out, dying out.
        let k = if s < 0. { smooth(-1.5, 0., s) * 0.35 } else { 1. - smooth(0.3, 2.2, s) };
        if k <= 0. {
            return None;
        }
        let a = 4. * k;
        Some(((t * 47.).sin() * a, (t * 61.).cos() * a * 0.7))
    }

    fn frame(&self, view: View) -> Frame {
        let t = self.now();
        // Only the keys of the last seconds count: the rhythm dies out as soon as the typing stops.
        let recent = self.keys.iter().filter(|&&k| t - k <= RHYTHM).count();
        Frame { t, coming: self.coming(t), storm: self.storm, rush: (recent as f32 / RHYTHM_KEYS as f32).min(1.), view }
    }
}

/// What a frame is drawn from: the time, the creature's coming (which one, how far into it), the storm,
/// how close the keys' rhythm is to drawing the creature (0 to 1), where the painting is.
#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub t: f32,
    pub coming: Option<(u32, f32)>,
    pub storm: f32,
    pub rush: f32,
    pub view: View,
}

impl Frame {
    /// The same, its painting placed for a canvas whose origin is `b`'s.
    fn at(self, b: Bounds<gpui::Pixels>) -> Self {
        Self { view: View { x: self.view.x + f32::from(b.origin.x), y: self.view.y + f32::from(b.origin.y), ..self.view }, ..self }
    }

    /// How far out of the ground the creature is (0 to 1), while it is.
    pub fn rise(&self) -> Option<f32> {
        rise(self.coming?.1)
    }
}

/// Where the painting is drawn: covering the window, a little right of the middle (the figure stays in
/// sight), breathing slowly (a zoom of a few percent).
#[derive(Clone, Copy)]
pub(super) struct View {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl View {
    fn of(w: f32, h: f32, t: f32) -> Self {
        let zoom = 1.03 + 0.025 * (t * 2. * PI / 80.).sin();
        let scale = (w / SCENE_W).max(h / SCENE_H) * zoom;
        let (dw, dh) = (SCENE_W * scale, SCENE_H * scale);
        Self { x: (w - dw) * 0.6, y: (h - dh) / 2., w: dw, h: dh }
    }

    /// A point of the painting (fractions of it) in the window.
    pub fn at(&self, u: f32, v: f32) -> (f32, f32) {
        (self.x + u * self.w, self.y + v * self.h)
    }
}

/// How far out of the ground the creature is (0 to 1), `q` seconds into its coming: out fast, a long
/// moment out, back slower.
fn rise(q: f32) -> Option<f32> {
    let p = (q - APPROACH) / OUT;
    if !(0. ..1.).contains(&p) {
        return None;
    }
    let rise = if p < 0.25 { smooth(0., 0.25, p) } else { 1. - smooth(0.62, 1., p) };
    (rise > 0.).then_some(rise)
}

/// Where the creature comes out, in the window: across, the ground's line.
pub(super) fn creature_at(kind: Kind, n: u32, view: View) -> (f32, f32) {
    let (u, v, _) = kind.creature_place(n);
    view.at(u, v)
}

impl Shell {
    /// The painting and what's drawn over it, in the wallpaper's place, while a live theme is worn.
    pub(super) fn live_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kind = Kind::of(&cx.global::<Look>().theme);
        if kind != self.live.kind {
            self.live = LiveClock { kind, ..Default::default() };
        }
        let kind = kind?;
        if self.live.start.is_none() {
            self.live.start = Some(Instant::now());
            self.live.next = FIRST;
        }
        let t = self.live.now();
        let dt = (t - self.live.last).clamp(0., 0.5);
        self.live.last = t;
        if self.live.coming(t).is_none() && t >= self.live.next {
            self.live.summon(t);
        }
        // It piles up over a few minutes without a key, and goes with the first keys.
        let idle = t - self.live.last_key;
        self.live.drift = if idle < 1.5 { (self.live.drift - dt * 0.9).max(0.) } else if idle > 4. { (self.live.drift + dt / 150.).min(1.) } else { self.live.drift };
        // The storm follows the processor's load, slowly.
        let cpu = cx.global::<super::Shared>().sysmon.snapshot().cpu.back().copied().unwrap_or(0.);
        self.live.storm += (smooth(45., 90., cpu) - self.live.storm) * (dt * 0.6).min(1.);
        if !self.live.ticking {
            self.live.ticking = true;
            let every = Duration::from_millis(if window.is_window_active() { 33 } else { 125 });
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(every).await;
                let _ = this.update(cx, |this, cx| {
                    this.live.ticking = false;
                    cx.notify();
                });
            })
            .detach();
        }
        let vp = window.viewport_size();
        let view = View::of(f32::from(vp.width), f32::from(vp.height), t);
        let frame = self.live.frame(view);
        let mut layer = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .child(img(kind.scene()).absolute().left(px(view.x)).top(px(view.y)).w(px(view.w)).h(px(view.h)).object_fit(gpui::ObjectFit::Fill));
        // The creature, out of the ground: drawn in a frame ending at the ground's line, so its foot
        // stays under it.
        if let Some((n, _)) = frame.coming
            && let Some(rise) = frame.rise()
        {
            let (_, _, tall) = kind.creature_place(n);
            let (x, ground) = creature_at(kind, n, view);
            let tall = view.h * tall;
            let wide = tall * CREATURE_RATIO;
            let sway = (t * 0.9).sin() * view.w * 0.003;
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(x - wide / 2. + sway))
                    .top_0()
                    .w(px(wide))
                    .h(px(ground.max(0.)))
                    .overflow_hidden()
                    .child(img(kind.creature()).absolute().left_0().top(px(ground - rise * tall)).w(px(wide)).h(px(tall)).object_fit(gpui::ObjectFit::Fill)),
            );
        }
        layer = layer.child(
            canvas(|_, _, _| {}, move |b, _, window, _| match kind {
                Kind::Stranger => stranger::paint(b, frame.at(b), window),
            })
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        );
        Some(layer.into_any_element())
    }

    /// What passes in front of everything (it takes no click).
    pub(super) fn live_front(&self, window: &Window) -> Option<AnyElement> {
        let kind = self.live.kind?;
        self.live.start?;
        let vp = window.viewport_size();
        let frame = self.live.frame(View::of(f32::from(vp.width), f32::from(vp.height), self.live.now()));
        Some(
            canvas(|_, _, _| {}, move |b, _, window, _| match kind {
                Kind::Stranger => stranger::front(b, frame.at(b), window),
            })
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    /// What piles up on a pane while nothing is typed.
    pub(super) fn live_drift(&self) -> Option<AnyElement> {
        let kind = self.live.kind?;
        self.live.start?;
        let (drift, t) = (self.live.drift, self.live.now());
        if drift < 0.02 {
            return None;
        }
        Some(match kind {
            Kind::Stranger => stranger::drift(drift, t),
        })
    }
}

// ---------------------------------------------------------------- helpers for the drawing

/// A number in [0, 1) for `i` and `salt`, the same each frame.
pub(super) fn rand(i: u32, salt: u32) -> f32 {
    let mut n = i.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    n ^= n >> 15;
    n = n.wrapping_mul(0x2c1b_3c6d);
    n ^= n >> 12;
    n = n.wrapping_mul(0x297a_2d39);
    n ^= n >> 15;
    (n >> 8) as f32 / (1u32 << 24) as f32
}

pub(super) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let k = ((x - a) / (b - a)).clamp(0., 1.);
    k * k * (3. - 2. * k)
}

/// A round spot: a grain, a mote, a puff, a glow.
pub(super) fn disc(window: &mut Window, x: f32, y: f32, r: f32, color: gpui::Hsla) {
    window.paint_quad(fill(Bounds::new(point(px(x - r), px(y - r)), size(px(r * 2.), px(r * 2.))), color).corner_radii(px(r)));
}
