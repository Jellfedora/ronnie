//! A tab moved to a new window, its terminals going on; a profile, a server or a database opened in a
//! new window (its tab moved there when open here). As egui's (app/mod.rs's tab_to_new_window,
//! item_to_new_window).
//!
//! The tab's terminals are the same entities, shown by the other window. What is bound to this
//! window (the files open, git, the file manager, the database view) is opened again over there: the
//! files from disk (a file changed and not saved keeps the tab here), the rest when shown.

use std::path::PathBuf;

use gpui::{Context, Window};
use uuid::Uuid;

use super::{Shared, Shell, Tab};
use crate::config;

/// What the next window opened takes (see `Shared::moving`).
pub(super) enum Moving {
    Tab(Box<Tab>, Vec<PathBuf>),
    Item(Uuid),
}

impl Shell {
    pub(super) fn tab_to_new_window(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if tab.docs.iter().any(|d| d.dirty) {
            self.errors.push(
                self.config
                    .settings
                    .language
                    .strings()
                    .new_window_unsaved
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        let mut tab = self.tabs.remove(index);
        let docs = tab
            .docs
            .drain(..)
            .filter(|d| !d.remote)
            .map(|d| d.path)
            .collect();
        tab.doc = None;
        tab.git = None;
        tab.show_diff = false;
        tab.files = None;
        tab.db_page = None;
        tab.show_files = tab.db.is_some();
        self.rename = None;
        self.open_moving(Moving::Tab(Box::new(tab), docs), cx);
        // This window keeps a tab.
        if self.tabs.is_empty() {
            self.new_tab_in(None, cx);
        }
        let next = index.saturating_sub(1).min(self.tabs.len() - 1);
        self.show(next, window, cx);
    }

    pub(super) fn item_to_new_window(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self
            .tabs
            .iter()
            .position(|t| t.profile == Some(id) || t.ssh == Some(id) || t.db == Some(id))
        {
            self.tab_to_new_window(index, window, cx);
            return;
        }
        self.open_moving(Moving::Item(id), cx);
    }

    fn open_moving(&mut self, moving: Moving, cx: &mut Context<Self>) {
        cx.global_mut::<Shared>().moving = Some(Box::new(moving));
        // A little offset from this one.
        let at = self.window_state.map(|w| config::WindowState {
            x: w.x + 36.0,
            y: w.y + 36.0,
            maximized: false,
            fullscreen: false,
            ..w
        });
        super::super::open_window(Vec::new(), 0, at, Vec::new(), cx);
        // Not taken (the window couldn't open): dropped.
        cx.global_mut::<Shared>().moving = None;
    }

    /// A new window: the tab or the item moved to it, if any.
    pub(super) fn take_moving(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(moving) = cx.global_mut::<Shared>().moving.take() else {
            return;
        };
        let Ok(moving) = moving.downcast::<Moving>() else {
            return;
        };
        match *moving {
            Moving::Tab(tab, docs) => {
                self.tabs.push(*tab);
                self.active = self.tabs.len() - 1;
                for path in docs {
                    self.open_doc_in(self.active, &path, window, cx);
                }
            }
            Moving::Item(id) => self.open_item(id, window, cx),
        }
    }
}
