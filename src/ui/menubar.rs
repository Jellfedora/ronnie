//! The macOS menu bar, as egui's (`crate::menu`, with muda): Ronnie's menu (about, settings, what's new,
//! reload, services, hide, quit) and a Window menu (new window, minimize, zoom, and what the system adds
//! there: full screen, the open windows, moving one to another screen).
//! Quit, the settings and a new window keep their shortcuts in `Shell::on_key` (the closing guard, the
//! shortcuts set in the settings): bound here, they would be taken before it. Only the system's usual
//! ones are bound (⌘ H, ⌥ ⌘ H, ⌘ M, ⌃ ⌘ F). No Edit menu: it would take ⌘ C / ⌘ V from the terminal.

use gpui::{App, KeyBinding, Menu, MenuItem, SystemMenuType, actions};

use crate::i18n::Strings;

actions!(ronnie_menu, [About, OpenSettings, Changelog, Reload, Quit, NewWindow, HideApp, HideOthers, ShowAll, Minimize, Zoom, FullScreen]);

/// `act` on the window in front, once the event dispatched (it holds the window until then).
fn on_window(cx: &mut App, act: fn(&mut gpui::Window)) {
    let Some(handle) = cx.active_window() else { return };
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, _| act(window));
    });
}

/// At launch: the app's own actions, the system's shortcuts, the menus.
pub fn start(cx: &mut App, t: &'static Strings) {
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    // With no window to ask (all closed), quitting needs no guard.
    cx.on_action(|_: &Quit, cx| cx.quit());
    // The window in front: bound to a pane's view, its key listeners would come first.
    cx.on_action(|_: &Minimize, cx| on_window(cx, |w| w.minimize_window()));
    cx.on_action(|_: &Zoom, cx| on_window(cx, |w| w.zoom_window()));
    cx.on_action(|_: &FullScreen, cx| on_window(cx, |w| w.toggle_fullscreen()));
    cx.bind_keys([
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", FullScreen, None),
    ]);
    install(cx, t);
}

/// The menus, in the language of the settings (again when it changes).
pub fn install(cx: &mut App, t: &'static Strings) {
    cx.set_menus(vec![
        Menu {
            name: "Ronnie".into(),
            items: vec![
                MenuItem::action(t.about_app, About),
                MenuItem::separator(),
                MenuItem::action(format!("{}…", t.settings), OpenSettings),
                MenuItem::action(format!("{}…", t.changelog_nav), Changelog),
                MenuItem::action(t.reload_app, Reload),
                MenuItem::separator(),
                MenuItem::os_submenu(t.menu_services, SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(t.menu_hide, HideApp),
                MenuItem::action(t.menu_hide_others, HideOthers),
                MenuItem::action(t.menu_show_all, ShowAll),
                MenuItem::separator(),
                MenuItem::action(t.quit_app, Quit),
            ],
        },
        Menu {
            name: t.window_menu.into(),
            items: vec![
                MenuItem::action(t.new_window, NewWindow),
                MenuItem::separator(),
                MenuItem::action(t.menu_minimize, Minimize),
                MenuItem::action(t.menu_zoom, Zoom),
            ],
        },
    ]);
    mark_window_menu(t.window_menu);
}

/// The Window menu made the system's (GPUI does it only for one named « Window »): the system adds the
/// open windows to it, and moving one to another screen (what brings back a window left on a screen
/// unplugged since).
#[cfg(target_os = "macos")]
fn mark_window_menu(title: &str) {
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let Some(main) = app.mainMenu() else { return };
    if let Some(item) = main.itemWithTitle(&NSString::from_str(title))
        && let Some(menu) = item.submenu()
    {
        app.setWindowsMenu(Some(&menu));
    }
}

#[cfg(not(target_os = "macos"))]
fn mark_window_menu(_: &str) {}
