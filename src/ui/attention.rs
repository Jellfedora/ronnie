//! The user's attention asked while the window isn't in front (a long command done, Claude Code done
//! or waiting): the Dock's icon bounces once (macOS), the taskbar's button flashes until the window
//! is in front (Windows), the window is marked as wanting attention (Linux under X11, once GPUI gives
//! its X11 windows' handles: 0.2 panics, so nothing for now). GPUI has no
//! call for it; egui's was winit's `request_user_attention`.

#[cfg_attr(target_os = "macos", allow(unused_variables))]
pub fn request(window: &gpui::Window) {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSApplication, NSRequestUserAttentionType};
        if let Some(mtm) = objc2::MainThreadMarker::new() {
            // Informational: one bounce, withdrawn by the system once Ronnie is in front.
            NSApplication::sharedApplication(mtm)
                .requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        use raw_window_handle::HasWindowHandle;
        #[cfg(not(windows))]
        if !crate::ui::window_handles() {
            return;
        }
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        native(handle.as_raw());
    }
}

#[cfg(windows)]
fn native(handle: raw_window_handle::RawWindowHandle) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx,
    };
    let raw_window_handle::RawWindowHandle::Win32(w) = handle else {
        return;
    };
    let info = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd: w.hwnd.get() as _,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 0,
        dwTimeout: 0,
    };
    // SAFETY: a window of ours, a filled-in structure.
    unsafe { FlashWindowEx(&info) };
}

/// X11: _NET_WM_STATE_DEMANDS_ATTENTION added, asked of the window manager (it takes it off once the
/// window is in front). Wayland has no such thing short of xdg-activation, which GPUI doesn't give.
#[cfg(all(unix, not(target_os = "macos")))]
fn native(handle: raw_window_handle::RawWindowHandle) {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask};
    let window = match handle {
        raw_window_handle::RawWindowHandle::Xlib(h) => h.window as u32,
        raw_window_handle::RawWindowHandle::Xcb(h) => h.window.get(),
        _ => return,
    };
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return;
    };
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| {
        conn.intern_atom(false, name)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom)
    };
    let (Some(state), Some(attention)) = (
        atom(b"_NET_WM_STATE"),
        atom(b"_NET_WM_STATE_DEMANDS_ATTENTION"),
    ) else {
        return;
    };
    // 1: add.
    let event = ClientMessageEvent::new(32, window, state, [1, attention, 0, 1, 0]);
    let _ = conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    );
    let _ = conn.flush();
}

/// The Dock's icon: Ronnie's, set at launch as egui did (`with_icon`). The app installed has it from its
/// bundle anyway; a build run from the terminal (development) would otherwise show a plain program's.
#[cfg(target_os = "macos")]
pub fn set_dock_icon() {
    use objc2::AllocAnyThread;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let data = NSData::with_bytes(include_bytes!("../../assets/icon/icon.png"));
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
    }
}
