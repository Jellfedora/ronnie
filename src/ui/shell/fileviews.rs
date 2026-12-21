//! What takes the file manager's panels' place: the viewer of files too big to edit (any size, read part by
//! part, searched, followed like `tail -f`) and the preview of a folder's images (fitted, zoomed with ⌘ +
//! wheel or a double click, moved by dragging, ← → through the others). What the viewer does is
//! files/viewer.rs; egui's drawing of them is app/viewer.rs and app/imageview.rs.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use gpui::{
    AnyElement, Bounds, ClickEvent, Context, Entity, FontWeight, HighlightStyle, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels, Point, RenderImage, ScrollWheelEvent, StyledText,
    Subscription, Window, canvas, div, img, point, prelude::*, px,
};

use super::Shell;
use super::panebar::{Entry, Menu, PaneAction};
use super::sftpview::{FilesAct, FilesView};
use crate::codetext::{self, Kind};
use crate::files::viewer::{Align, Viewer, Want};
use crate::files::{self, Change, Dialog, FileManager, Side};
use crate::sftp::Event;
use crate::i18n::Strings;
use crate::ui::Look;
use crate::ui::colors::{self, Glass, hsla};
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;
use crate::waker::Waker;

const ROW_H: f32 = 20.;
const MONO_SIZE: f32 = 13.;
const BAR_W: f32 = 10.;
const MIN_ZOOM: f32 = 0.02;
const MAX_ZOOM: f32 = 32.0;
/// Longest side of an image texture (bigger images are shown from a smaller copy).
const MAX_SIDE: u32 = 8192;

/// What covers the panels.
pub(super) enum Preview {
    Viewer(Box<ViewerView>),
    Images(Box<ImageView>),
}

pub(super) struct ViewerView {
    v: Viewer,
    find: Option<Entity<Field>>,
    _sub: Option<Subscription>,
    body: Rc<Cell<Bounds<Pixels>>>,
    /// The scroll bar's thumb held.
    bar_drag: bool,
}

type Decoded = Result<(Arc<RenderImage>, [u32; 2]), String>;

enum ImageState {
    /// Being read (on the server: done / total bytes when known).
    Reading(Option<(u64, u64)>),
    Decoding(Receiver<Decoded>),
    Shown { image: Arc<RenderImage>, size: [u32; 2] },
    Failed(String),
}

pub(super) struct ImageView {
    remote: bool,
    dir: String,
    /// The folder's images, in the panel's order.
    names: Vec<String>,
    index: usize,
    state: ImageState,
    /// Size of the file shown, in bytes.
    bytes: u64,
    /// A server read going on (one at a time): its path.
    in_flight: Option<String>,
    /// The image to read next, once nothing is in flight.
    want: bool,
    /// Points per image pixel; None: fitted to the pane.
    zoom: Option<f32>,
    /// From the pane's center to the image's.
    offset: Point<Pixels>,
    /// Dragging the image: the pointer's last place.
    drag: Option<Point<Pixels>>,
    body: Rc<Cell<Bounds<Pixels>>>,
    /// Images no longer shown, whose textures the window drops.
    dropped: Vec<Arc<RenderImage>>,
}

impl ImageView {
    pub(super) fn new(remote: bool, dir: String, names: Vec<String>, index: usize) -> Self {
        Self {
            remote,
            dir,
            names,
            index,
            state: ImageState::Reading(None),
            bytes: 0,
            in_flight: None,
            want: true,
            zoom: None,
            offset: Point::default(),
            drag: None,
            body: Rc::new(Cell::new(Bounds::default())),
            dropped: Vec::new(),
        }
    }

    fn name(&self) -> &str {
        &self.names[self.index]
    }

    fn side(&self) -> Side {
        if self.remote { Side::Remote } else { Side::Local }
    }

    fn path(&self) -> String {
        if self.remote { crate::sftp::join(&self.dir, self.name()) } else { std::path::Path::new(&self.dir).join(self.name()).display().to_string() }
    }

    /// The file to read next, if it is time: the server's is asked for by the file manager, a local one
    /// is read here (with the decoding, on another thread).
    fn take_request(&mut self, waker: &Waker) -> Option<String> {
        if !self.want || self.in_flight.is_some() {
            return None;
        }
        self.want = false;
        let path = self.path();
        if self.remote {
            self.in_flight = Some(path.clone());
            return Some(path);
        }
        self.bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
        self.state = ImageState::Decoding(decode_in_thread(waker, move || std::fs::read(&path).map_err(|e| e.to_string())));
        None
    }

    /// Bytes of a server file arrived (or reading it failed).
    fn arrived(&mut self, waker: &Waker, path: &str, result: Result<Vec<u8>, String>) {
        if self.in_flight.as_deref() != Some(path) {
            return;
        }
        self.in_flight = None;
        // Moved on to another image meanwhile: that one is read now instead.
        if self.want || path != self.path() {
            return;
        }
        match result {
            Ok(data) => {
                self.bytes = data.len() as u64;
                self.state = ImageState::Decoding(decode_in_thread(waker, move || Ok(data)));
            }
            Err(e) => self.state = ImageState::Failed(e),
        }
    }

