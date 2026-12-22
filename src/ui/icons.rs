//! Ronnie's icons: drawn as SVG (24 × 24, a 2 px stroke), so that they all have the same weight and
//! size, whatever the fonts have. `icon("search", 16., color)`.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, SharedString, Svg, prelude::*, px, svg};

const ICONS: &[(&str, &[u8])] = &[
    ("archive", include_bytes!("../../assets/icons/archive.svg")),
    ("arrow-down", include_bytes!("../../assets/icons/arrow-down.svg")),
    ("arrow-up", include_bytes!("../../assets/icons/arrow-up.svg")),
    ("asterisk", include_bytes!("../../assets/icons/asterisk.svg")),
    ("bell", include_bytes!("../../assets/icons/bell.svg")),
    ("check", include_bytes!("../../assets/icons/check.svg")),
    ("chevron-down", include_bytes!("../../assets/icons/chevron-down.svg")),
    ("chevron-right", include_bytes!("../../assets/icons/chevron-right.svg")),
    ("calendar", include_bytes!("../../assets/icons/calendar.svg")),
    ("clock", include_bytes!("../../assets/icons/clock.svg")),
    ("code", include_bytes!("../../assets/icons/code.svg")),
    ("contrast", include_bytes!("../../assets/icons/contrast.svg")),
    ("copy", include_bytes!("../../assets/icons/copy.svg")),
    ("database", include_bytes!("../../assets/icons/database.svg")),
    ("eye", include_bytes!("../../assets/icons/eye.svg")),
    ("eye-off", include_bytes!("../../assets/icons/eye-off.svg")),
    ("fetch", include_bytes!("../../assets/icons/fetch.svg")),
    ("wrap", include_bytes!("../../assets/icons/wrap.svg")),
    ("file", include_bytes!("../../assets/icons/file.svg")),
    ("file-text", include_bytes!("../../assets/icons/file-text.svg")),
    ("fold", include_bytes!("../../assets/icons/fold.svg")),
    ("folder", include_bytes!("../../assets/icons/folder.svg")),
    ("folder-open", include_bytes!("../../assets/icons/folder-open.svg")),
    ("gift", include_bytes!("../../assets/icons/gift.svg")),
    ("git-branch", include_bytes!("../../assets/icons/git-branch.svg")),
    ("home", include_bytes!("../../assets/icons/home.svg")),
    ("image", include_bytes!("../../assets/icons/image.svg")),
    ("info", include_bytes!("../../assets/icons/info.svg")),
    ("keyboard", include_bytes!("../../assets/icons/keyboard.svg")),
    ("gallery", include_bytes!("../../assets/icons/gallery.svg")),
    ("layers", include_bytes!("../../assets/icons/layers.svg")),
    // The Obsidienne theme's glow, tinted.
    ("glow", include_bytes!("../../assets/icons/glow.svg")),
    ("list", include_bytes!("../../assets/icons/list.svg")),
    ("cast", include_bytes!("../../assets/icons/cast.svg")),
    ("lock", include_bytes!("../../assets/icons/lock.svg")),
    ("maximize", include_bytes!("../../assets/icons/maximize.svg")),
    ("minimize", include_bytes!("../../assets/icons/minimize.svg")),
    ("more", include_bytes!("../../assets/icons/more.svg")),
    ("mic", include_bytes!("../../assets/icons/mic.svg")),
    ("music", include_bytes!("../../assets/icons/music.svg")),
    ("pencil", include_bytes!("../../assets/icons/pencil.svg")),
    ("plug", include_bytes!("../../assets/icons/plug.svg")),
    ("plus", include_bytes!("../../assets/icons/plus.svg")),
    ("refresh", include_bytes!("../../assets/icons/refresh.svg")),
    ("power", include_bytes!("../../assets/icons/power.svg")),
    ("os-debian", include_bytes!("../../assets/icons/os-debian.svg")),
    ("os-ubuntu", include_bytes!("../../assets/icons/os-ubuntu.svg")),
    ("os-almalinux", include_bytes!("../../assets/icons/os-almalinux.svg")),
    ("os-rockylinux", include_bytes!("../../assets/icons/os-rockylinux.svg")),
    ("os-centos", include_bytes!("../../assets/icons/os-centos.svg")),
    ("os-fedora", include_bytes!("../../assets/icons/os-fedora.svg")),
    ("os-redhat", include_bytes!("../../assets/icons/os-redhat.svg")),
    ("os-alpinelinux", include_bytes!("../../assets/icons/os-alpinelinux.svg")),
    ("os-archlinux", include_bytes!("../../assets/icons/os-archlinux.svg")),
    ("os-opensuse", include_bytes!("../../assets/icons/os-opensuse.svg")),
    ("os-linuxmint", include_bytes!("../../assets/icons/os-linuxmint.svg")),
    ("os-raspberrypi", include_bytes!("../../assets/icons/os-raspberrypi.svg")),
    ("os-linux", include_bytes!("../../assets/icons/os-linux.svg")),
    ("share", include_bytes!("../../assets/icons/share.svg")),
    ("save", include_bytes!("../../assets/icons/save.svg")),
    ("scroll", include_bytes!("../../assets/icons/scroll.svg")),
    ("search", include_bytes!("../../assets/icons/search.svg")),
    ("settings", include_bytes!("../../assets/icons/settings.svg")),
    ("shield", include_bytes!("../../assets/icons/shield.svg")),
    ("terminal", include_bytes!("../../assets/icons/terminal.svg")),
    ("trash", include_bytes!("../../assets/icons/trash.svg")),
    ("video", include_bytes!("../../assets/icons/video.svg")),
    ("x", include_bytes!("../../assets/icons/x.svg")),
    // The window's buttons (Windows), drawn by Ronnie in its header.
    ("win-minimize", include_bytes!("../../assets/icons/win-minimize.svg")),
    ("win-maximize", include_bytes!("../../assets/icons/win-maximize.svg")),
    ("win-restore", include_bytes!("../../assets/icons/win-restore.svg")),
    ("win-close", include_bytes!("../../assets/icons/win-close.svg")),
    // The window's buttons (macOS), thicker to show at 8 px.
    ("light-x", include_bytes!("../../assets/icons/light-x.svg")),
    ("light-minus", include_bytes!("../../assets/icons/light-minus.svg")),
    ("light-plus", include_bytes!("../../assets/icons/light-plus.svg")),
    ("disc", include_bytes!("../../assets/icons/disc.svg")),
    ("user", include_bytes!("../../assets/icons/user.svg")),
    ("heart", include_bytes!("../../assets/icons/heart.svg")),
    ("heart-fill", include_bytes!("../../assets/icons/heart-fill.svg")),
    ("play", include_bytes!("../../assets/icons/play.svg")),
    ("pause", include_bytes!("../../assets/icons/pause.svg")),
    ("skip-back", include_bytes!("../../assets/icons/skip-back.svg")),
    ("skip-forward", include_bytes!("../../assets/icons/skip-forward.svg")),
    ("stop", include_bytes!("../../assets/icons/stop.svg")),
    ("shuffle", include_bytes!("../../assets/icons/shuffle.svg")),
    ("hexagon", include_bytes!("../../assets/icons/hexagon.svg")),
    ("php", include_bytes!("../../assets/icons/php.svg")),
    ("mail", include_bytes!("../../assets/icons/mail.svg")),
    ("nginx", include_bytes!("../../assets/icons/nginx.svg")),
    ("activity", include_bytes!("../../assets/icons/activity.svg")),
    ("zap", include_bytes!("../../assets/icons/zap.svg")),
    ("bold", include_bytes!("../../assets/icons/bold.svg")),
    ("italic", include_bytes!("../../assets/icons/italic.svg")),
    ("strike", include_bytes!("../../assets/icons/strike.svg")),
    ("link", include_bytes!("../../assets/icons/link.svg")),
    ("list-ordered", include_bytes!("../../assets/icons/list-ordered.svg")),
    ("list-check", include_bytes!("../../assets/icons/list-check.svg")),
    ("quote", include_bytes!("../../assets/icons/quote.svg")),
    ("rule", include_bytes!("../../assets/icons/rule.svg")),
    ("table", include_bytes!("../../assets/icons/table.svg")),
    ("paperclip", include_bytes!("../../assets/icons/paperclip.svg")),
    ("heading", include_bytes!("../../assets/icons/heading.svg")),
    ("undo", include_bytes!("../../assets/icons/undo.svg")),
    ("folder-plus", include_bytes!("../../assets/icons/folder-plus.svg")),
    ("compose", include_bytes!("../../assets/icons/compose.svg")),
    ("chevron-left", include_bytes!("../../assets/icons/chevron-left.svg")),
    ("pin", include_bytes!("../../assets/icons/pin.svg")),
    ("sparkles", include_bytes!("../../assets/icons/sparkles.svg")),
    // The Christmas theme's sleigh (a filled silhouette, 128 × 36).
    ("sleigh", include_bytes!("../../assets/icons/sleigh.svg")),
];

/// The icons, as GPUI's assets ("icons/<name>.svg").
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let name = path.strip_prefix("icons/").and_then(|p| p.strip_suffix(".svg"));
        Ok(ICONS.iter().find(|(n, _)| Some(*n) == name).map(|(_, b)| Cow::Borrowed(*b)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(n, _)| SharedString::from(format!("icons/{n}.svg"))).filter(|p| p.starts_with(path)).collect())
    }
}

/// Icon `name` (a file of assets/icons), `size` pixels square, in `color`.
pub fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    debug_assert!(ICONS.iter().any(|(n, _)| *n == name), "no icon {name}");
    svg().path(SharedString::from(format!("icons/{name}.svg"))).size(px(size)).flex_none().text_color(color)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_icon_is_an_svg() {
        for (name, bytes) in super::ICONS {
            assert!(std::str::from_utf8(bytes).is_ok_and(|s| s.starts_with("<svg")), "{name}");
        }
    }
}
