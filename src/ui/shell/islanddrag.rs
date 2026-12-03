//! Dragging in the island, as in egui's sidebar (and its bar of profiles, not redone): profiles, hosts
//! and connections to another place or another group (several at once when picked with ⌘ or ⇧), groups
//! before another one or inside it, tabs to another place. The rows picked with ⌘ / ⇧ also move
//! together through « Move to ».

use gpui::{Context, IntoElement, Render, SharedString, Window, div, prelude::*, px};
use uuid::Uuid;

use super::Shell;
use crate::ui::Look;

/// What is dragged in the island.
#[derive(Clone)]
pub(super) enum IslandDrag {
    /// Profiles, hosts or connections (the first one under the pointer), and the name of that one.
    Items(Vec<Uuid>, String),
    Group(Uuid, String),
    Tab(usize, String),
}

impl IslandDrag {
    pub(super) fn chip(&self, cx: &mut gpui::App) -> gpui::Entity<DragChip> {
        let (label, count) = match self {
            IslandDrag::Items(ids, name) => (name.clone(), ids.len()),
            IslandDrag::Group(_, name) => (name.to_uppercase(), 1),
            IslandDrag::Tab(_, name) => (name.clone(), 1),
        };
        cx.new(|_| DragChip { label: label.into(), count })
    }
}

/// What follows the pointer: the name, and how many rows move.
pub(super) struct DragChip {
    label: SharedString,
    count: usize,
}

impl DragChip {
    pub(super) fn new(label: SharedString, count: usize) -> Self {
        Self { label, count }
    }
}

impl Render for DragChip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let g = cx.global::<Look>().glass.clone();
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(12.))
            .bg(g.pane_focused)
            .border_1()
            .border_color(g.accent)
            .text_size(px(13.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(g.text)
            .child(self.label.clone())
            .when(self.count > 1, |d| {
                d.child(div().min_w(px(18.)).h(px(18.)).px(px(5.)).rounded_full().bg(g.accent).text_color(g.on_accent).text_size(px(11.)).flex().items_center().justify_center().child(self.count.to_string()))
            })
    }
}

/// Where a drop puts what is dragged.
#[derive(Clone, Copy)]
pub(super) enum DropAt {
    /// Before this item, in its group.
    BeforeItem(Option<Uuid>, Uuid),
    /// On a group's title: before it (its top), else inside it.
    GroupTop(Uuid),
    GroupInside(Uuid),
    /// Below the rows: out of groups, at the end.
    End,
    /// Before this tab.
    BeforeTab(usize),
}

impl Shell {
    /// The rows dragged from `id`: those picked with it, in the list's order, else that one.
    pub(super) fn dragged_items(&self, id: Uuid, order: &[Uuid]) -> Vec<Uuid> {
        if !self.selected_items.contains(&id) {
            return vec![id];
        }
        let mut ids: Vec<Uuid> = order.iter().copied().filter(|i| self.selected_items.contains(i)).collect();
        // The one under the pointer first (its name follows the pointer).
        ids.retain(|i| *i != id);
        ids.insert(0, id);
        ids
    }

    /// A click on a row with ⌘ (Ctrl elsewhere) adds it to the rows picked or takes it out; with ⇧, the
    /// rows from the last one picked. True when it was such a click.
    pub(super) fn pick_item(&mut self, id: Uuid, modifiers: gpui::Modifiers, order: &[Uuid]) -> bool {
        let command = if cfg!(target_os = "macos") { modifiers.platform } else { modifiers.control };
        if command {
            if let Some(k) = self.selected_items.iter().position(|i| *i == id) {
                self.selected_items.remove(k);
            } else {
                self.selected_items.push(id);
            }
            return true;
        }
        if modifiers.shift {
            let anchor = self.selected_items.last().and_then(|a| order.iter().position(|i| i == a));
            let here = order.iter().position(|i| *i == id);
            if let (Some(a), Some(h)) = (anchor, here) {
                let (from, to) = (a.min(h), a.max(h));
                for i in &order[from..=to] {
                    if !self.selected_items.contains(i) {
                        self.selected_items.push(*i);
                    }
                }
            } else {
                self.selected_items.push(id);
            }
            return true;
        }
        self.selected_items.clear();
        false
    }

    /// The rows picked moved into `group` (None: out of groups), at its end.
    pub(super) fn move_items(&mut self, ids: Vec<Uuid>, group: Option<Uuid>) {
        self.drop_items(ids, group, None);
    }