    fn progress(&mut self, path: &str, done: u64, total: u64) {
        if self.in_flight.as_deref() == Some(path) && !self.want {
            if let ImageState::Reading(p) = &mut self.state {
                *p = Some((done, total));
            }
        }
    }

    /// Renamed (once the user said so): the same image, under its new name.
    fn renamed(&mut self, from: &str, to: &str) {
        if let Some(n) = self.names.iter_mut().find(|n| *n == from) {
            *n = to.to_owned();
        }
    }

    /// Deleted: the next image is shown. False when none is left.
    fn removed(&mut self, names: &[String]) -> bool {
        let shown = self.name().to_owned();
        let before = self.names.len();
        self.names.retain(|n| !names.contains(n));
        if self.names.is_empty() {
            return false;
        }
        if names.contains(&shown) {
            // The one after it took its place (the first one after the last).
            self.index = self.index.min(self.names.len() - 1);
            self.reset();
        } else if self.names.len() != before {
            self.index = self.names.iter().position(|n| *n == shown).unwrap_or(0);
        }
        true
    }

    fn go(&mut self, step: isize) {
        if self.names.len() < 2 {
            return;
        }
        self.index = (self.index as isize + step).rem_euclid(self.names.len() as isize) as usize;
        self.reset();
    }

    fn reset(&mut self) {
        if let ImageState::Shown { image, .. } = std::mem::replace(&mut self.state, ImageState::Reading(None)) {
            self.dropped.push(image);
        }
        self.want = true;
        self.zoom = None;
        self.offset = Point::default();
    }

    /// The decoding finished.
    fn poll_decoded(&mut self) {
        if let ImageState::Decoding(rx) = &self.state {
            match rx.try_recv() {
                Ok(Ok((image, size))) => self.state = ImageState::Shown { image, size },
                Ok(Err(e)) => self.state = ImageState::Failed(e),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.state = ImageState::Failed(String::new()),
            }
        }
    }

    /// Image pixels at 1:1 in points, and the zoom that fits the pane.
    fn fit(&self, scale: f32) -> Option<((f32, f32), f32)> {
        let ImageState::Shown { size, .. } = &self.state else { return None };
        let body = self.body.get();
        let natural = (size[0] as f32 / scale, size[1] as f32 / scale);
        let room = ((f32::from(body.size.width) - 24.).max(1.), (f32::from(body.size.height) - 24.).max(1.));
        Some((natural, (room.0 / natural.0).min(room.1 / natural.1).min(1.)))
    }

    /// Zooms to `to`, the point `at` (in the window) staying where it is.
    fn zoom_to(&mut self, to: f32, at: Point<Pixels>, scale: f32) {
        let Some((_, fit)) = self.fit(scale) else { return };
        let zoom = self.zoom.unwrap_or(fit);
        let to = to.clamp(MIN_ZOOM.min(fit), MAX_ZOOM);
        let center = self.body.get().center();
        let from_center = at - center;
        self.offset = from_center - (from_center - self.offset) * (to / zoom);
        self.zoom = if (to - fit).abs() < 0.001 { None } else { Some(to) };
    }
}

/// Reads (`read`) and decodes an image on another thread: turned as its EXIF says, and made small enough
/// for a texture.
fn decode_in_thread(waker: &Waker, read: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static) -> Receiver<Decoded> {
    let (tx, rx) = std::sync::mpsc::channel();
    let waker = waker.clone();
    std::thread::spawn(move || {
        let decoded = read().and_then(|data| decode(&data, MAX_SIDE)).map(|(bgra, size)| (Arc::new(RenderImage::new([image::Frame::new(bgra)])), size));
        let _ = tx.send(decoded);
        waker.request_repaint();
    });
    rx
}

/// The image's pixels in the order GPUI draws (BGRA), and its real size.
fn decode(data: &[u8], max_side: u32) -> Result<(image::RgbaImage, [u32; 2]), String> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().map_err(|e| e.to_string())?.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(orientation);
    let size = [image.width(), image.height()];
    if size[0].max(size[1]) > max_side {
        image = image.thumbnail(max_side, max_side);
    }
    let mut rgba = image.to_rgba8();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok((rgba, size))
}

