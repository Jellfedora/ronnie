//! SSH servers shared with a colleague: some of them picked (the share icon at the top of the SSH
//! section), written to a .ronnie-ssh file to send; the colleague opens it (+ › Import shared servers…)
//! and picks those to add. Never a password nor a key: only the address, port, user, jump host,
//! options, start folder, saved commands, color and group; each logs in with their own.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{
    AnyElement, BoxShadow, ClickEvent, Context, FontWeight, PathPromptOptions, SharedString,
    Window, div, point, prelude::*, px,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Shell, glass_panel, with_alpha_hsla};
use crate::ssh::{SshAuth, SshHost};
use crate::ui::Look;

/// The file's extension, without its dot.
pub(super) const EXTENSION: &str = "ronnie-ssh";
const FORMAT: u32 = 1;

/// The file sent.
#[derive(Serialize, Deserialize)]
struct ShareFile {
    /// Always "ronnie-ssh": what the file is.
    kind: String,
    format: u32,
    /// When it was written (seconds since 1970).
    created: i64,
    hosts: Vec<SharedHost>,
}

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct SharedHost {
    /// The group it was in, by its name (made on import when missing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    host: SshHost,
}

pub(super) enum ShareDialog {
    /// Servers to share: those picked.
    Export { picked: HashSet<Uuid> },
    /// A file opened: its servers, those picked, and those already here.
    Import {
        hosts: Vec<SharedHost>,
        picked: HashSet<usize>,
        known: HashSet<usize>,
    },
}

/// What travels of a host: no secret, nothing of this computer's.
fn shareable(host: &SshHost) -> SshHost {
    let mut h = host.clone();
    h.password_saved = false;
    h.identity_file = None;
    h.imported = false;
    h.sftp_local = None;
    h.sftp_remote = None;
    h.group = None;
    h.extra = serde_json::Map::new();
    // The colleague's own login: a password typed (they can save it), their own keys.
    h.auth = match host.auth_method() {
        SshAuth::Password => Some(SshAuth::Ask),
        SshAuth::Key => Some(SshAuth::Auto),
        other => Some(other),
    };
    h
}

/// The same server: address, port and user.
fn same_server(a: &SshHost, b: &SshHost) -> bool {
    a.host.eq_ignore_ascii_case(&b.host)
        && a.port.unwrap_or(22) == b.port.unwrap_or(22)
        && a.user == b.user
}

/// "bob@example.com:2222".
fn address(h: &SshHost) -> String {
    let user = h
        .user
        .as_deref()
        .map(|u| format!("{u}@"))
        .unwrap_or_default();
    let port = h
        .port
        .filter(|p| *p != 22)
        .map(|p| format!(":{p}"))
        .unwrap_or_default();
    format!("{user}{}{port}", h.host)
}

impl Shell {
    /// The share dialog opened, nothing picked.
    pub(super) fn open_share(&mut self, cx: &mut Context<Self>) {
        self.share = Some(ShareDialog::Export {
            picked: HashSet::new(),
        });
        cx.notify();
    }

    /// The group a host is in, by name.
    fn group_name(&self, id: Uuid) -> Option<String> {
        self.config
            .groups
            .iter()
            .find(|g| g.items.contains(&id))
            .map(|g| g.name.clone())
    }

    /// The servers, as the island lists them: by group, then the others.
    fn hosts_in_order(&self) -> Vec<(Option<String>, &SshHost)> {
        let mut out: Vec<(Option<String>, &SshHost)> = self
            .config
            .ssh
            .iter()
            .map(|h| (self.group_name(h.id), h))
            .collect();
        out.sort_by(|a, b| {
            (
                a.0.is_none(),
                a.0.as_deref().unwrap_or("").to_lowercase(),
                a.1.name.to_lowercase(),
            )
                .cmp(&(
                    b.0.is_none(),
                    b.0.as_deref().unwrap_or("").to_lowercase(),
                    b.1.name.to_lowercase(),
                ))
        });
        out
    }

