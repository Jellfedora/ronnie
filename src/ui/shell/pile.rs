//! The Obsidienne theme's stage: how the panes of the tab shown stand (a pile, a gallery, a grid) and how
//! they go from one to the other. At rest, the panes in use are real elements; those behind in the pile,
//! the gallery's, and all of them on their way, are painted (see `slabs`).
//!
//! On their way, the panes that will be real are there already, not seen: they have their new size and
//! take the keys at once.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{Animation, AnimationExt, AnyElement, Context, FontWeight, Hsla, MouseButton, Window, div, prelude::*, px};

use super::slabs::{self, Card, Lean, Pose, Slab, Type};
use super::{CloneShape as _, Shell, obsidian, tidy_path};
use crate::config::Stage;
use crate::pane::{Direction, PaneId};
use crate::ui::colors::Glass;

/// From one place to another; into sight (another tab, back from a page).
const TRAVEL: Duration = Duration::from_millis(750);
const ARRIVE: Duration = Duration::from_millis(480);
/// The light, from a color to another.
const DAWN: Duration = Duration::from_millis(900);

/// What the stage remembers from a frame to the next.
#[derive(Default)]
pub(super) struct Theater {
    /// What stood there at the last frame.
    shown: Option<(Stage, Vec<PaneId>, Option<PaneId>)>,
    poses: Rc<RefCell<HashMap<PaneId, Pose>>>,
    /// The slabs on their way: since when, for how long, from where.
    travel: Option<(Instant, Duration, HashMap<PaneId, Pose>)>,
    lean: Lean,
    /// When the record is to turn a little more.
    spin: Cell<Option<Instant>>,
    /// The light a page asks for (the state of the server picked).
    pub page_light: Option<(super::Page, Hsla)>,
    light: Option<(Hsla, Hsla, Instant)>,
    light_now: Option<Hsla>,
}

impl Theater {
    /// Nothing shown (a page is): the slabs come into sight again when it closes.
    pub fn close(&mut self) {
        self.shown = None;
        self.travel = None;
    }
}

/// The panes from front to back: the one in focus, then the next ones in the layout's order, around.
fn order(leaves: &[PaneId], focused: PaneId) -> Vec<PaneId> {
    let at = leaves.iter().position(|id| *id == focused).unwrap_or(0);
    leaves[at..].iter().chain(&leaves[..at]).copied().collect()
}

/// The pane the arrows go to from the front one: up or right, the one right behind; down or left, the
/// last one.
pub(super) fn neighbor(leaves: &[PaneId], focused: PaneId, dir: Direction) -> Option<PaneId> {
    let order = order(leaves, focused);
    let next = match dir {
        Direction::Up | Direction::Right => order.get(1),
        Direction::Down | Direction::Left => order.last(),
    };
    next.copied().filter(|id| *id != focused)
}

impl Shell {
    pub(super) fn pile_theme(&self) -> bool {
        self.config.settings.theme == crate::theme::OBSIDIAN_THEME
    }

    /// The light: the page's if it asks for one, else the color of the tab shown, or the theme's.
    fn light(&self, g: &Glass) -> Hsla {
        let page = self.theater.page_light.filter(|(page, _)| self.page == Some(*page) && self.settings_page.is_none()).map(|(_, light)| light);
        page.or_else(|| self.tabs.get(self.active).and_then(|t| t.color).map(crate::ui::colors::hsla)).unwrap_or(g.accent)
    }

    /// The accent of the Obsidienne theme: the color of the tab shown, on its way from the last one's.
    pub(super) fn lit(&self, mut g: Glass) -> Glass {
        g.accent = self.theater.light_now.unwrap_or_else(|| self.light(&g));
        g
    }

    /// The record turning: drawn again at its next position (one wait at a time, however often the window
    /// is drawn).
    pub(super) fn spin(&self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.theater.spin.get().is_none_or(|due| due <= now) {
            self.theater.spin.set(Some(now + obsidian::TICK));
            cx.global::<crate::ui::Shared>().waker.request_repaint_after(obsidian::TICK);
        }
    }

    /// The color the light goes to, or has.
    pub(super) fn light_aim(&self, g: &Glass) -> Hsla {
        self.theater.light.map(|(_, to, _)| to).or(self.theater.light_now).unwrap_or(g.accent)
    }

    /// Moves the light on, once a frame. Returns the color it goes to.
    pub(super) fn dawn(&mut self, g: &Glass, window: &Window) -> Hsla {
        let to = self.light(g);
        let now = Instant::now();
        let th = &mut self.theater;
        match th.light_now {
            Some(color) if th.light.is_none_or(|(_, aim, _)| aim != to) && color != to => th.light = Some((color, to, now)),
            None => th.light_now = Some(to),
            _ => {}
        }
        if let Some((from, to, since)) = th.light {
            let k = since.elapsed().as_secs_f32() / DAWN.as_secs_f32();
            if k >= 1. {
                (th.light, th.light_now) = (None, Some(to));
            } else {
                th.light_now = Some(obsidian::mix(from, to, k * k * (3. - 2. * k)));
                window.request_animation_frame();
            }
        }
        to
    }

