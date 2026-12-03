//! Images and files pasted or dropped into an SSH terminal. The server can't read this computer's
//! clipboard or files: they are sent to it over SFTP (a session of their own), then their paths typed
//! at the prompt, where Claude Code attaches the images as it does for a local terminal.

use std::path::PathBuf;

use gpui::Context;

use super::Shell;
use crate::pane::PaneId;
use crate::sftp;

/// Pasted images go there on the server (readable by the user's programs, cleaned by the system).
const REMOTE_IMAGES: &str = "/tmp";

/// A transfer for one pane.
pub(super) struct PaneUpload {
    pane: PaneId,
    conn: sftp::Connection,
    local: Vec<PathBuf>,
    /// Where on the server: None for the session's home.
    dir: Option<String>,
    sent_to: Option<String>,
    /// Local copies made for it (a pasted image), removed once sent.
    temp: Vec<PathBuf>,
}

/// What the clipboard holds that a server can't read: an image (saved to a file here), or files.
fn clipboard_files() -> Option<(Vec<PathBuf>, bool)> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    if let Ok(files) = clipboard.get().file_list() {
        let files: Vec<PathBuf> = files.into_iter().filter(|p| p.is_file()).collect();
        if !files.is_empty() {
            return Some((files, false));
        }
    }
    let image = clipboard.get_image().ok()?;
    let rgba = image::RgbaImage::from_raw(image.width as u32, image.height as u32, image.bytes.into_owned())?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let path = std::env::temp_dir().join(format!("ronnie-image-{stamp}.png"));
    rgba.save_with_format(&path, image::ImageFormat::Png).ok()?;
    Some((vec![path], true))
}

impl Shell {
    /// Every frame: what the SSH panes were given to send (an image or files pasted, files dropped)
    /// starts a transfer; the transfers going on are followed, their paths typed once done.
    pub(super) fn poll_uploads(&mut self, cx: &mut Context<Self>) {
        let mut wanted = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate().filter(|(_, t)| t.ssh.is_some()) {
            let host = tab.ssh.and_then(|h| self.config.ssh.iter().find(|s| s.id == h));
            for (&id, pane) in &tab.panes {
                let (pasted, dropped, cwd) = pane.update(cx, |p, _| (p.term.take_upload(), std::mem::take(&mut p.dropped), p.term.reported_cwd()));
                if pasted {
                    wanted.push((index, id, None, None));
                }
                if !dropped.is_empty() {
                    let dir = cwd.map(|cwd| remote_path(cwd, host.and_then(|h| h.user.as_deref()), tab.files.as_ref().map(|f| &*f.fm)));
                    wanted.push((index, id, Some(dropped), dir));
                }
            }
        }
        let t = self.config.settings.language.strings();
        for (index, id, files, dir) in wanted {
            let given = match files {
                Some(files) => Some((files, false)),
                None => clipboard_files(),
            };
            match given {
                Some((files, image)) => self.upload_to_pane(index, id, files, image, dir, cx),
                None => self.notice(false, t.clipboard.to_owned(), t.clipboard_nothing.to_owned(), Some(id), true),
            }
        }
        self.follow_uploads(cx);
    }

    /// Sends `files` to the server of tab `index`, then types their paths in `pane`. `image`: pasted
    /// images (temporary files here), sent to /tmp; otherwise into `dir` (the pane's directory), or home.
    pub(super) fn upload_to_pane(&mut self, index: usize, pane: PaneId, files: Vec<PathBuf>, image: bool, dir: Option<String>, cx: &mut Context<Self>) {
        let Some(host) = self.tabs.get(index).and_then(|t| t.ssh).and_then(|id| self.config.ssh.iter().find(|h| h.id == id)).cloned() else { return };
        let launch = host.sftp_command();
        let shared = cx.global::<crate::ui::Shared>();
        match sftp::Connection::open(&shared.waker, &launch.program, &launch.args, &launch.env) {
            Ok(conn) => {
                if let Some(pid) = conn.pid {
                    shared.askpass.allow_interactive(pid, &host);
                }
                let dir = if image { Some(REMOTE_IMAGES.to_owned()) } else { dir };
                let temp = if image { files.clone() } else { Vec::new() };
                self.uploads.push(PaneUpload { pane, conn, local: files, dir, sent_to: None, temp });
            }
            Err(e) => {
                let t = self.config.settings.language.strings();
                self.notice(false, t.upload_failed.to_owned(), format!("SFTP : {e:#}"), Some(pane), true);
            }
        }
    }

    /// Follows the transfers: once done, the paths are typed in their pane.
    fn follow_uploads(&mut self, cx: &mut Context<Self>) {
        let mut done = Vec::new();
        for (k, up) in self.uploads.iter_mut().enumerate() {
            for event in up.conn.poll() {
                match event {
                    sftp::Event::Connected { home } => {
                        let dir = up.dir.clone().unwrap_or(home);
                        up.conn.send(sftp::Request::Upload { id: 1, local: up.local.clone(), remote_dir: dir.clone(), overwrite: true });
                        up.sent_to = Some(dir);
                    }
                    sftp::Event::Finished { result: Ok(_), .. } => {
                        let dir = up.sent_to.clone().unwrap_or_default();
                        let paths: Vec<String> = up.local.iter().filter_map(|p| p.file_name()).map(|n| crate::complete::completion(&sftp::join(&dir, &n.to_string_lossy()), "", false)).collect();
                        done.push((k, Ok(paths)));
                    }
                    sftp::Event::Finished { result: Err(e), .. } | sftp::Event::Error(e) | sftp::Event::Closed(e) => done.push((k, Err(e))),
                    _ => {}
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        let t = self.config.settings.language.strings();
        for (k, result) in done.into_iter().rev().filter(|(k, _)| seen.insert(*k)) {
            let up = self.uploads.remove(k);
            for t in &up.temp {
                let _ = std::fs::remove_file(t);
            }
            match result {
                Ok(paths) => {
                    if let Some(pane) = self.tabs.iter().find_map(|t| t.panes.get(&up.pane)).cloned() {
                        pane.update(cx, |p, cx| {
                            p.term.paste_text(&format!("{} ", paths.join(" ")));
                            cx.notify();
                        });
                    }
                }
                Err(e) => self.notice(false, t.upload_failed.to_owned(), e, Some(up.pane), true),
            }
        }
    }
}

/// The folder a shell on a server reported, absolute: its `~` replaced by the home the file manager
/// found, else the usual one of the user.
fn remote_path(cwd: String, user: Option<&str>, files: Option<&crate::files::FileManager>) -> String {
    let Some(rest) = cwd.strip_prefix('~').filter(|r| r.is_empty() || r.starts_with('/')) else { return cwd };
    let home = files.and_then(|f| f.remote_home()).map(str::to_owned).or_else(|| user.map(|u| if u == "root" { "/root".into() } else { format!("/home/{u}") }));
    home.map_or(cwd.clone(), |h| format!("{}{rest}", h.trim_end_matches('/')))
}

#[cfg(test)]
mod tests {
    use super::remote_path;

    #[test]
    fn home_expanded() {
                assert_eq!(remote_path("~/www".into(), Some("root"), None), "/root/www");
        assert_eq!(remote_path("~".into(), Some("root"), None), "/root");
        assert_eq!(remote_path("/var/log".into(), Some("root"), None), "/var/log");
        assert_eq!(remote_path("~bob/x".into(), Some("root"), None), "~bob/x");
    }
}