impl FilesView {
    /// Gives the viewer or the preview what it asked for, and takes what arrived for them out of the file
    /// manager's events.
    pub(super) fn feed_preview(&mut self, waker: &Waker, window: &mut Window) {
        let fm = &mut self.fm;
        match self.preview.as_mut() {
            Some(Preview::Viewer(view)) => {
                let v = &mut view.v;
                fm.file_events.retain(|e| match e {
                    Event::Range { path, result } if v.remote && *path == v.path => {
                        v.range_arrived(result.clone());
                        false
                    }
                    _ => true,
                });
                if let Some(req) = v.take_request() {
                    if v.remote {
                        if !fm.read_range(&v.path, req.offset, req.len, req.tail) {
                            v.range_arrived(Err(String::new()));
                        }
                    } else {
                        let result = files::read_local_range(&v.path, req.offset, req.len, req.tail);
                        v.range_arrived(result);
                    }
                }
                // Following the end, or reading: looked at again soon.
                if v.in_flight.is_some() || v.want.is_some() {
                    waker.request_repaint_after(Duration::from_millis(50));
                } else if v.follow {
                    waker.request_repaint_after(Duration::from_millis(500));
                }
            }
            Some(Preview::Images(view)) => {
                fm.file_events.retain(|e| match e {
                    Event::FileProgress { path, done, total } if view.remote && view.in_flight.as_deref() == Some(path.as_str()) => {
                        view.progress(path, *done, *total);
                        false
                    }
                    Event::FileRead { path, result } if view.remote && view.in_flight.as_deref() == Some(path.as_str()) => {
                        view.arrived(waker, path, result.clone().map(|(data, _)| data));
                        false
                    }
                    _ => true,
                });
                let mut gone = false;
                for change in &fm.changes {
                    match change {
                        Change::Renamed { side, from, to } if *side == view.side() => view.renamed(from, to),
                        Change::Deleted { side, names } if *side == view.side() => gone |= !view.removed(names),
                        _ => {}
                    }
                }
                if let Some(path) = view.take_request(waker) {
                    if !fm.read_remote(&path) {
                        view.arrived(waker, &path, Err(String::new()));
                    }
                }
                view.poll_decoded();
                for image in view.dropped.drain(..) {
                    let _ = window.drop_image(image);
                }
                if gone {
                    self.close_preview(window);
                }
            }
            None => {}
        }
    }

    /// Back to the panels (the image last seen selected).
    fn close_preview(&mut self, window: &mut Window) {
        match self.preview.take() {
            Some(Preview::Images(mut view)) => {
                if let ImageState::Shown { image, .. } = std::mem::replace(&mut view.state, ImageState::Reading(None)) {
                    view.dropped.push(image);
                }
                for image in view.dropped.drain(..) {
                    let _ = window.drop_image(image);
                }
                if let Some(name) = view.names.get(view.index).cloned() {
                    let panel = self.fm.panel(view.side());
                    panel.selected = std::collections::HashSet::from([name.clone()]);
                    panel.anchor = Some(name);
                }
            }
            Some(Preview::Viewer(_)) | None => {}
        }
        self.fm.uncovered();
    }
}

impl Shell {
    /// Shows the viewer of a file (any size) in tab `index`'s file manager.
    pub(super) fn open_viewer(&mut self, index: usize, remote: bool, path: String, name: String, size: u64, follow: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.tabs.get_mut(index).and_then(|t| t.files.as_mut()) else { return };
        let mut v = Viewer::new(remote, path, name, size);
        // Watched: from its end, following what comes.
        if follow {
            v.follow = true;
            v.at_end = true;
            v.want = Some(Want::Tail);
        }
        view.preview = Some(Preview::Viewer(Box::new(ViewerView { v, find: None, _sub: None, body: Rc::new(Cell::new(Bounds::default())), bar_drag: false })));
        view.fm.covered = true;
        window.focus(&self.focus);
        cx.notify();
    }

    /// Previews the image `names[index]` of `dir`, among the others.
    pub(super) fn open_images(&mut self, index: usize, remote: bool, dir: String, names: Vec<String>, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.tabs.get_mut(index).and_then(|t| t.files.as_mut()) else { return };
        if names.is_empty() {
            return;
        }
        let at = at.min(names.len() - 1);
        if let Some(Preview::Images(old)) = view.preview.take() {
            if let ImageState::Shown { image, .. } = old.state {
                let _ = window.drop_image(image);
            }
        }
        view.preview = Some(Preview::Images(Box::new(ImageView::new(remote, dir, names, at))));
        view.fm.covered = true;
        window.focus(&self.focus);
        cx.notify();
    }

    fn shown_view(&mut self) -> Option<&mut FilesView> {
        let tab = self.tabs.get_mut(self.active)?;
        if !tab.show_files || tab.doc.is_some() || tab.show_diff {
            return None;
        }
        tab.files.as_mut()
    }