    /// What is dragged, dropped there.
    pub(super) fn island_drop(&mut self, drag: &IslandDrag, at: DropAt, cx: &mut Context<Self>) {
        match (drag, at) {
            (IslandDrag::Items(ids, _), DropAt::BeforeItem(group, before)) => self.drop_items(ids.clone(), group, Some(before)),
            (IslandDrag::Items(ids, _), DropAt::GroupTop(g) | DropAt::GroupInside(g)) => self.drop_items(ids.clone(), Some(g), None),
            (IslandDrag::Items(ids, _), DropAt::End) => self.drop_items(ids.clone(), None, None),
            (IslandDrag::Group(id, _), DropAt::GroupTop(g)) => {
                let parent = self.config.groups.iter().find(|x| x.id == g).and_then(|x| x.parent);
                self.drop_group(*id, parent, Some(g));
            }
            (IslandDrag::Group(id, _), DropAt::GroupInside(g)) => self.drop_group(*id, Some(g), None),
            (IslandDrag::Group(id, _), DropAt::End) => self.drop_group(*id, None, None),
            (IslandDrag::Tab(from, _), DropAt::BeforeTab(to)) => self.move_tab(*from, to),
            (IslandDrag::Tab(from, _), DropAt::End) => self.move_tab(*from, self.tabs.len()),
            _ => {}
        }
        cx.notify();
    }

    /// Profiles (hosts, connections) moved into `group` (None: out of groups), before `before` (None:
    /// at its end).
    fn drop_items(&mut self, ids: Vec<Uuid>, group: Option<Uuid>, before: Option<Uuid>) {
        if before.is_some_and(|b| ids.contains(&b)) {
            return;
        }
        for item in &ids {
            self.config.unplace(*item);
        }
        let list = match group.and_then(|g| self.config.groups.iter_mut().find(|x| x.id == g)) {
            Some(g) => {
                g.collapsed = false;
                &mut g.items
            }
            None => &mut self.config.ungrouped,
        };
        let at = before.and_then(|b| list.iter().position(|x| *x == b)).unwrap_or(list.len());
        list.splice(at..at, ids);
        self.selected_items.clear();
    }

    /// A group moved into `parent` (None: the top), before `before` (None: at the end). Never into
    /// itself or one of its own sub-groups.
    fn drop_group(&mut self, id: Uuid, parent: Option<Uuid>, before: Option<Uuid>) {
        if before == Some(id) {
            return;
        }
        let inside_itself = parent.is_some_and(|p| self.config.group_and_subgroups(id).contains(&p));
        let Some(index) = self.config.groups.iter().position(|g| g.id == id).filter(|_| !inside_itself) else { return };
        let mut group = self.config.groups.remove(index);
        group.parent = parent;
        if let Some(p) = parent.and_then(|p| self.config.groups.iter_mut().find(|g| g.id == p)) {
            p.collapsed = false;
        }
        let at = before.and_then(|b| self.config.groups.iter().position(|g| g.id == b)).unwrap_or(self.config.groups.len());
        self.config.groups.insert(at, group);
    }

    /// Tab `from` moved before tab `to` (the end: `tabs.len()`); the tab shown stays shown.
    fn move_tab(&mut self, from: usize, to: usize) {
        // Indexes held elsewhere (a tab being renamed, a question about one) would point elsewhere.
        if from >= self.tabs.len() || from == to || from + 1 == to || self.tab_rename.is_some() || self.confirm.is_some() {
            return;
        }
        let shown = self.active;
        let tab = self.tabs.remove(from);
        let at = if to > from { to - 1 } else { to };
        self.tabs.insert(at, tab);
        // Where the tab shown went.
        self.active = if shown == from {
            at
        } else {
            let mut k = shown;
            if from < k {
                k -= 1;
            }
            if at <= k {
                k += 1;
            }
            k
        };
    }
}

#[cfg(test)]
mod tests {
    /// The index arithmetic of `move_tab`, on plain numbers.
    fn moved(n: usize, from: usize, to: usize, shown: usize) -> (Vec<usize>, usize) {
        let mut tabs: Vec<usize> = (0..n).collect();
        let tab = tabs.remove(from);
        let at = if to > from { to - 1 } else { to };
        tabs.insert(at, tab);
        let active = if shown == from {
            at
        } else {
            let mut k = shown;
            if from < k {
                k -= 1;
            }
            if at <= k {
                k += 1;
            }
            k
        };
        (tabs, active)
    }

    #[test]
    fn moves_tabs_keeping_the_one_shown() {
        // 0 moved before 3: [1, 2, 0, 3]; the tab shown (2) is now at 1.
        assert_eq!(moved(4, 0, 3, 2), (vec![1, 2, 0, 3], 1));
        // 3 moved before 0: [3, 0, 1, 2]; the tab shown (1) is now at 2.
        assert_eq!(moved(4, 3, 0, 1), (vec![3, 0, 1, 2], 2));
        // The tab moved is the one shown.
        assert_eq!(moved(4, 1, 4, 1), (vec![0, 2, 3, 1], 3));
        for (n, from, to, shown) in [(5, 0, 5, 3), (5, 4, 1, 4), (5, 2, 0, 0), (5, 1, 3, 2)] {
            let (tabs, active) = moved(n, from, to, shown);
            assert_eq!(tabs[active], shown);
        }
    }
}
