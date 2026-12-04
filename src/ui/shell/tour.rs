//! The tour of the main features: shown at the first launch (after the startup screen), once more when
//! it is redone (`VERSION`), and again from the settings. Each step lights up its part of a small
//! drawing of the window: the left column, the header with its dock, two panes. As egui's (app/tour.rs),
//! drawn for the glass interface, with its own steps (`Strings::tour_glass`).

use std::time::Instant;

use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, Hsla, KeyDownEvent, MouseButton, Window, div,
    prelude::*, px,
};

use super::{Shell, blob, glass_panel, with_alpha_hsla};
use crate::ui::Look;
use crate::ui::colors::{self, Glass};

/// Raised when the tour is redone with new steps: those who saw the previous one see it once more.
/// 3: the glass interface (egui's tour was 2).
pub(super) const VERSION: u32 = 3;

/// What a step shows on the drawing of the window.
#[derive(Clone, Copy, PartialEq)]
enum Spot {
    Welcome,
    Island,
    Dock,
    Split,
    Bar,
    Remote,
    Db,
    Claude,
    Leisure,
    Settings,
}

/// One a step, in the order of `Strings::tour_glass`.
const SPOTS: [Spot; 10] = [
    Spot::Welcome,
    Spot::Island,
    Spot::Dock,
    Spot::Split,
    Spot::Bar,
    Spot::Remote,
    Spot::Db,
    Spot::Claude,
    Spot::Leisure,
    Spot::Settings,
];

/// The drawing's size.
const W: f32 = 460.0;
const H: f32 = 214.0;

/// The tour under way: its step, when that step began (for its animation), whether it opened at
/// launch (the questions asked at launch come after it; it can't be skipped then), whether it is shown
/// to someone who knew the egui Ronnie (its first step then says Ronnie got a new look).
pub(super) struct Tour {
    step: usize,
    since: Instant,
    at_launch: bool,
    renewed: bool,
}

/// A part of the drawing, lit or dimmed by the step.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Island,
    Segment(usize),
    Header,
    DockItem(usize),
    Gear,
    Pane(usize),
    BarTools(usize),
    Claude,
    Music,
}

fn lit(spot: Spot, part: Part) -> bool {
    match spot {
        Spot::Welcome => true,
        Spot::Island => matches!(part, Part::Island | Part::Segment(_)),
        Spot::Dock => matches!(part, Part::DockItem(_)),
        Spot::Split => matches!(part, Part::Pane(_) | Part::BarTools(_) | Part::Claude),
        Spot::Bar => matches!(part, Part::BarTools(_)),
        Spot::Remote => matches!(part, Part::Segment(1) | Part::Pane(1) | Part::BarTools(1)),
        Spot::Db => matches!(part, Part::Segment(2) | Part::Pane(1) | Part::BarTools(1)),
        Spot::Claude => part == Part::Claude,
        Spot::Leisure => matches!(part, Part::DockItem(3) | Part::DockItem(5) | Part::Music),
        Spot::Settings => part == Part::Gear,
    }
}

/// Where the parts are.
const ISLAND: (f32, f32, f32) = (8.0, 8.0, 118.0);
const HEADER: (f32, f32, f32, f32) = (134.0, 8.0, 318.0, 20.0);
const PANES_Y: f32 = 34.0;
const PANE_H: f32 = 172.0;
const PANES_X: [f32; 2] = [134.0, 295.0];
const PANE_W: f32 = 157.0;
const DOCK_X: f32 = HEADER.0 + 108.0;
const GEAR_X: f32 = HEADER.0 + HEADER.2 - 18.0;

fn segment_rect(k: usize) -> (f32, f32, f32, f32) {
    (
        ISLAND.0 + 6.0 + k as f32 * 36.0,
        ISLAND.1 + 26.0,
        34.0,
        12.0,
    )
}

fn dock_item(k: usize) -> (f32, f32, f32, f32) {
    (DOCK_X + k as f32 * 15.0, HEADER.1 + 4.0, 12.0, 12.0)
}

fn bar_tools(k: usize) -> (f32, f32, f32, f32) {
    (PANES_X[k] + PANE_W - 64.0, PANES_Y + 3.0, 60.0, 11.0)
}