    fn preview_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.shown_view() {
            view.close_preview(window);
        }
        window.focus(&self.focus);
        cx.notify();
    }

    fn viewer_mut(&mut self) -> Option<&mut ViewerView> {
        match self.shown_view()?.preview.as_mut()? {
            Preview::Viewer(v) => Some(v),
            Preview::Images(_) => None,
        }
    }

    fn images_mut(&mut self) -> Option<&mut ImageView> {
        match self.shown_view()?.preview.as_mut()? {
            Preview::Images(v) => Some(v),
            Preview::Viewer(_) => None,
        }
    }

    /// Keys for the viewer or the preview in front: true when handled.
    pub(super) fn preview_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let shell_focused = self.focus.is_focused(window);
        if self.menu.is_some() {
            return false;
        }
        let Some(view) = self.shown_view() else { return false };
        if view.fm.dialog.is_some() || view.preview.is_none() {
            return false;
        }
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let cmd = if cfg!(target_os = "macos") { m.platform } else { m.control };
        let plain = !m.modified();
        let side = match view.preview.as_ref() {
            Some(Preview::Images(v)) => v.side(),
            _ => Side::Local,
        };
        match view.preview.as_mut() {
            Some(Preview::Viewer(vv)) => {
                // The search, from anywhere (its field too).
                match k.key.as_str() {
                    "f" if cmd => {
                        self.viewer_find(window, cx);
                        return true;
                    }
                    "g" if cmd => {
                        vv.v.search(!m.shift);
                        cx.notify();
                        return true;
                    }
                    _ => {}
                }
                if !shell_focused {
                    return false;
                }
                let v = &mut vv.v;
                let page = v.rows.saturating_sub(1).max(1) as i64;
                let char_w = MONO_SIZE * 0.6;
                match k.key.as_str() {
                    "up" if plain => v.scroll_lines(-1),
                    "down" if plain => v.scroll_lines(1),
                    "pageup" => v.scroll_lines(-page),
                    "pagedown" => v.scroll_lines(page),
                    "home" => v.jump(0, Align::Next),
                    "up" if cmd => v.jump(0, Align::Next),
                    "end" => {
                        v.at_end = true;
                        v.want = Some(Want::Tail);
                    }
                    "down" if cmd => {
                        v.at_end = true;
                        v.want = Some(Want::Tail);
                    }
                    "left" if plain => v.scroll_x = (v.scroll_x - char_w * 8.).max(0.),
                    "right" if plain => v.scroll_x += char_w * 8.,
                    "escape" => match v.find.as_mut() {
                        Some(f) if f.searching.is_some() => f.searching = None,
                        Some(_) => {
                            v.find = None;
                            vv.find = None;
                            vv._sub = None;
                        }
                        None => self.preview_close(window, cx),
                    },
                    _ => return false,
                }
                cx.notify();
                true
            }
            Some(Preview::Images(iv)) => {
                if !shell_focused {
                    return false;
                }
                let name = iv.name().to_owned();
                match k.key.as_str() {
                    "left" | "up" if plain => iv.go(-1),
                    "right" | "down" if plain => iv.go(1),
                    "escape" | "space" if plain => {
                        self.preview_close(window, cx);
                        return true;
                    }
                    "delete" if plain => view.fm.dialog = Some(Dialog::Delete { side, names: vec![name] }),
                    "backspace" if cmd => view.fm.dialog = Some(Dialog::Delete { side, names: vec![name] }),
                    "f2" => view.fm.dialog = Some(Dialog::Rename { side, from: name.clone(), text: name }),
                    _ => return false,
                }
                cx.notify();
                true
            }
            None => false,
        }
    }

    /// Opens (or focuses) the viewer's search.
    fn viewer_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let Some(vv) = self.viewer_mut() else { return };
        vv.v.open_find();
        if vv.find.is_none() {
            let field = cx.new(|cx| Field::new(t.editor_find, cx));
            let sub = cx.subscribe_in(&field, window, |this, field, ev: &FieldEvent, window, cx| {
                let text = field.read(cx).text().to_owned();
                let Some(vv) = this.viewer_mut() else { return };
                match ev {
                    FieldEvent::Changed => {
                        if let Some(f) = vv.v.find.as_mut() {
                            f.query = text;
                            (f.found, f.missed, f.searching) = (None, false, None);
                        }
                    }
                    FieldEvent::Submit { shift, .. } => vv.v.search(!shift),
                    FieldEvent::Cancel => {
                        match vv.v.find.as_mut() {
                            Some(f) if f.searching.is_some() => f.searching = None,
                            _ => {
                                vv.v.find = None;
                                vv.find = None;
                                vv._sub = None;
                                window.focus(&this.focus);
                            }
                        }
                    }
                    _ => {}
                }
                cx.notify();
            });
            vv.find = Some(field);
            vv._sub = Some(sub);
        }
        if let Some(field) = &vv.find {
            window.focus(&field.read(cx).focus.clone());
        }
        if let Some(f) = vv.v.find.as_mut() {
            f.focus = false;
        }
        cx.notify();
    }

    fn viewer_close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(vv) = self.viewer_mut() {
            vv.v.find = None;
            vv.find = None;
            vv._sub = None;
        }
        window.focus(&self.focus);
        cx.notify();
    }

    /// The viewer or the preview, in the panels' and the queue's place.
    pub(super) fn preview_view(&mut self, index: usize, g: &Glass, t: &'static Strings, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.global::<Look>().theme.clone();
        let scale = window.scale_factor();
        let view = self.tabs.get_mut(index)?.files.as_mut()?;
        match view.preview.as_mut()? {
            Preview::Viewer(vv) => Some(viewer_view(vv, &view.fm, g, &theme, t, cx)),
            Preview::Images(iv) => Some(images_view(iv, g, t, scale, cx)),
        }
    }
}

fn button(g: &Glass, id: impl Into<gpui::ElementId>, label: String, on: bool) -> gpui::Stateful<gpui::Div> {
    let b = div().id(id).px(px(12.)).py(px(5.)).rounded_full().flex_none().cursor_pointer().text_size(px(12.5)).border_1().border_color(g.edge).child(label);
    if on { b.bg(g.accent).text_color(g.on_accent) } else { b.bg(g.hover).hover(|s| s.bg(g.picked)) }
}

