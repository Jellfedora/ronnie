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

use super::{Page, Shared, Shell, Tab};
use crate::config;

/// What the next window opened takes (see `Shared::moving`).
pub(super) enum Moving {
    Tab(Box<Tab>, Vec<PathBuf>),
    Item(Uuid),
    /// A page of the dock (None: the terminals).
    Page(Option<Page>),
    /// The files: a server's (its file manager), or this computer's from a folder (the island's tree).
    Files(Option<Uuid>, Option<PathBuf>),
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

    /// A profile, a server or a database opened in a new window: a session of its own there, even when
    /// it is open here already (several windows on one server; a tab is moved by its own menu).
    pub(super) fn item_to_new_window(&mut self, id: Uuid, _window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn page_to_new_window(&mut self, page: Option<Page>, cx: &mut Context<Self>) {
        self.open_moving(Moving::Page(page), cx);
    }

    /// The files of tab `index` in a new window: its server's file manager, or this computer's tree
    /// from the folder of its pane.
    pub(super) fn files_to_new_window(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let dir = tab
            .panes
            .get(&tab.focused)
            .and_then(|p| p.read(cx).term.cwd());
        let ssh = tab.ssh;
        self.open_moving(Moving::Files(ssh, dir), cx);
    }

    /// Once the new window shows its tab: the page or the files asked.
    pub(super) fn moved_page(
        &mut self,
        moving: Moving,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match moving {
            Moving::Page(Some(page)) => match page {
                Page::Dev => self.open_dev(None, window, cx),
                Page::Projects => self.open_projects(None, window, cx),
                Page::Notes => self.open_notes(window, cx),
                Page::Track => self.open_track(window, cx),
                Page::Music => self.open_music(None, window, cx),
                Page::Procs => self.open_procs(window, cx),
                Page::Disk => self.open_disk(window, cx),
                Page::Notifs => self.open_notifs(window, cx),
                Page::Servers => self.open_servers(window, cx),
            },
            Moving::Files(Some(host), _) => {
                self.open_item(host, window, cx);
                self.toggle_files(self.active, true, window, cx);
            }
            Moving::Files(None, _) => {
                self.config.settings.sidebar_category = crate::config::Category::Local;
                self.panel = super::tree::Panel::Files;
                self.island_shown = true;
                cx.notify();
            }
            _ => {}
        }
    }

    /// A new window: the tab or the item moved to it, if any; a page or files to show once it shows
    /// its tab.
    pub(super) fn take_moving(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Moving> {
        let moving = cx.global_mut::<Shared>().moving.take()?;
        let moving = moving.downcast::<Moving>().ok()?;
        match *moving {
            Moving::Tab(tab, docs) => {
                self.tabs.push(*tab);
                self.active = self.tabs.len() - 1;
                for path in docs {
                    self.open_doc_in(self.active, &path, window, cx);
                }
            }
            Moving::Item(id) => self.open_item(id, window, cx),
            // This computer's files: from the pane's folder.
            Moving::Files(None, dir) => {
                self.new_tab_in(dir.clone(), cx);
                return Some(Moving::Files(None, dir));
            }
            other => return Some(other),
        }
        None
    }
}