const CLAUDE: (f32, f32, f32, f32) = (PANES_X[0] + 46.0, PANES_Y + 4.0, 36.0, 9.0);

fn island_h(spot: Spot) -> f32 {
    if spot == Spot::Leisure { 160.0 } else { 198.0 }
}

fn music_rect() -> (f32, f32, f32, f32) {
    (ISLAND.0, ISLAND.1 + 166.0, ISLAND.2, 32.0)
}

/// The parts framed by the step.
fn zones(spot: Spot) -> Vec<(f32, f32, f32, f32)> {
    let pane = |k: usize| (PANES_X[k], PANES_Y, PANE_W, PANE_H);
    match spot {
        Spot::Welcome => Vec::new(),
        Spot::Island => vec![(ISLAND.0, ISLAND.1, ISLAND.2, island_h(spot))],
        Spot::Dock => vec![(DOCK_X - 3.0, HEADER.1 + 1.0, 6.0 * 15.0 + 3.0, 18.0)],
        Spot::Split => vec![pane(0), pane(1)],
        Spot::Bar => vec![bar_tools(0), bar_tools(1)],
        Spot::Remote => vec![segment_rect(1), pane(1)],
        Spot::Db => vec![segment_rect(2), pane(1)],
        Spot::Claude => vec![CLAUDE],
        Spot::Leisure => vec![dock_item(3), dock_item(5), music_rect()],
        Spot::Settings => vec![(GEAR_X - 2.0, HEADER.1 + 2.0, 16.0, 16.0)],
    }
}

fn at((x, y, w, h): (f32, f32, f32, f32)) -> Div {
    div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h))
}

/// A short bar standing for a line of text.
fn bar(x: f32, y: f32, w: f32, color: Hsla) -> Div {
    at((x, y, w, 4.0)).rounded(px(2.)).bg(color)
}