fn icon_button(g: &Glass, id: impl Into<gpui::ElementId>, glyph: &'static str, tip: String) -> gpui::Stateful<gpui::Div> {
    div().id(id).size(px(26.)).flex_none().rounded(px(8.)).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(g.hover)).tooltip(super::tree::tooltip(tip)).child(icon(glyph, 14., g.muted))
}

fn head(g: &Glass, name: &str, glyph: &'static str) -> gpui::Div {
    div().flex().items_center().gap(px(10.)).px(px(16.)).h(px(42.)).flex_none().border_b_1().border_color(g.edge).child(icon(glyph, 15., g.accent)).child(div().font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(name.to_owned()))
}

fn status_bar(g: &Glass) -> gpui::Div {
    div().flex().items_center().gap(px(10.)).px(px(14.)).h(px(26.)).flex_none().border_t_1().border_color(g.edge).text_size(px(11.5)).text_color(g.muted)
}

fn viewer_view(vv: &mut ViewerView, fm: &FileManager, g: &Glass, theme: &crate::theme::Theme, t: &'static Strings, cx: &mut Context<Shell>) -> AnyElement {
    let _ = fm;
    let v = &mut vv.v;
    let body_b = vv.body.get();
    let rows = ((f32::from(body_b.size.height) - 6.) / ROW_H).floor().max(1.) as usize;
    v.rows = rows;
    let follow = v.follow;
    let header = head(g, &v.name, "eye")
        .child(div().px(px(7.)).py(px(1.)).rounded(px(6.)).bg(g.muted).text_color(g.panel).text_size(px(11.)).child(t.viewer_read_only))
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(g.muted).child(v.path.clone()))
        .child(button(g, "vw-follow", t.viewer_follow.to_owned(), follow).tooltip(super::tree::tooltip(t.viewer_follow_hint)).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            if let Some(vv) = this.viewer_mut() {
                vv.v.follow = !vv.v.follow;
                if vv.v.follow {
                    vv.v.at_end = true;
                    vv.v.want = Some(Want::Tail);
                }
            }
            cx.notify();
        })))
        .child(icon_button(g, "vw-end", "arrow-down", t.viewer_end.to_owned()).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            if let Some(vv) = this.viewer_mut() {
                vv.v.at_end = true;
                vv.v.want = Some(Want::Tail);
            }
            cx.notify();
        })))
        .child(icon_button(g, "vw-find", "search", t.editor_find.to_owned()).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.viewer_find(window, cx))))
        .when(v.editable, |d| {
            let (remote, path, name) = (v.remote, v.path.clone(), v.name.clone());
            d.child(button(g, "vw-edit", t.files_edit.to_owned(), false).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                let index = this.active;
                this.preview_close(window, cx);
                if remote {
                    this.open_remote_doc(index, &path, &name, None, window, cx);
                } else {
                    this.open_doc_in(index, std::path::Path::new(&path), window, cx);
                }
            })))
        })
        .child(button(g, "vw-close", format!("✕  {}", t.close), false).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.preview_close(window, cx))));

    let error = v.error.clone().map(|e| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .h(px(28.))
            .flex_none()
            .bg(super::with_alpha_hsla(colors::danger(), 0.15))
            .text_size(px(12.5))
            .text_color(colors::danger())
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("⚠  {e}")))
            .child(div().id("vw-error-x").cursor_pointer().child("✕").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(vv) = this.viewer_mut() {
                    vv.v.error = None;
                }
                cx.notify();
            })))
    });

    let size = v.size.max(1);
    let find_bar = match (v.find.as_ref(), vv.find.as_ref()) {
        (Some(f), Some(field)) => {
            let (info, color) = match (f.searching, f.missed) {
                (Some((at, _)), _) => (t.viewer_searching.replace("{p}", &(at * 100 / size).to_string()), g.muted),
                (None, true) => (t.editor_no_match.to_owned(), colors::danger()),
                _ => (String::new(), g.muted),
            };
            let case = f.case;
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .h(px(40.))
                    .flex_none()
                    .border_b_1()
                    .border_color(g.edge)
                    .child(div().w(px(260.)).h(px(28.)).px(px(8.)).rounded(px(8.)).border_1().border_color(g.edge).bg(g.hover).flex().items_center().font_family(crate::ui::pane::mono_font()).text_size(px(12.5)).child(field.clone()))
                    .child(button(g, "vw-prev", "↑".into(), false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(vv) = this.viewer_mut() {
                            vv.v.search(false);
                        }
                        cx.notify();
                    })))
                    .child(button(g, "vw-next", "↓".into(), false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(vv) = this.viewer_mut() {
                            vv.v.search(true);
                        }
                        cx.notify();
                    })))
                    .child(button(g, "vw-case", "Aa".into(), case).tooltip(super::tree::tooltip(t.editor_case)).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(f) = this.viewer_mut().and_then(|vv| vv.v.find.as_mut()) {
                            f.case = !f.case;
                            (f.found, f.missed, f.searching) = (None, false, None);
                        }
                        cx.notify();
                    })))
                    .child(div().text_size(px(12.)).text_color(color).child(info))
                    .child(div().flex_1())
                    .child(icon_button(g, "vw-find-x", "x", t.close.to_owned()).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.viewer_close_find(window, cx)))),
            )
        }
        _ => None,
    };

    // The lines on screen.
    let kinds = [Kind::Text, Kind::Comment, Kind::Str, Kind::Number, Kind::Keyword, Kind::Key, Kind::Tag].map(|k| {
        hsla(match k {
            Kind::Text => theme.text,
            Kind::Comment => theme.text_muted,
            Kind::Str => theme.ansi[2],
            Kind::Number => theme.ansi[3],
            Kind::Keyword => theme.ansi[5],
            Kind::Key => theme.ansi[4],
            Kind::Tag => theme.ansi[6],
        })
    });
    let kind_color = |k: Kind| match k {
        Kind::Text => kinds[0],
        Kind::Comment => kinds[1],
        Kind::Str => kinds[2],
        Kind::Number => kinds[3],
        Kind::Keyword => kinds[4],
        Kind::Key => kinds[5],
        Kind::Tag => kinds[6],
    };
    let found = v.find.as_ref().and_then(|f| f.found);
    let scroll_x = v.scroll_x;
    let lines: Vec<AnyElement> = if v.loaded {
        v.visible(rows)
            .into_iter()
            .enumerate()
            .map(|(k, (at, bytes))| {
                let text = String::from_utf8_lossy(&bytes[..bytes.len().min(files::viewer::LINE_MAX)]).into_owned();
                // The match shown, else the colors.
                let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
                let mut matched = false;
                if let Some((a, b)) = found.filter(|(a, _)| *a >= at && *a <= at + text.len() as u64) {
                    let (from, to) = ((a - at) as usize, ((b - at) as usize).min(text.len()));
                    if from < to && text.is_char_boundary(from) && text.is_char_boundary(to) {
                        highlights.push((from..to, HighlightStyle { background_color: Some(super::with_alpha_hsla(g.accent, 0.45)), ..Default::default() }));
                        matched = true;
                    }
                }
                if !matched {
                    highlights = codetext::spans(&text, v.syntax).into_iter().filter(|(r, k)| *k != Kind::Text && !r.is_empty()).map(|(r, k)| (r, HighlightStyle { color: Some(kind_color(k)), ..Default::default() })).collect();
                }
                let line = text.clone();
                let shown = if text.is_empty() { " ".to_owned() } else { text };
                div()
                    .id(("vw-line", k))
                    .h(px(ROW_H))
                    .w_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            let t = this.config.settings.language.strings();
                            let item = Entry::Item { label: t.viewer_copy_line.to_owned(), hint: String::new(), enabled: true, action: PaneAction::Files(FilesAct::CopyPath(line.clone())), checked: None, mono: false };
                            this.menu = Some(Menu::new(ev.position, vec![item]));
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(div().flex_none().ml(px(-scroll_x)).whitespace_nowrap().child(StyledText::new(shown).with_highlights(highlights)))
                    .into_any_element()
            })
            .collect()
    } else {
        Vec::new()
    };

    // The scroll bar: the place in the file (drag to go anywhere).
    let bar_h = f32::from(body_b.size.height);
    let thumb_h = 28_f32.min(bar_h);
    let fraction = if v.size > 0 { v.top as f64 / v.size as f64 } else { 0. };
    let thumb_y = fraction as f32 * (bar_h - thumb_h).max(0.);
    let dragging = vv.bar_drag;
    let jump_to = move |this: &mut Shell, y: Pixels| {
        let Some(vv) = this.viewer_mut() else { return };
        let b = vv.body.get();
        let h = f32::from(b.size.height);
        let fraction = ((f32::from(y - b.origin.y) - thumb_h / 2.) / (h - thumb_h).max(1.)).clamp(0., 1.) as f64;
        vv.v.follow = false;
        let size = vv.v.size;
        vv.v.jump((fraction * size as f64) as u64, Align::Next);
    };
    let scrollbar = div()
        .id("vw-bar")
        .absolute()
        .top_0()
        .right_0()
        .w(px(BAR_W))
        .h_full()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if let Some(vv) = this.viewer_mut() {
                    vv.bar_drag = true;
                }
                jump_to(this, ev.position.y);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .child(div().absolute().left(px(2.)).top(px(thumb_y)).w(px(BAR_W - 4.)).h(px(thumb_h)).rounded(px(4.)).bg(super::with_alpha_hsla(g.muted, if dragging { 0.8 } else { 0.4 })).hover(|s| s.bg(super::with_alpha_hsla(g.muted, 0.8))));

    let body_cell = vv.body.clone();
    let loading = !v.loaded;
    let body = div()
        .id("vw-body")
        .flex_1()
        .min_h_0()
        .relative()
        .overflow_hidden()
        .font_family(crate::ui::pane::mono_font())
        .text_size(px(MONO_SIZE))
        .text_color(g.text)
        .child(canvas(move |b, _, _| body_cell.set(b), |_, _, _, _| {}).absolute().size_full())
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _: &MouseDownEvent, window, cx| {
                window.focus(&this.focus);
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
            let held = this.viewer_mut().is_some_and(|vv| vv.bar_drag);
            if held && ev.pressed_button == Some(MouseButton::Left) {
                jump_to(this, ev.position.y);
                cx.notify();
            } else if held {
                if let Some(vv) = this.viewer_mut() {
                    vv.bar_drag = false;
                }
                cx.notify();
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if let Some(vv) = this.viewer_mut() {
                    vv.bar_drag = false;
                }
                cx.notify();
            }),
        )
        .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
            let Some(vv) = this.viewer_mut() else { return };
            let delta = ev.delta.pixel_delta(px(ROW_H));
            let (mut dx, mut dy) = (f32::from(delta.x), f32::from(delta.y));
            // Shift and a wheel that only turns up and down: sideways.
            if ev.modifiers.shift && dx == 0. {
                (dx, dy) = (dy, 0.);
            }
            if dy != 0. {
                // Whole lines; the rest is kept for the next turn of the wheel.
                vv.v.wheel -= dy / ROW_H;
                let lines = vv.v.wheel.trunc();
                if lines != 0. {
                    vv.v.wheel -= lines;
                    vv.v.scroll_lines(lines as i64);
                    vv.v.follow &= lines > 0.;
                }
            }
            vv.v.scroll_x = (vv.v.scroll_x - dx).max(0.);
            cx.notify();
        }))
        .when(loading, |d| d.child(div().size_full().flex().items_center().justify_center().font_family(crate::ui::ui_font()).text_color(g.muted).child(t.files_loading)))
        .child(div().absolute().top(px(6.)).left(px(10.)).right(px(BAR_W)).flex().flex_col().children(lines))
        .child(scrollbar);

    let percent = (v.top * 100).checked_div(v.size).unwrap_or(0);
    let syntax = if v.syntax.name.is_empty() { t.editor_plain } else { v.syntax.name };
    let status = status_bar(g)
        .when(follow, |d| d.child(div().text_color(hsla(theme.ansi[2])).child(format!("●  {}", t.viewer_following))))
        .child(div().flex_1())
        .child(format!("{percent} %    {}    {syntax}", files::format_size(v.size, t)));

    div().size_full().flex().flex_col().child(header).children(error).children(find_bar).child(body).child(status).into_any_element()
}