    /// The servers picked, written to a file chosen.
    fn write_share(&mut self, cx: &mut Context<Self>) {
        let Some(ShareDialog::Export { picked }) = &self.share else {
            return;
        };
        let hosts: Vec<SharedHost> = self
            .hosts_in_order()
            .into_iter()
            .filter(|(_, h)| picked.contains(&h.id))
            .map(|(group, h)| SharedHost {
                group,
                host: shareable(h),
            })
            .collect();
        if hosts.is_empty() {
            return;
        }
        let file = ShareFile {
            kind: EXTENSION.into(),
            format: FORMAT,
            created: chrono::Local::now().timestamp(),
            hosts,
        };
        let Ok(json) = serde_json::to_string_pretty(&file) else {
            return;
        };
        let dir = directories::UserDirs::new()
            .and_then(|d| d.download_dir().map(|p| p.to_path_buf()))
            .unwrap_or_default();
        let name = if file.hosts.len() == 1 {
            format!(
                "{}.{EXTENSION}",
                file.hosts[0].host.name.replace(['/', '\\', ':'], "-")
            )
        } else {
            format!("serveurs-ssh.{EXTENSION}")
        };
        let count = file.hosts.len();
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(out))) = rx.await else { return };
            let _ = this.update(cx, |this, cx| {
                let t = this.config.settings.language.strings();
                match std::fs::write(&out, json) {
                    Ok(()) => {
                        this.share = None;
                        let body = t
                            .share_written_body
                            .replace("{n}", &count.to_string())
                            .replace("{file}", &out.display().to_string());
                        this.notice(true, t.share_written.to_owned(), body, None, true);
                    }
                    Err(e) => this.errors.push(format!("{} : {e}", out.display())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A shared file asked for, then its servers shown to pick.
    pub(super) fn pick_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.open_share_file(path);
                cx.notify();
            });
        })
        .detach();
    }

    /// A .ronnie-ssh file read: its servers to pick (those not already here picked).
    pub(super) fn open_share_file(&mut self, path: PathBuf) {
        let t = self.config.settings.language.strings();
        let file = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<ShareFile>(&b).ok())
            .filter(|f| f.kind == EXTENSION);
        let Some(file) = file else {
            self.errors.push(
                t.share_bad_file
                    .replace("{file}", &path.display().to_string()),
            );
            return;
        };
        let known: HashSet<usize> = file
            .hosts
            .iter()
            .enumerate()
            .filter(|(_, s)| self.config.ssh.iter().any(|h| same_server(h, &s.host)))
            .map(|(i, _)| i)
            .collect();
        let picked = (0..file.hosts.len())
            .filter(|i| !known.contains(i))
            .collect();
        self.share = Some(ShareDialog::Import {
            hosts: file.hosts,
            picked,
            known,
        });
    }

    /// The servers picked added (new ids, in their groups), the dialog closed.
    fn import_share(&mut self, cx: &mut Context<Self>) {
        let Some(ShareDialog::Import { hosts, picked, .. }) = self.share.take() else {
            return;
        };
        let t = self.config.settings.language.strings();
        let mut added = 0;
        for (i, shared) in hosts.into_iter().enumerate() {
            if !picked.contains(&i) {
                continue;
            }
            let mut host = shared.host;
            host.id = Uuid::new_v4();
            host.group = shared.group;
            host.password_saved = false;
            host.identity_file = None;
            self.config.ssh.push(host);
            added += 1;
        }
        self.config.normalize();
        if added > 0 {
            self.notice(
                true,
                t.share_imported.replace("{n}", &added.to_string()),
                String::new(),
                None,
                true,
            );
        }
        cx.notify();
    }

    /// The dialog: the servers, each to tick, then the file written (or the servers added).
    pub(super) fn share_box(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.share.as_ref()?;
        let g = cx.global::<Look>().glass.clone();
        let t = self.config.settings.language.strings();
        let check = |on: bool| super::dbpage::checkbox(&g, on, false);
        let row = |id: SharedString,
                   on: bool,
                   enabled: bool,
                   name: String,
                   sub: String,
                   note: Option<&'static str>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(10.))
                .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(g.hover)))
                .when(on, |d| d.bg(with_alpha_hsla(g.accent, 0.08)))
                .child(check(on))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(name),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(g.muted)
                                .font_family(crate::ui::pane::mono_font())
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(sub),
                        ),
                )
                .when_some(note, |d, n| {
                    d.child(
                        div()
                            .flex_none()
                            .px(px(7.))
                            .py(px(1.))
                            .rounded(px(8.))
                            .bg(g.hover)
                            .text_size(px(11.))
                            .text_color(g.muted)
                            .child(n),
                    )
                })
        };
        let btn = |id: &'static str, label: String, primary: bool, enabled: bool| {
            div()
                .id(id)
                .px(px(18.))
                .py(px(8.))
                .rounded_full()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(13.))
                .child(label)
                .when(!enabled, |d| d.opacity(0.45))
                .when(enabled, |d| d.cursor_pointer())
                .map(|b| {
                    if primary {
                        b.bg(g.accent).text_color(g.on_accent)
                    } else {
                        b.bg(g.hover).border_1().border_color(g.edge)
                    }
                })
        };
        let (title, intro, rows, count, total, all_on): (
            &str,
            &str,
            Vec<AnyElement>,
            usize,
            usize,
            bool,
        ) = match dialog {
            ShareDialog::Export { picked } => {
                let hosts = self.hosts_in_order();
                let total = hosts.len();
                let mut rows = Vec::new();
                let mut last_group: Option<Option<String>> = None;
                for (group, h) in hosts {
                    if last_group.as_ref() != Some(&group) {
                        // The group's heading: ticks or unticks all its servers.
                        let members: Vec<Uuid> = self.hosts_in_order().into_iter().filter(|(gr, _)| *gr == group).map(|(_, h)| h.id).collect();
                        let ticked = members.iter().filter(|m| picked.contains(m)).count();
                        let all = ticked == members.len();
                        rows.push(
                            div()
                                .id(SharedString::from(format!("share-group-{}", rows.len())))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .px(px(10.))
                                .pt(px(10.))
                                .pb(px(4.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .hover(|s| s.bg(g.hover))
                                .text_size(px(11.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(g.muted)
                                .child(super::dbpage::checkbox(&g, all, ticked > 0 && !all))
                                .child(group.clone().unwrap_or_else(|| t.share_no_group.to_owned()).to_uppercase())
                                .child(div().flex_1())
                                .child(format!("{ticked}/{}", members.len()))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    if let Some(ShareDialog::Export { picked }) = this.share.as_mut() {
                                        for m in &members {
                                            if all {
                                                picked.remove(m);
                                            } else {
                                                picked.insert(*m);
                                            }
                                        }
                                    }
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                        last_group = Some(group);
                    }
                    let id = h.id;
                    rows.push(
                        row(
                            SharedString::from(format!("share-{id}")),
                            picked.contains(&id),
                            true,
                            h.name.clone(),
                            address(h),
                            None,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(ShareDialog::Export { picked }) = this.share.as_mut()
                                && !picked.remove(&id)
                            {
                                picked.insert(id);
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                    );
                }
                (
                    t.share_title,
                    t.share_intro,
                    rows,
                    picked.len(),
                    total,
                    total > 0 && picked.len() == total,
                )
            }
            ShareDialog::Import {
                hosts,
                picked,
                known,
            } => {
                let rows = hosts
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let sub = match &s.group {
                            Some(group) => format!("{}  ·  {group}", address(&s.host)),
                            None => address(&s.host),
                        };
                        row(
                            SharedString::from(format!("share-in-{i}")),
                            picked.contains(&i),
                            true,
                            s.host.name.clone(),
                            sub,
                            known.contains(&i).then_some(t.share_known),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            if let Some(ShareDialog::Import { picked, .. }) = this.share.as_mut()
                                && !picked.remove(&i)
                            {
                                picked.insert(i);
                            }
                            cx.notify();
                        }))
                        .into_any_element()
                    })
                    .collect();
                (
                    t.share_import_title,
                    t.share_import_intro,
                    rows,
                    picked.len(),
                    hosts.len(),
                    !hosts.is_empty() && picked.len() == hosts.len(),
                )
            }
        };
        let import = matches!(dialog, ShareDialog::Import { .. });
        let toggle_all = div()
            .id("share-all")
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .cursor_pointer()
            .text_size(px(12.5))
            .child(check(all_on))
            .child(if all_on { t.share_none } else { t.share_all })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let ids: Vec<Uuid> = this.config.ssh.iter().map(|h| h.id).collect();
                match this.share.as_mut() {
                    Some(ShareDialog::Export { picked }) => {
                        *picked = if all_on {
                            HashSet::new()
                        } else {
                            ids.into_iter().collect()
                        }
                    }
                    Some(ShareDialog::Import { hosts, picked, .. }) => {
                        *picked = if all_on {
                            HashSet::new()
                        } else {
                            (0..hosts.len()).collect()
                        }
                    }
                    None => {}
                }
                cx.notify();
            }));
        let go = if import {
            btn(
                "share-go",
                t.share_import_go.replace("{n}", &count.to_string()),
                true,
                count > 0,
            )
            .when(count > 0, |d| {
                d.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.import_share(cx)))
            })
        } else {
            btn(
                "share-go",
                t.share_save.replace("{n}", &count.to_string()),
                true,
                count > 0,
            )
            .when(count > 0, |d| {
                d.on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.write_share(cx)))
            })
        };
        let cancel = btn("share-cancel", t.cancel.to_owned(), false, true).on_click(cx.listener(
            |this, _: &ClickEvent, _, cx| {
                this.share = None;
                cx.notify();
            },
        ));
        Some(
            div()
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::hsla(0., 0., 0., 0.4))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.share = None;
                        cx.notify();
                    }),
                )
                .child(
                    glass_panel(&g)
                        .id("share-box")
                        .w(px(500.))
                        .max_h(gpui::relative(0.85))
                        .p(px(22.))
                        .rounded(px(24.))
                        .bg(with_alpha_hsla(g.panel, 0.97))
                        .shadow(vec![BoxShadow {
                            color: gpui::hsla(0., 0., 0., 0.45),
                            offset: point(px(0.), px(24.)),
                            blur_radius: px(60.),
                            spread_radius: px(0.),
                        }])
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(crate::ui::icons::icon("share", 18., g.accent))
                                .child(
                                    div()
                                        .text_size(px(17.))
                                        .font_weight(FontWeight::BOLD)
                                        .child(title),
                                ),
                        )
                        .child(div().text_size(px(12.5)).text_color(g.muted).child(intro))
                        .when(total > 0, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .child(toggle_all)
                                    .child(div().flex_1())
                                    .child(
                                        div().text_size(px(12.)).text_color(g.muted).child(
                                            t.share_count
                                                .replace("{n}", &count.to_string())
                                                .replace("{total}", &total.to_string()),
                                        ),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .id("share-list")
                                .flex_1()
                                .min_h_0()
                                .max_h(px(420.))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .when(total == 0, |d| {
                                    d.child(
                                        div()
                                            .px(px(10.))
                                            .py(px(8.))
                                            .text_size(px(13.))
                                            .text_color(g.muted)
                                            .child(t.share_empty),
                                    )
                                })
                                .children(rows),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(g.muted)
                                .child(format!("🔒  {}", t.share_no_secrets)),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .pt(px(6.))
                                .child(cancel)
                                .child(go),
                        ),
                )
                .into_any_element(),
        )
    }
}