impl Shell {
    /// At launch: the tour when not seen yet (then the questions asked at launch).
    pub(super) fn tour_at_launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let seen = self.config.settings.tour_version;
        if seen < VERSION && !cx.global::<super::Shared>().read_only {
            self.tour = Some(Tour {
                step: 0,
                since: Instant::now(),
                at_launch: true,
                // egui's tour seen (1 or 2): the first launch of the v3.
                renewed: seen > 0,
            });
            window.focus(&self.focus);
        } else {
            self.ask_backup_at_launch(window, cx);
        }
    }

    /// Development: the tour open at a step (RONNIE_GPUI_TOUR=n).
    pub(super) fn tour_dev(&mut self, step: usize) {
        self.tour = Some(Tour {
            step,
            since: Instant::now(),
            at_launch: false,
            renewed: std::env::var_os("RONNIE_GPUI_TOUR_RENEWED").is_some(),
        });
    }

    /// From the settings: they make way for it.
    pub(super) fn start_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_page = None;
        self.tour = Some(Tour {
            step: 0,
            since: Instant::now(),
            at_launch: false,
            renewed: false,
        });
        window.focus(&self.focus);
        cx.notify();
    }

    fn tour_go(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let steps = self
            .config
            .settings
            .language
            .strings()
            .tour_glass
            .len()
            .min(SPOTS.len());
        let Some(tour) = self.tour.as_mut() else {
            return;
        };
        if forward && tour.step + 1 >= steps {
            self.end_tour(window, cx);
            return;
        }
        if !forward && tour.step == 0 {
            return;
        }
        tour.step = if forward {
            tour.step + 1
        } else {
            tour.step - 1
        };
        tour.since = Instant::now();
        cx.notify();
    }

    fn end_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tour) = self.tour.take() else { return };
        if self.config.settings.tour_version < VERSION {
            self.config.settings.tour_version = VERSION;
        }
        self.focus_pane(window, cx);
        if tour.at_launch {
            self.ask_backup_at_launch(window, cx);
        }
        cx.notify();
    }

    /// The tour shown: ← and → (or Enter) go through it, Escape skips it (not at launch: it must be
    /// gone through then), nothing else goes through.
    pub(super) fn tour_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tour.is_none() {
            return false;
        }
        match ev.keystroke.key.as_str() {
            "left" => self.tour_go(false, window, cx),
            "right" | "enter" => self.tour_go(true, window, cx),
            "escape" if !self.tour.as_ref().is_some_and(|t| t.at_launch) => {
                self.end_tour(window, cx)
            }
            _ => {}
        }
        true
    }

    pub(super) fn tour_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tour = self.tour.as_ref()?;
        window.request_animation_frame();
        let look = cx.global::<Look>().clone();
        let g = look.glass;
        let t = self.config.settings.language.strings();
        let steps = t.tour_glass.len().min(SPOTS.len());
        let step = tour.step.min(steps.saturating_sub(1));
        let age = tour.since.elapsed().as_secs_f32();
        let (title, body) = if step == 0 && tour.renewed {
            t.tour_renewed
        } else {
            t.tour_glass[step]
        };
        let skippable = !tour.at_launch;
        let last = step + 1 >= steps;
        let button = |id: &'static str, label: &'static str, primary: bool| {
            let b = div()
                .id(id)
                .h(px(32.))
                .px(px(18.))
                .rounded_full()
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label);
            if primary {
                b.bg(g.accent)
                    .text_color(g.on_accent)
                    .hover(|s| s.opacity(0.9))
            } else {
                b.text_color(g.muted)
                    .hover(|s| s.bg(g.hover).text_color(g.text))
            }
        };
        let dots = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .children((0..steps).map(|k| {
                let size = if k == step { 8. } else { 6. };
                div()
                    .size(px(size))
                    .rounded_full()
                    .bg(if k == step { g.accent } else { g.hover })
            }));
        let card = glass_panel(&g)
            .bg(with_alpha_hsla(g.panel, g.panel.a.max(0.92)))
            .w(px(W + 44.))
            .p(px(22.))
            .rounded(px(22.))
            .flex()
            .flex_col()
            .child(scene(&g, &look.wallpaper, SPOTS[step], age, t.ronnie_motto))
            .child(
                div()
                    .pt(px(16.))
                    .text_size(px(11.5))
                    .text_color(g.muted)
                    .child(format!("{}  /  {steps}", step + 1)),
            )
            .child(
                div()
                    .pt(px(2.))
                    .text_size(px(19.))
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            // The same height for every step, so the buttons stay put.
            .child(
                div()
                    .pt(px(6.))
                    .min_h(px(74.))
                    .text_size(px(13.5))
                    .text_color(g.muted)
                    .child(body),
            )
            .child(
                div()
                    .pt(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(dots)
                    .child(div().flex_1())
                    .when(!last && skippable, |d| {
                        d.child(
                            button("tour-skip", t.tour_skip, false).on_click(cx.listener(
                                |this, _: &ClickEvent, window, cx| this.end_tour(window, cx),
                            )),
                        )
                    })
                    .when(step > 0, |d| {
                        d.child(
                            button("tour-back", t.tour_back, false).on_click(cx.listener(
                                |this, _: &ClickEvent, window, cx| this.tour_go(false, window, cx),
                            )),
                        )
                    })
                    .child(
                        button(
                            "tour-next",
                            if last { t.tour_done } else { t.tour_next },
                            true,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.tour_go(true, window, cx),
                        )),
                    ),
            );
        Some(
            div()
                .id("tour")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .bg(gpui::hsla(0., 0., 0., 0.6))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(card)
                .into_any_element(),
        )
    }
}