fn images_view(iv: &mut ImageView, g: &Glass, t: &'static Strings, scale: f32, cx: &mut Context<Shell>) -> AnyElement {
    let shown = matches!(iv.state, ImageState::Shown { .. });
    let several = iv.names.len() > 1;
    let fitted = iv.zoom.is_none();
    let actual = iv.zoom == Some(1.0);
    let header = head(g, iv.name(), "image")
        .when(several, |d| d.child(div().text_size(px(12.)).text_color(g.muted).child(format!("{} / {}", iv.index + 1, iv.names.len()))))
        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(g.muted).child(iv.dir.clone()))
        .when(shown, |d| {
            d.child(button(g, "im-1-1", "1:1".into(), actual).tooltip(super::tree::tooltip(t.image_actual)).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(iv) = this.images_mut() {
                    iv.zoom = Some(1.0);
                    iv.offset = Point::default();
                }
                cx.notify();
            })))
            .child(button(g, "im-fit", t.image_fit.to_owned(), fitted).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(iv) = this.images_mut() {
                    iv.zoom = None;
                    iv.offset = Point::default();
                }
                cx.notify();
            })))
        })
        .when(several, |d| {
            d.child(button(g, "im-prev", "‹".into(), false).tooltip(super::tree::tooltip(t.image_prev)).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(iv) = this.images_mut() {
                    iv.go(-1);
                }
                cx.notify();
            })))
            .child(button(g, "im-next", "›".into(), false).tooltip(super::tree::tooltip(t.image_next)).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(iv) = this.images_mut() {
                    iv.go(1);
                }
                cx.notify();
            })))
        })
        .child(button(g, "im-rename", t.rename.to_owned(), false).tooltip(super::tree::tooltip("F2")).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            if let Some(view) = this.shown_view()
                && let Some(Preview::Images(iv)) = view.preview.as_ref()
            {
                let (side, name) = (iv.side(), iv.name().to_owned());
                view.fm.dialog = Some(Dialog::Rename { side, from: name.clone(), text: name });
            }
            cx.notify();
        })))
        .child(button(g, "im-delete", t.delete.to_owned(), false).tooltip(super::tree::tooltip(if cfg!(target_os = "macos") { "⌘ ⌫" } else { "Suppr" })).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            if let Some(view) = this.shown_view()
                && let Some(Preview::Images(iv)) = view.preview.as_ref()
            {
                let (side, name) = (iv.side(), iv.name().to_owned());
                view.fm.dialog = Some(Dialog::Delete { side, names: vec![name] });
            }
            cx.notify();
        })))
        .child(button(g, "im-close", format!("✕  {}", t.close), false).on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.preview_close(window, cx))));

    let mut status = files::format_size(iv.bytes, t);
    let fit = iv.fit(scale);
    let content: AnyElement = match &iv.state {
        ImageState::Reading(progress) => {
            let text = match progress {
                Some((done, total)) if *total > 0 => format!("{}  {} %", t.files_loading, done * 100 / total),
                _ => t.files_loading.to_owned(),
            };
            div().size_full().flex().items_center().justify_center().text_color(g.muted).child(text).into_any_element()
        }
        ImageState::Decoding(_) => div().size_full().flex().items_center().justify_center().text_color(g.muted).child(t.files_loading).into_any_element(),
        ImageState::Failed(e) => {
            let text = if e.is_empty() { t.image_unreadable.to_owned() } else { format!("{}\n{e}", t.image_unreadable) };
            div().size_full().flex().items_center().justify_center().text_color(colors::danger()).child(text).into_any_element()
        }
        ImageState::Shown { image, size } => {
            let ((nw, nh), fit) = fit.unwrap_or(((size[0] as f32, size[1] as f32), 1.));
            let zoom = iv.zoom.unwrap_or(fit);
            let (w, h) = (nw * zoom, nh * zoom);
            let body = iv.body.get();
            let (bw, bh) = (f32::from(body.size.width), f32::from(body.size.height));
            // Not moved away from the pane: centered when it fits, its edges kept at the pane's otherwise.
            let slack = (((w - bw) / 2.).max(0.), ((h - bh) / 2.).max(0.));
            iv.offset = point(px(f32::from(iv.offset.x).clamp(-slack.0, slack.0)), px(f32::from(iv.offset.y).clamp(-slack.1, slack.1)));
            let (x, y) = ((bw - w) / 2. + f32::from(iv.offset.x), (bh - h) / 2. + f32::from(iv.offset.y));
            status = format!("{} × {}    {} %    {status}", size[0], size[1], (zoom * 100.).round());
            let bigger = w > bw || h > bh;
            let held = iv.drag.is_some();
            img(image.clone()).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).object_fit(ObjectFit::Fill).when(bigger, |d| if held { d.cursor_grabbing() } else { d.cursor_grab() }).into_any_element()
        }
    };

    let body_cell = iv.body.clone();
    let body = div()
        .id("im-body")
        .flex_1()
        .min_h_0()
        .relative()
        .overflow_hidden()
        .child(canvas(move |b, _, _| body_cell.set(b), |_, _, _, _| {}).absolute().size_full())
        .child(content)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                window.focus(&this.focus);
                let Some(iv) = this.images_mut() else { return };
                if ev.click_count == 2 {
                    // 1:1, or fitted again.
                    if let Some((_, fit)) = iv.fit(scale) {
                        let zoom = iv.zoom.unwrap_or(fit);
                        let target = if iv.zoom.is_none() || (zoom - fit).abs() < 0.001 { 1.0 } else { fit };
                        iv.zoom_to(target, ev.position, scale);
                    }
                } else {
                    iv.drag = Some(ev.position);
                }
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
            let Some(iv) = this.images_mut() else { return };
            let Some(last) = iv.drag else { return };
            if ev.pressed_button != Some(MouseButton::Left) {
                iv.drag = None;
                cx.notify();
                return;
            }
            iv.offset = iv.offset + (ev.position - last);
            iv.drag = Some(ev.position);
            cx.notify();
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if let Some(iv) = this.images_mut() {
                    iv.drag = None;
                }
                cx.notify();
            }),
        )
        .on_scroll_wheel(cx.listener(move |this, ev: &ScrollWheelEvent, _, cx| {
            let Some(iv) = this.images_mut() else { return };
            let delta = ev.delta.pixel_delta(px(ROW_H));
            let cmd = if cfg!(target_os = "macos") { ev.modifiers.platform } else { ev.modifiers.control };
            if cmd {
                // ⌘ + wheel: zoom around the pointer.
                if let Some((_, fit)) = iv.fit(scale) {
                    let zoom = iv.zoom.unwrap_or(fit);
                    iv.zoom_to(zoom * (f32::from(delta.y) / 200.).exp(), ev.position, scale);
                }
            } else {
                iv.offset = iv.offset + delta;
            }
            cx.notify();
        }));

    let status = status_bar(g).child(t.image_hint).child(div().flex_1()).child(status);
    div().size_full().flex().flex_col().child(header).child(body).child(status).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_shows_the_next() {
        let names = ["a.png", "b.png", "c.png"].map(String::from).to_vec();
        let mut v = ImageView::new(false, "/x".into(), names, 2);
        v.renamed("c.png", "d.png");
        assert_eq!(v.name(), "d.png");
        assert!(v.removed(&["d.png".into()]));
        assert_eq!(v.name(), "b.png");
        assert!(v.removed(&["a.png".into()]));
        assert_eq!(v.name(), "b.png");
        assert!(!v.removed(&["b.png".into()]));
    }

    #[test]
    fn decodes_and_shrinks() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(300, 100, image::Rgba([255, 0, 0, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let (bgra, size) = decode(png.get_ref(), 150).unwrap();
        assert_eq!(size, [300, 100]);
        assert_eq!(bgra.dimensions(), (150, 50));
        // Red, in GPUI's order.
        assert_eq!(bgra.get_pixel(0, 0).0, [0, 0, 255, 255]);
        assert!(decode(b"not an image", 150).is_err());
    }
}
