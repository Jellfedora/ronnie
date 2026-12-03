//! The split layout of a tab (see `crate::pane`) laid out and drawn by egui: the panes' rects, the
//! dividers between them, dragged to resize.

use egui::{CursorIcon, Id, Pos2, Rect, Sense, Ui, Vec2};

use crate::pane::{Axis, DIVIDER_GRAB, Edges, HALF_GRAB, MIN_RATIO, Node, PaneId, Sides};

impl Edges for Rect {
    fn edges(&self) -> Sides {
        Sides {
            left: self.min.x,
            top: self.min.y,
            right: self.max.x,
            bottom: self.max.y,
        }
    }
}

pub(crate) trait Layout {
    fn show(&mut self, ui: &Ui, rect: Rect, id: Id, line: egui::Stroke, out: &mut Vec<(PaneId, Rect)>);
}

impl Layout for Node {
    /// Lays out the tree in `rect`, handling divider drags. Returns each pane's rect.
    fn show(&mut self, ui: &Ui, rect: Rect, id: Id, line: egui::Stroke, out: &mut Vec<(PaneId, Rect)>) {
        match self {
            Node::Leaf(pane) => out.push((*pane, rect)),
            Node::Split { axis, ratio, a, b } => {
                let (total, start) = match axis {
                    Axis::Horizontal => (rect.width(), rect.min.x),
                    Axis::Vertical => (rect.height(), rect.min.y),
                };
                let at = start + total * *ratio;
                let (ra, rb, divider) = match axis {
                    Axis::Horizontal => (
                        Rect::from_min_max(rect.min, Pos2::new(at - HALF_GRAB, rect.max.y)),
                        Rect::from_min_max(Pos2::new(at + 1.0 + HALF_GRAB, rect.min.y), rect.max),
                        Rect::from_center_size(Pos2::new(at + 0.5, rect.center().y), Vec2::new(DIVIDER_GRAB + 1.0, rect.height())),
                    ),
                    Axis::Vertical => (
                        Rect::from_min_max(rect.min, Pos2::new(rect.max.x, at - HALF_GRAB)),
                        Rect::from_min_max(Pos2::new(rect.min.x, at + 1.0 + HALF_GRAB), rect.max),
                        Rect::from_center_size(Pos2::new(rect.center().x, at + 0.5), Vec2::new(rect.width(), DIVIDER_GRAB + 1.0)),
                    ),
                };

                a.show(ui, ra, id.with("a"), line, out);
                b.show(ui, rb, id.with("b"), line, out);

                let resp = ui.interact(divider, id.with("divider"), Sense::drag());
                let cursor = match axis {
                    Axis::Horizontal => CursorIcon::ResizeHorizontal,
                    Axis::Vertical => CursorIcon::ResizeVertical,
                };
                if resp.hovered() || resp.dragged() {
                    ui.ctx().set_cursor_icon(cursor);
                }
                if resp.dragged() {
                    if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                        let pos = if *axis == Axis::Horizontal { p.x } else { p.y };
                        *ratio = ((pos - start) / total).clamp(MIN_RATIO, 1.0 - MIN_RATIO);
                    }
                }
                let painter = ui.painter();
                match axis {
                    Axis::Horizontal => painter.vline(at + 0.5, rect.y_range(), line),
                    Axis::Vertical => painter.hline(rect.x_range(), at + 0.5, line),
                };
            }
        }
    }
}