/// The drawing of the window, the step's part lit up (the rest dimmed, that part framed).
fn scene(g: &Glass, wallpaper: &str, spot: Spot, age: f32, motto: &'static str) -> AnyElement {
    let appear = (age / 0.35).min(1.0);
    let pulse = 0.55 + 0.45 * (age * 3.0).sin().abs();
    let dim = |part: Part| {
        if lit(spot, part) {
            1.0
        } else {
            1.0 - 0.72 * appear
        }
    };
    let line = with_alpha_hsla(g.text, 0.45);
    let ok = colors::success();
    let warn = gpui::hsla(0.11, 0.85, 0.6, 1.0);
    let bad = colors::danger();
    let mut out = div()
        .relative()
        .w(px(W))
        .h(px(H))
        .flex_none()
        .rounded(px(12.))
        .overflow_hidden()
        .bg(g.base)
        .border_1()
        .border_color(g.edge);
    for s in colors::wallpaper(wallpaper, g.dark) {
        out = out.child(blob(W * s.x, H * s.y, s.radius * 0.35, s.color, s.alpha));
    }

    // The left column: the name, Local / SSH / DB, the list, the tabs.
    let ih = island_h(spot);
    let (ix, iy, iw) = ISLAND;
    let mut island = at((ix, iy, iw, ih))
        .bg(g.panel)
        .border_1()
        .border_color(g.edge)
        .rounded(px(12.))
        .opacity(dim(Part::Island));
    island = island.child(
        div()
            .absolute()
            .top(px(4.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .font_family("Metal Mania")
            .text_size(px(12.))
            .text_color(g.text)
            .child("Ronnie"),
    );
    for (k, w) in [0.7, 0.5, 0.62, 0.45].into_iter().enumerate() {
        let y = 46.0 + k as f32 * 15.0;
        island = island
            .child(
                at((8.0, y - 3.0, 8.0, 8.0))
                    .rounded(px(3.))
                    .bg(with_alpha_hsla(g.accent, 0.35)),
            )
            .child(bar(20.0, y - 1.0, (iw - 30.0) * w, line));
    }
    island = island.child(bar(8.0, 112.0, 30.0, with_alpha_hsla(g.muted, 0.7)));
    for k in 0..2 {
        let y = 122.0 + k as f32 * 22.0;
        island = island.child(
            at((6.0, y, iw - 14.0, 18.0))
                .rounded(px(6.))
                .when(k == 0, |d| d.bg(g.picked).border_1().border_color(g.edge))
                .child(at((5.0, 7.0, 4.0, 4.0)).rounded_full().bg(if k == 0 {
                    g.accent
                } else {
                    g.muted
                }))
                .child(bar(14.0, 7.0, 46.0 - k as f32 * 10.0, line)),
        );
    }
    out = out.child(island);
    let picked = match spot {
        Spot::Island => (age / 0.9) as usize % 3,
        Spot::Remote => 1,
        Spot::Db => 2,
        _ => 0,
    };
    for k in 0..3 {
        let on = k == picked;
        out = out.child(
            at(segment_rect(k))
                .rounded_full()
                .opacity(dim(Part::Segment(k)))
                .when(on, |d| d.bg(g.accent))
                .when(!on, |d| d.bg(g.hover))
                .child(at((9.0, 4.0, 16.0, 4.0)).rounded(px(2.)).bg(if on {
                    g.on_accent
                } else {
                    g.muted
                })),
        );
    }
    if spot == Spot::Leisure {
        // The music playing, in its block under the column.
        let k = (age * 0.25) % 1.0;
        out = out.child(
            at(music_rect())
                .bg(g.panel)
                .border_1()
                .border_color(g.edge)
                .rounded(px(10.))
                .opacity(dim(Part::Music))
                .child(
                    at((6.0, 6.0, 14.0, 14.0))
                        .rounded(px(3.))
                        .bg(with_alpha_hsla(g.accent, 0.6)),
                )
                .child(bar(25.0, 8.0, 50.0, line))
                .child(bar(25.0, 15.0, 34.0, with_alpha_hsla(g.muted, 0.6)))
                .child(
                    at((6.0, 25.0, iw - 14.0, 2.0))
                        .rounded(px(1.))
                        .bg(g.hover)
                        .child(
                            div()
                                .h_full()
                                .rounded(px(1.))
                                .bg(g.accent)
                                .w(gpui::relative(k)),
                        ),
                ),
        );
    }

    // The header: the title, the dock, the search, the machine's load, the bell and the settings.
    let (hx, hy, hw, hh) = HEADER;
    out = out.child(
        at((hx, hy, hw, hh))
            .rounded_full()
            .bg(g.panel)
            .border_1()
            .border_color(g.edge)
            .opacity(dim(Part::Header))
            .child(bar(10.0, 8.0, 52.0, line))
            .child(at((210.0, 4.0, 40.0, 12.0)).rounded_full().bg(g.hover))
            .child(bar(256.0, 8.0, 10.0, ok))
            .child(bar(270.0, 8.0, 10.0, warn))
            .child(
                at((285.0, 5.0, 10.0, 10.0))
                    .rounded_full()
                    .border_1()
                    .border_color(g.muted),
            ),
    );
    let shown = (age / 0.6) as usize % 6;
    for k in 0..6 {
        let on = if spot == Spot::Dock {
            k == shown
        } else {
            k == 0 || (spot == Spot::Leisure && k == 5)
        };
        out = out.child(
            at(dock_item(k))
                .rounded_full()
                .opacity(dim(Part::DockItem(k)))
                .bg(if on { g.accent } else { g.hover })
                .child(at((4.0, 4.0, 4.0, 4.0)).rounded_full().bg(if on {
                    g.on_accent
                } else {
                    g.muted
                })),
        );
    }
    out = out.child(
        at((GEAR_X, hy + 4.0, 12.0, 12.0))
            .rounded_full()
            .opacity(dim(Part::Gear))
            .bg(if spot == Spot::Settings {
                g.accent
            } else {
                g.hover
            })
            .child(
                at((3.0, 3.0, 6.0, 6.0))
                    .rounded_full()
                    .border_1()
                    .border_color(if spot == Spot::Settings {
                        g.on_accent
                    } else {
                        g.muted
                    }),
            ),
    );

    // Two panes, each with its bar and a few lines: a local one where Claude runs, a server with its
    // health (its files, or a table of its database, when the step speaks of them).
    let colors_of = [g.accent, g.text, ok, g.muted, g.text, warn, bad, g.text];
    for k in 0..2 {
        let x = PANES_X[k];
        let mut pane = at((x, PANES_Y, PANE_W, PANE_H))
            .rounded(px(10.))
            .bg(if k == 0 { g.pane_focused } else { g.pane })
            .border_1()
            .border_color(g.edge)
            .opacity(dim(Part::Pane(k)));
        pane = pane
            .child(
                at((0.0, 0.0, PANE_W, 17.0))
                    .border_b_1()
                    .border_color(g.edge),
            )
            .child(bar(8.0, 7.0, 30.0, if k == 0 { g.accent } else { g.muted }));
        let body_y = 26.0;
        match (k, spot) {
            (1, Spot::Remote) => {
                for (n, w) in [0.4, 0.55, 0.3, 0.5, 0.45, 0.35, 0.6]
                    .into_iter()
                    .enumerate()
                {
                    let y = body_y + n as f32 * 17.0;
                    let icon = at((10.0, y - 2.0, 8.0, 8.0)).rounded(px(2.));
                    pane = pane
                        .child(if n < 3 {
                            icon.bg(with_alpha_hsla(g.accent, 0.8))
                        } else {
                            icon.border_1().border_color(g.muted)
                        })
                        .child(bar(24.0, y, (PANE_W - 40.0) * w, line));
                }
                let k = (age * 0.35) % 1.0;
                pane = pane.child(
                    at((10.0, PANE_H - 14.0, PANE_W - 20.0, 4.0))
                        .rounded(px(2.))
                        .bg(g.hover)
                        .child(
                            div()
                                .h_full()
                                .rounded(px(2.))
                                .bg(g.accent)
                                .w(gpui::relative(k)),
                        ),
                );
            }
            (1, Spot::Db) => {
                let col_w = (PANE_W - 20.0) / 3.0;
                for row in 0..8 {
                    let y = body_y - 4.0 + row as f32 * 16.0;
                    if row == 0 {
                        pane = pane.child(
                            at((10.0, y, PANE_W - 20.0, 16.0))
                                .rounded(px(3.))
                                .bg(g.hover),
                        );
                    }
                    for col in 0..3 {
                        let w = [0.6, 0.8, 0.45, 0.7, 0.5][(row + col * 2) % 5] * (col_w - 10.0);
                        let color = if row == 0 {
                            g.accent
                        } else if col == 0 {
                            warn
                        } else {
                            line
                        };
                        pane = pane.child(bar(15.0 + col as f32 * col_w, y + 6.0, w, color));
                    }
                    pane = pane.child(at((10.0, y + 16.0, PANE_W - 20.0, 1.0)).bg(g.edge));
                }
            }
            _ => {
                for n in 0..11 {
                    let w =
                        [0.7, 0.45, 0.6, 0.35, 0.55, 0.4, 0.5][(n + k * 3) % 7] * (PANE_W - 20.0);
                    pane = pane.child(bar(
                        10.0,
                        body_y + n as f32 * 13.0,
                        w,
                        with_alpha_hsla(colors_of[(n + k) % colors_of.len()], 0.75),
                    ));
                }
            }
        }
        out = out.child(pane);
        // On the right of the bar: the folder, git's branch, the ports, the buttons; the server's health.
        let (bx, by, bw, bh) = bar_tools(k);
        let mut tools = at((bx, by, bw, bh))
            .opacity(dim(Part::BarTools(k)))
            .child(at((0.0, 3.0, 5.0, 5.0)).rounded_full().bg(ok))
            .child(bar(8.0, 3.5, 14.0, line));
        for i in 0..3 {
            tools = tools.child(
                at((bw - 6.0 - i as f32 * 9.0, 3.5, 4.0, 4.0))
                    .rounded_full()
                    .bg(g.muted),
            );
        }
        if k == 1 {
            for (i, (fill, color)) in [
                (0.35 + 0.25 * (age * 1.7).sin().abs(), ok),
                (0.6, ok),
                (0.84, warn),
            ]
            .into_iter()
            .enumerate()
            {
                tools = tools.child(
                    at((-40.0 + i as f32 * 13.0, 3.5, 10.0, 3.0))
                        .rounded(px(1.5))
                        .bg(g.hover)
                        .child(
                            div()
                                .h_full()
                                .rounded(px(1.5))
                                .bg(color)
                                .w(gpui::relative(fill)),
                        ),
                );
            }
        }
        out = out.child(tools);
    }
    // Claude's usage, in the local pane's bar.
    out = out.child(
        at(CLAUDE)
            .rounded(px(3.))
            .border_1()
            .border_color(g.accent)
            .opacity(dim(Part::Claude))
            .child(
                at((4.0, 2.5, 26.0, 3.0))
                    .rounded(px(1.5))
                    .bg(with_alpha_hsla(g.accent, 0.7)),
            ),
    );

    match spot {
        Spot::Welcome => {
            // The name over the window.
            let size = 34.0 + 6.0 * (1.0 - appear);
            out = out.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(gpui::hsla(0., 0., 0., 0.55))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .font_family("Metal Mania")
                            .text_size(px(size))
                            .text_color(with_alpha_hsla(g.accent, appear))
                            .child("Ronnie"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(with_alpha_hsla(g.muted, appear * pulse))
                            .child(motto),
                    ),
            );
        }
        _ => {
            for (x, y, w, h) in zones(spot) {
                for (k, alpha) in [0.9, 0.35, 0.15].into_iter().enumerate() {
                    let e = k as f32 * 1.5;
                    out = out.child(
                        at((x - e, y - e, w + e * 2.0, h + e * 2.0))
                            .rounded(px(6.0 + e))
                            .border_1()
                            .border_color(with_alpha_hsla(g.accent, alpha * pulse * appear))
                            .when(k == 0, |d| d.bg(with_alpha_hsla(g.accent, 0.08 * appear))),
                    );
                }
            }
            if spot == Spot::Split {
                // A pane's bar dragged elsewhere: from the left pane to the right one.
                let k = (age * 0.8) % 1.0;
                let from = PANES_X[0] + PANE_W / 2.0;
                let to = PANES_X[1] + PANE_W / 2.0;
                let y = PANES_Y + 40.0;
                out = out
                    .child(
                        at((from, y, (to - from) * k, 2.0))
                            .rounded(px(1.))
                            .bg(g.accent),
                    )
                    .child(
                        at((from + (to - from) * k - 4.0, y - 3.0, 8.0, 8.0))
                            .rounded_full()
                            .bg(g.accent),
                    );
            }
        }
    }
    out.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spot_for_each_step() {
        for lang in crate::i18n::Lang::ALL {
            assert_eq!(lang.strings().tour_glass.len(), SPOTS.len());
        }
    }
}