    /// The tab shown has several panes to stage (the Obsidienne theme's, none enlarged).
    pub(super) fn staged(&self) -> bool {
        self.pile_theme() && self.tabs.get(self.active).is_some_and(|t| t.zoomed.is_none() && t.layout.leaves().len() > 1)
    }

    pub(super) fn piled(&self) -> bool {
        self.staged() && self.config.settings.stage == Stage::Pile
    }

    pub(super) fn in_gallery(&self) -> bool {
        self.staged() && self.config.settings.stage == Stage::Gallery
    }

    pub(super) fn set_stage(&mut self, stage: Stage, window: &mut Window, cx: &mut Context<Self>) {
        self.config.settings.stage = stage;
        self.gallery_hover = None;
        self.share_config(cx);
        self.focus_pane(window, cx);
        cx.notify();
    }

    /// A pane picked in the gallery, or behind in the pile: in front.
    pub(super) fn bring_forward(&mut self, id: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.focused = id;
        }
        let stage = if self.in_gallery() { Stage::Pile } else { self.config.settings.stage };
        self.set_stage(stage, window, cx);
    }

    /// The gallery's keys: the arrows from one slab to the next, Enter (or Escape) to bring it in front.
    pub(super) fn gallery_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        if !self.in_gallery() || self.page.is_some() || k.modifiers.modified() || !self.focus.is_focused(window) {
            return false;
        }
        let Some(tab) = self.tabs.get_mut(self.active) else { return false };
        let leaves = tab.layout.leaves();
        let at = leaves.iter().position(|id| *id == tab.focused).unwrap_or(0);
        let to = match k.key.as_str() {
            "left" => at.checked_sub(1),
            "right" => Some(at + 1),
            "up" => at.checked_sub(4),
            "down" => Some(at + 4),
            "enter" | "escape" => {
                let id = tab.focused;
                self.bring_forward(id, window, cx);
                return true;
            }
            _ => return false,
        };
        if let Some(id) = to.and_then(|i| leaves.get(i)) {
            tab.focused = *id;
            cx.notify();
        }
        true
    }

    /// The header's choice of how the panes stand: pile, gallery, grid.
    pub(super) fn stage_choice(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.staged() || self.page.is_some() {
            return None;
        }
        let t = self.config.settings.language.strings();
        let now = self.config.settings.stage;
        let [pile, gallery, grid] = t.stage_names;
        let items = [
            (Stage::Pile, "layers", pile, t.stage_pile),
            (Stage::Gallery, "gallery", gallery, t.stage_gallery),
            (Stage::Grid, "table", grid, t.stage_grid),
        ];
        Some(
            obsidian::sunk()
                .occlude()
                .h(px(44.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.))
                .p(px(4.))
                .children(items.map(|(stage, glyph, label, tip)| {
                    let on = stage == now;
                    div()
                        .id(label)
                        .relative()
                        .h(px(36.))
                        .px(px(12.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(g.muted)
                        .cursor_pointer()
                        .when(!on, |d| d.hover(|s| s.bg(g.hover).text_color(g.text)))
                        .when(on, |d| obsidian::raise(d, g.accent))
                        .tooltip(super::tree::tooltip(tip))
                        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, window, cx| this.set_stage(stage, window, cx)))
                        .child(crate::ui::icons::icon(glyph, 15., if on { g.accent } else { g.muted }))
                        .child(label)
                }))
                .into_any_element(),
        )
    }

    /// A page, standing as a slab: it comes up into its place.
    pub(super) fn page_slab(&self, g: &Glass, page: AnyElement) -> AnyElement {
        let g = *g;
        let key = format!("page-{:?}-{}", self.page, self.settings_page.is_some());
        // (The servers and an album stand on the background by themselves.)
        let bare = self.settings_page.is_none() && (self.page == Some(super::Page::Servers) || self.page == Some(super::Page::Music) && self.sleeve.on);
        let slab = (!bare).then(|| gpui::canvas(|_, _, _| {}, move |b, _, window, cx| slabs::paint(b, &[slabs::alone(b)], (0., 0.), false, &g, window, cx)).absolute().top_0().left_0().size_full());
        div()
            .relative()
            .size_full()
            .flex()
            .children(slab)
            .child(page)
            .with_animation(gpui::SharedString::from(key), Animation::new(Duration::from_millis(420)).with_easing(obsidian::ease), |d, k| {
                if k < 1. { d.top(px((1. - k) * 34.)).opacity(k) } else { d }
            })
            .into_any_element()
    }

    /// The panes of the tab shown, as they stand.
    pub(super) fn stage(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.tabs[self.active];
        let (front, zoomed) = (tab.focused, tab.zoomed.map(|(z, _)| z));
        let layout = zoomed.map_or_else(|| tab.layout.clone_shape(), crate::pane::Node::Leaf);
        let leaves = layout.leaves();
        let stage = if leaves.len() > 1 { self.config.settings.stage } else { Stage::Grid };
        let order = order(&leaves, front);
        let look = cx.global::<crate::ui::Look>().clone();
        let text = Type {
            text: look.font_size,
            cell: crate::ui::pane::TermPane::cell_size(window, &look),
        };
        // Something else than at the last frame: the slabs leave their places for the new ones.
        let now = Instant::now();
        let shown = (stage, leaves.clone(), (stage == Stage::Pile).then_some(front));
        let th = &mut self.theater;
        if th.shown.as_ref() != Some(&shown) {
            let same = th.shown.as_ref().is_some_and(|(_, before, _)| before.iter().any(|id| leaves.contains(id)));
            let from = if same { th.poses.borrow().clone() } else { HashMap::new() };
            th.travel = Some((now, if same { TRAVEL } else { ARRIVE }, from));
            th.shown = Some(shown);
            th.lean.to = (0., 0.);
        }
        let mut progress = 1.;
        if let Some((since, long, _)) = &th.travel {
            progress = (since.elapsed().as_secs_f32() / long.as_secs_f32()).min(1.);
            if progress >= 1. {
                th.travel = None;
            }
        }
        // The scene leans after the pointer, smoothly (the gallery's only: elsewhere a terminal is in use).
        if th.lean.step(now) {
            window.request_animation_frame();
        }
        let moving = th.travel.is_some();
        if moving {
            window.request_animation_frame();
        }
        let lean = self.theater.lean.now;
        let from = self.theater.travel.as_ref().map(|(_, _, from)| from.clone());

        // Where they were at the last frame, for how much text fits and where they are clicked.
        let bounds = self.panes_bounds.get();
        let room = bounds.map_or((1000., 700.), |b| (f32::from(b.size.width), f32::from(b.size.height)));
        let aims = slabs::poses(stage, &layout, &order, room, text);
        let cards = self.cards(&order, stage, front, moving, &aims, text, cx);

        let mut out = div().relative().size_full().min_w_0().min_h_0();
        if stage == Stage::Gallery {
            out = out.on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                if let Some(b) = this.panes_bounds.get().filter(|b| b.contains(&ev.position)) {
                    let at = |v: gpui::Pixels, from: gpui::Pixels, all: gpui::Pixels| (v - from) / all - 0.5;
                    this.theater.lean.to = (at(ev.position.x, b.origin.x, b.size.width) * 5., -at(ev.position.y, b.origin.y, b.size.height) * 3.);
                    cx.notify();
                }
            }));
        }
        let (painted, light) = (self.panes_bounds.clone(), *g);
        let poses = self.theater.poses.clone();
        let (room_was, shape) = (Cell::new(bounds), layout.clone_shape());
        out = out.child(
            gpui::canvas(
                move |b, _, _| {
                    painted.set(Some(b));
                    b
                },
                move |_, b, window, cx| {
                    // Another size than the one worked with: once more.
                    if room_was.replace(Some(b)) != Some(b) {
                        window.on_next_frame(|window, _| window.refresh());
                    }
                    let aims = slabs::poses(stage, &shape, &order, (f32::from(b.size.width), f32::from(b.size.height)), text);
                    let k = obsidian::ease(progress);
                    let cards: Vec<(Card, Pose)> = cards
                        .into_iter()
                        .filter_map(|c| {
                            let aim = *aims.get(&c.id)?;
                            let start = from.as_ref().map(|all| all.get(&c.id).copied().unwrap_or_else(|| aim.arriving()));
                            Some((c, start.map_or(aim, |s| s.towards(aim, k))))
                        })
                        .collect();
                    *poses.borrow_mut() = cards.iter().map(|(c, p)| (c.id, *p)).collect();
                    slabs::paint(b, &cards, lean, moving, &light, window, cx);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        );
        // The slabs painted, clicked.
        if let Some(b) = bounds.filter(|_| stage != Stage::Grid) {
            let last = aims.len() - 1;
            for (i, id) in self::order(&leaves, front).into_iter().enumerate().rev() {
                if stage == Stage::Pile && i == 0 {
                    continue;
                }
                let mut at = Slab::new(b, aims[&id], (0., 0.)).bounds();
                if stage == Stage::Pile {
                    at.size.height = px(slabs::top_of(i - 1, last + 1) - slabs::top_of(i, last + 1));
                }
                out = out.child(self.handle(id, at, b, cx));
            }
        }
        // The panes in use, over their painted likeness: coming into sight as it settles.
        let real = match stage {
            Stage::Gallery => None,
            Stage::Pile => {
                let card = self.pane_card(front, g, window, cx);
                Some(div().absolute().left_0().right_0().bottom_0().top(px(slabs::top_of(0, leaves.len()))).flex().child(card))
            }
            Stage::Grid => {
                let card = match zoomed {
                    Some(z) => self.pane_card(z, g, window, cx),
                    None => self.grid(g, window, cx),
                };
                Some(div().absolute().top_0().left_0().size_full().flex().child(card))
            }
        };
        let seen = if moving { ((progress - 0.6) / 0.4).clamp(0., 1.) } else { 1. };
        out.children(real.map(|d| d.when(seen < 1., |d| d.opacity(seen)))).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn cards(&self, order: &[PaneId], stage: Stage, front: PaneId, moving: bool, aims: &HashMap<PaneId, Pose>, text: Type, cx: &mut Context<Self>) -> Vec<Card> {
        let tab = &self.tabs[self.active];
        let local = tab.ssh.is_none();
        let theme = cx.global::<crate::ui::Look>().theme.clone();
        order
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                let pane = tab.panes.get(&id).cloned();
                let real = !moving && (stage == Stage::Grid || (stage == Stage::Pile && id == front));
                let behind = stage == Stage::Pile && id != front;
                let mut card = Card {
                    id,
                    title: String::new(),
                    program: None,
                    node: None,
                    url: None,
                    cwd: None,
                    focused: tab.focused == id && stage != Stage::Pile,
                    hovered: self.gallery_hover == Some(id),
                    real,
                    before: stage == Stage::Pile && i + 1 < order.len(),
                    bar_only: behind && !moving,
                    bits: Vec::new(),
                };
                if real {
                    return card;
                }
                let name = tab.names.get(&id).filter(|_| local).cloned();
                card.title = name
                    .or_else(|| pane.as_ref().and_then(|p| p.read(cx).term.title().map(str::to_owned)))
                    .unwrap_or_else(|| "Terminal".to_owned());
                card.program = pane.as_ref().and_then(|p| p.update(cx, |p, _| p.term.live_program().map(str::to_owned)));
                card.node = tab.nodes.get(&id).filter(|_| local).map(|v| format!("⬢ {v}"));
                card.url = pane.as_ref().filter(|_| local).and_then(|p| {
                    p.update(cx, |p, _| {
                        p.term.local_urls().first().map(|u| u.url.trim_start_matches("http://").trim_start_matches("https://").to_owned())
                    })
                });
                card.cwd = pane.as_ref().filter(|_| self.config.settings.show_cwd).and_then(|p| p.read(cx).term.cwd()).map(|p| tidy_path(&p));
                // (What goes behind in the pile keeps the lines it had, for the time it still shows.)
                if let (Some(pane), Some(aim), false) = (&pane, aims.get(&id), card.bar_only) {
                    let (line, advance) = if behind { (text.cell[1], text.cell[0]) } else { (aim.line, aim.advance) };
                    let rows = ((aim.h - super::PANE_HEAD - 2. * aim.pad) / line).max(1.) as usize;
                    let cols = ((aim.w - 2. * aim.pad) / advance).max(1.).ceil() as usize;
                    card.bits = pane.update(cx, |p, cx| {
                        // Its colors, its title and its folder follow the program, though it isn't drawn itself.
                        let mut copy = |text: String| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                        p.term.process_events(&theme, &mut copy);
                        crate::ui::pane::last_rows(&p.term, &theme, rows, cols)
                    });
                }
                card
            })
            .collect()
    }

    /// What takes the pointer over a slab painted: brought in front by a click, its menu by a right click.
    fn handle(&self, id: PaneId, at: gpui::Bounds<gpui::Pixels>, scene: gpui::Bounds<gpui::Pixels>, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(("stand", id as usize))
            .absolute()
            .left(at.origin.x - scene.origin.x)
            .top(at.origin.y - scene.origin.y)
            .w(at.size.width)
            .h(at.size.height)
            .cursor_pointer()
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                if *on {
                    this.gallery_hover = Some(id);
                } else if this.gallery_hover == Some(id) {
                    this.gallery_hover = None;
                }
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, window, cx| this.bring_forward(id, window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    this.open_pane_menu(id, ev.position, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_focused_pane_leads_and_the_arrows_go_around() {
        let leaves = [1, 2, 3, 4];
        assert_eq!(order(&leaves, 3), [3, 4, 1, 2]);
        assert_eq!(neighbor(&leaves, 3, Direction::Up), Some(4));
        assert_eq!(neighbor(&leaves, 3, Direction::Down), Some(2));
        assert_eq!(neighbor(&[7], 7, Direction::Up), None);
    }
}
