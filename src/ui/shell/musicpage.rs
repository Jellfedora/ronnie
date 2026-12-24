//! The music: the library's page (home, albums, artists, liked songs, playlists, search; an album, an
//! artist or a playlist opened, played from any song), its places in the island with the radio and its
//! genres, and the card of the song playing at the bottom of the island. As egui's (app/music.rs and
//! app/library.rs); the data is in musicdata.rs.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{AnyElement, Bounds, ClickEvent, Context, Entity, FontWeight, Hsla, MouseButton, MouseDownEvent, Pixels, Point, RenderImage, ScrollHandle, ScrollWheelEvent, SharedString, Subscription, Window, anchored, canvas, deferred, div, img, point, prelude::*, px};

use super::musicdata::{COVER, COVER_BIG, LibPage, MusicData, PlaylistEdit, Station, View, configured_server, nav_entries, nav_section, shuffle};
use super::trackpage::{line, text};
use super::{Page, Shared, Shell, glass_panel};
use crate::i18n::Strings;
use crate::subsonic::{Album, AlbumOrder, Song};
use super::with_alpha_hsla;
use crate::ui::colors::Glass;
use crate::ui::field::{Field, FieldEvent};
use crate::ui::icons::icon;

/// A card is at least that wide: as many as fit on a line, then stretched to fill it.
const CARD_W: f32 = 132.0;
const CARD_GAP: f32 = 16.0;
/// The same for the small ones of the home page (the cover beside the name), and how high they are.
const TILE_W: f32 = 210.0;
const TILE_GAP: f32 = 10.0;
const TILE_H: f32 = 60.0;

/// How many cards at least `least` wide go on a line `wide`, and how wide each is then.
fn columns(wide: f32, least: f32, gap: f32) -> (usize, f32) {
    let n = ((wide + gap) / (least + gap)).floor().max(1.);
    (n as usize, ((wide - gap * (n - 1.)) / n).floor().max(60.))
}
const ORDERS: [AlbumOrder; 7] = [AlbumOrder::Newest, AlbumOrder::Recent, AlbumOrder::Frequent, AlbumOrder::Random, AlbumOrder::ByName, AlbumOrder::ByArtist, AlbumOrder::Starred];

/// What the place in the song is dragged by: the card's bar, or the rim of Obsidienne's record.
#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Bar,
    Rim,
}

/// What a click asks.
#[derive(Clone)]
pub(super) enum MusicAct {
    Go(View),
    Back,
    Reload,
    /// Plays these songs, from that one, as a radio of that name.
    Play(Rc<Vec<Song>>, usize, String),
    Shuffle(Rc<Vec<Song>>, String),
    PlayAlbum(Album),
    Like(Song, bool),
    LikeAlbum(Album, bool),
    /// A radio picked in the list of genres (and the liked song it starts with).
    Radio(Station, Option<Song>),
    /// The list of genres opened there, or closed.
    Picker(Option<Point<Pixels>>),
    PickerLiked,
    Previous,
    Toggle,
    Next,
    Stop,
    LikeCurrent,
    /// The song playing's album, in the page.
    OpenAlbum(String),
    /// The play queue opened there, or closed.
    Queue(Option<Point<Pixels>>),
    /// The list of Cast devices opened there, or closed.
    Cast(Option<Point<Pixels>>),
    /// The music sent to that device (None: this computer).
    CastTo(Option<crate::cast::Device>),
    /// The `k`th song coming played now.
    QueueJump(usize),
    QueueRemove(usize),
    /// The list of playlists to add these songs to, opened there, or closed.
    AddMenu(Option<(Point<Pixels>, Rc<Vec<Song>>)>),
    /// The songs of the list open added to that playlist (its id, its name).
    AddTo(String, String),
    /// A name asked for a new playlist (of the songs of the list open, if open), or for a playlist
    /// renamed (its id, its name now); None: no longer.
    Naming(Option<Naming>),
    /// A playlist deleted (its id, its name): a first click asks, the second deletes.
    DeletePlaylist(String, String),
    /// The song at that place taken out of the playlist.
    RemoveFromPlaylist(String, usize),
    /// A song of the playlist moved from a place to another.
    MoveInPlaylist(String, usize, usize),
    /// The song's words shown there, or closed.
    Lyrics(Option<Point<Pixels>>),
    /// The song moved there (ms): a line of its words clicked.
    SeekTo(u64),
    /// Its songs there twice taken out.
    Dedupe(String),
}

/// What the name field is for.
#[derive(Clone, PartialEq)]
pub(super) enum Naming {
    Create,
    Rename(String),
}

/// The page's state in this window.
pub(super) struct MusicUi {
    search: Entity<Field>,
    _search_sub: Subscription,
    /// The list of genres open, where.
    picker: Option<Point<Pixels>>,
    /// The list of Cast devices, where it opened.
    cast: Option<Point<Pixels>>,
    /// The play queue open, where.
    queue: Option<Point<Pixels>>,
    /// The words of the song open, where.
    lyrics: Option<Point<Pixels>>,
    lyrics_scroll: ScrollHandle,
    /// The line last scrolled to (the song's id, the line): scrolled again only when it changes.
    lyrics_line: Rc<std::cell::RefCell<(String, Option<usize>)>>,
    /// Its liked songs unfolded.
    picker_liked: bool,
    scroll: ScrollHandle,
    /// Where the card's progress bar is (for a click or a drag on it).
    bar: Rc<Cell<Bounds<Pixels>>>,
    /// Where Obsidienne's record is (its rim is taken too).
    disc: Rc<Cell<Bounds<Pixels>>>,
    /// The place in the song being dragged, by what.
    scrubbing: Option<Grip>,
    /// The list of playlists to add songs to, where, and the songs.
    add_menu: Option<(Point<Pixels>, Rc<Vec<Song>>)>,
    /// A playlist's name being typed, and what for.
    name: Entity<Field>,
    _name_sub: Subscription,
    naming: Option<Naming>,
    /// A playlist's deletion asked once (its id), and when.
    deleting: Option<(String, std::time::Instant)>,
}

fn music(cx: &gpui::App) -> &MusicData {
    &cx.global::<Shared>().music
}

fn music_mut(cx: &mut gpui::App) -> (&mut MusicData, crate::waker::Waker) {
    let shared = cx.global_mut::<Shared>();
    let waker = shared.waker.clone();
    (&mut shared.music, waker)
}

/// "47 min", "1 h 12".
pub(super) fn total(secs: u32) -> String {
    let minutes = (secs + 30) / 60;
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02}", minutes / 60, minutes % 60) }
}

/// The rows of a list to make: those seen, and a few around.
fn rows_seen(top: f32, high: f32, row: f32, count: usize) -> (usize, usize) {
    const MORE: usize = 6;
    let from = ((top.max(0.) / row) as usize).saturating_sub(MORE).min(count);
    (from, (((top.max(0.) + high) / row).ceil() as usize + MORE).clamp(from, count))
}

fn clock(secs: f32) -> String {
    let secs = secs.max(0.0) as u32;
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn order_label(order: AlbumOrder, t: &Strings) -> &'static str {
    match order {
        AlbumOrder::Newest => t.lib_newest,
        AlbumOrder::Recent => t.lib_recent,
        AlbumOrder::Frequent => t.lib_frequent,
        AlbumOrder::Random => t.lib_random,
        AlbumOrder::ByName => t.lib_by_name,
        AlbumOrder::ByArtist => t.lib_by_artist,
        AlbumOrder::Starred => t.music_liked,
    }
}

fn station_name(station: Option<&Station>, t: &Strings) -> String {
    match station {
        Some(Station::Genre(Some(genre))) => genre.clone(),
        Some(Station::Liked) => format!("♥ {}", t.music_liked),
        Some(Station::Album { name, .. } | Station::List(name)) => name.clone(),
        Some(Station::Similar(artist)) => t.music_similar.replace("{artist}", artist),
        _ => t.music_all_genres.to_owned(),
    }
}

/// A cover `size` px wide (round `radius`), or its place (a note) until it is there.
pub(super) fn cover(g: &Glass, image: Option<Arc<RenderImage>>, size: f32, radius: f32) -> AnyElement {
    match image {
        Some(image) => img(image).size(px(size)).flex_none().rounded(px(radius)).into_any_element(),
        None => div().size(px(size)).flex_none().rounded(px(radius)).bg(g.hover).flex().items_center().justify_center().child(icon("music", (size * 0.3).max(12.), with_alpha_hsla(g.muted, 0.6))).into_any_element(),
    }
}

impl Shell {
    pub(super) fn ensure_music_ui(&mut self, cx: &mut Context<Self>) {
        if self.music_ui.is_some() {
            return;
        }
        let t = self.config.settings.language.strings();
        let hint = t.lib_search_hint.replace("{key}", &self.config.settings.shortcuts.find_text.label());
        let search = cx.new(|cx| Field::new(hint, cx));
        let sub = cx.subscribe(&search, |this: &mut Self, field, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit { .. } => {
                let query = field.read(cx).text().trim().to_owned();
                if !query.is_empty() {
                    // Searched again: asked again.
                    music_mut(cx).0.lib.pages.remove(&View::Search(query.clone()));
                    this.music_go(View::Search(query), cx);
                }
            }
            _ => cx.notify(),
        });
        let name = cx.new(|cx| Field::new(t.music_pl_name_hint, cx));
        let name_sub = cx.subscribe(&name, |this: &mut Self, field, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit { .. } => {
                let text = field.read(cx).text().trim().to_owned();
                this.playlist_named(text, cx);
            }
            FieldEvent::Cancel => {
                if let Some(ui) = this.music_ui.as_mut() {
                    ui.naming = None;
                }
                cx.notify();
            }
            _ => cx.notify(),
        });
        self.music_ui = Some(MusicUi { search, _search_sub: sub, picker: None, cast: None, queue: None, lyrics: None, lyrics_scroll: ScrollHandle::new(), lyrics_line: Rc::default(), picker_liked: false, scroll: ScrollHandle::new(), bar: Rc::new(Cell::new(Bounds::default())), disc: Rc::default(), scrubbing: None, add_menu: None, name, _name_sub: name_sub, naming: None, deleting: None });
    }

    /// The name typed (Enter): the playlist made, or renamed.
    fn playlist_named(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(ui) = self.music_ui.as_mut() else { return };
        let Some(naming) = ui.naming.take() else { return };
        if name.is_empty() {
            ui.naming = Some(naming);
            return;
        }
        let edit = match naming {
            Naming::Create => {
                let songs = ui.add_menu.take().map(|(_, songs)| (*songs).clone()).unwrap_or_default();
                PlaylistEdit::Create { name, songs }
            }
            Naming::Rename(id) => PlaylistEdit::Rename { id, name },
        };
        music_mut(cx).0.lib.edit(edit);
        cx.notify();
    }

    /// The music page shown, on `view` if given (the server taken again from the settings: it may have changed).
    pub(super) fn open_music(&mut self, view: Option<View>, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Some(Page::Notes) {
            cx.global_mut::<Shared>().notes.flush();
        }
        self.ensure_music_ui(cx);
        let server = configured_server(&self.config.settings);
        music_mut(cx).0.lib.open(server, view);
        self.page = Some(Page::Music);
        window.focus(&self.focus);
        cx.notify();
    }

    /// The search field in focus (the "find" shortcut on the page).
    pub(super) fn music_focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_music_ui(cx);
        if let Some(ui) = &self.music_ui {
            let focus = ui.search.read(cx).focus.clone();
            window.focus(&focus);
        }
    }

    fn music_go(&mut self, view: View, cx: &mut Context<Self>) {
        music_mut(cx).0.lib.go(view);
        if let Some(ui) = &self.music_ui {
            ui.scroll.set_offset(point(px(0.), px(0.)));
        }
        cx.notify();
    }

    /// What arrived for the radio and the library, the media keys' asks, the system's player told. Each frame.
    pub(super) fn music_poll(&mut self, cx: &mut Context<Self>) {
        let t = self.config.settings.language.strings();
        let volume = self.config.settings.subsonic.volume;
        let server = configured_server(&self.config.settings);
        let (m, waker) = music_mut(cx);
        let keys = m.keys.get_or_insert_with(|| crate::media_keys::MediaKeys::new(&waker, None));
        for command in keys.commands() {
            m.player.command(command, volume);
            if matches!(command, crate::media_keys::Command::Seek(_)) {
                keys.moved();
            }
        }
        m.player.tick(&waker, volume, t);
        // Playing from the card with the page never opened: its covers.
        if m.lib.needs_server() && m.player.playing() {
            m.lib.open(server, None);
        }
        m.lib.poll(&waker, t);
        let told = std::mem::take(&mut m.lib.told);
        let now = if m.player.playing() { m.player.now_playing() } else { None };
        if m.player.playing() && now.is_none() {
            // Between two songs: shown as it was.
        } else {
            keys.show(now);
        }
        for (ok, text) in told {
            if ok {
                self.notice(true, text, String::new(), None, true);
            } else {
                self.notice(false, t.music_pl_failed.to_owned(), text, None, true);
            }
        }
    }

    pub(super) fn music_act(&mut self, act: MusicAct, window: &mut Window, cx: &mut Context<Self>) {
        let server = configured_server(&self.config.settings);
        let volume = self.config.settings.subsonic.volume;
        match act {
            MusicAct::Go(view) => {
                if self.page != Some(Page::Music) {
                    self.open_music(Some(view), window, cx);
                } else {
                    self.music_go(view, cx);
                }
            }
            MusicAct::Back => {
                let lib = &mut music_mut(cx).0.lib;
                if let Some(view) = lib.back.pop() {
                    lib.view = view;
                }
            }
            MusicAct::Reload => {
                let lib = &mut music_mut(cx).0.lib;
                let view = lib.view.clone();
                lib.pages.remove(&view);
            }
            MusicAct::Play(songs, from, name) => {
                let songs = songs.iter().skip(from).cloned().collect();
                music_mut(cx).0.player.start(server, Station::List(name), songs);
            }
            MusicAct::Shuffle(songs, name) => {
                let mut songs = (*songs).clone();
                shuffle(&mut songs);
                music_mut(cx).0.player.start(server, Station::List(name), songs);
            }
            MusicAct::PlayAlbum(album) => music_mut(cx).0.player.start(server, Station::Album { id: album.id, name: album.name }, Vec::new()),
            MusicAct::Like(song, on) => {
                let (m, waker) = music_mut(cx);
                m.lib.set_liked(&song.id, on);
                m.player.like(&waker, song, on);
            }
            MusicAct::LikeAlbum(album, on) => {
                let lib = &mut music_mut(cx).0.lib;
                lib.set_album_liked(&album.id, on);
                if let Some(server) = lib.server.clone() {
                    std::thread::spawn(move || {
                        if let Err(e) = server.like_album(&album.id, on) {
                            crate::log::error(&format!("music: like album: {e:?}"));
                        }
                    });
                }
            }
            MusicAct::Radio(station, first) => {
                if let Some(ui) = self.music_ui.as_mut() {
                    ui.picker = None;
                }
                music_mut(cx).0.player.start(server, station, first.into_iter().collect());
            }
            MusicAct::Picker(at) => {
                self.ensure_music_ui(cx);
                if at.is_some() {
                    let (m, waker) = music_mut(cx);
                    m.player.load_genres(&waker, server);
                    m.player.load_liked(&waker);
                }
                if let Some(ui) = self.music_ui.as_mut() {
                    ui.picker = at;
                    ui.picker_liked = false;
                }
            }
            MusicAct::PickerLiked => {
                if let Some(ui) = self.music_ui.as_mut() {
                    ui.picker_liked = !ui.picker_liked;
                }
            }
            MusicAct::Previous => music_mut(cx).0.player.previous(volume),
            MusicAct::Toggle => music_mut(cx).0.player.toggle_pause(),
            MusicAct::Next => music_mut(cx).0.player.skip(volume),
            MusicAct::Stop => music_mut(cx).0.player.stop(),
            MusicAct::LikeCurrent => {
                let (m, waker) = music_mut(cx);
                if let Some((id, on)) = m.player.toggle_like(&waker) {
                    m.lib.set_liked(&id, on);
                }
            }
            MusicAct::OpenAlbum(id) => self.open_music(Some(View::Album(id)), window, cx),
            MusicAct::Queue(at) => {
                self.ensure_music_ui(cx);
                if let Some(ui) = self.music_ui.as_mut() {
                    ui.queue = at;
                    ui.picker = None;
                }
            }
            MusicAct::Cast(at) => {
                self.ensure_music_ui(cx);
                if at.is_some() {
                    let (m, waker) = music_mut(cx);
                    m.player.find_devices(&waker);
                }
                if let Some(ui) = self.music_ui.as_mut() {
                    ui.cast = at;
                    ui.picker = None;
                    ui.queue = None;
                }
            }
            MusicAct::CastTo(device) => {
                if let Some(ui) = self.music_ui.as_mut() {
                    ui.cast = None;
                }
                let (m, waker) = music_mut(cx);
                m.player.cast(device, &waker);
            }
            MusicAct::QueueJump(k) => music_mut(cx).0.player.jump(k, volume),
            MusicAct::QueueRemove(k) => music_mut(cx).0.player.remove_upcoming(k),
            MusicAct::AddMenu(menu) => {
                self.ensure_music_ui(cx);
                if menu.is_some() {
                    // The playlists, to pick one.
                    let (m, waker) = music_mut(cx);
                    if !m.lib.pages.contains_key(&View::Playlists) && !m.lib.editing() {
                        m.lib.load(&waker, View::Playlists);
                    }
                }
                if let Some(ui) = self.music_ui.as_mut() {
                    ui.add_menu = menu;
                    ui.naming = None;
                    ui.picker = None;
                    ui.queue = None;
                }
            }
            MusicAct::AddTo(id, name) => {
                let songs = self.music_ui.as_mut().and_then(|u| u.add_menu.take()).map(|(_, s)| (*s).clone()).unwrap_or_default();
                if !songs.is_empty() {
                    music_mut(cx).0.lib.edit(PlaylistEdit::Add { id, name, songs });
                }
            }
            MusicAct::Naming(naming) => {
                self.ensure_music_ui(cx);
                if let Some(ui) = self.music_ui.as_mut() {
                    let text = match &naming {
                        Some(Naming::Rename(id)) => match music(cx).lib.pages.get(&View::Playlist(id.clone())) {
                            Some(Ok(LibPage::Playlist(p, _))) => p.name.clone(),
                            _ => String::new(),
                        },
                        _ => String::new(),
                    };
                    let field = ui.name.clone();
                    let focus = field.read(cx).focus.clone();
                    field.update(cx, |f, cx| {
                        let len = text.len();
                        f.set_text(text, cx);
                        f.select_range(0..len);
                    });
                    if let Some(ui) = self.music_ui.as_mut() {
                        ui.naming = naming.clone();
                    }
                    if naming.is_some() {
                        window.focus(&focus);
                    }
                }
            }
            MusicAct::DeletePlaylist(id, name) => {
                let Some(ui) = self.music_ui.as_mut() else { return };
                if ui.deleting.as_ref().is_some_and(|(d, at)| *d == id && at.elapsed() < Duration::from_secs(4)) {
                    ui.deleting = None;
                    music_mut(cx).0.lib.edit(PlaylistEdit::Delete { id, name });
                } else {
                    ui.deleting = Some((id, std::time::Instant::now()));
                    cx.global::<Shared>().waker.request_repaint_after(Duration::from_millis(4050));
                }
            }
            MusicAct::RemoveFromPlaylist(id, index) => music_mut(cx).0.lib.edit(PlaylistEdit::Remove { id, index }),
            MusicAct::MoveInPlaylist(id, from, to) => music_mut(cx).0.lib.move_song(&id, from, to),
            MusicAct::Lyrics(at) => {
                self.ensure_music_ui(cx);
                if let Some(ui) = self.music_ui.as_mut() {
                    ui.lyrics = at;
                    ui.queue = None;
                    ui.picker = None;
                    *ui.lyrics_line.borrow_mut() = Default::default();
                }
            }
            MusicAct::SeekTo(ms) => {
                let (m, _) = music_mut(cx);
                m.player.seek(Duration::from_millis(ms));
                if let Some(keys) = m.keys.as_mut() {
                    keys.moved();
                }
            }
            MusicAct::Dedupe(id) => {
                let t = self.config.settings.language.strings();
                music_mut(cx).0.lib.dedupe(&id, t);
            }
        }
        cx.notify();
    }

    /// What Claude asks of the player (`ronnie music …`): done, and what plays then told.
    pub(super) fn music_ask(&mut self, act: &crate::drive::MusicAsk, cx: &mut Context<Self>) -> Result<String, String> {
        use crate::drive::MusicAsk;
        let server = configured_server(&self.config.settings);
        if server.is_none() {
            return Err("no music server is set in Ronnie (Settings › Music)".into());
        }
        let volume = self.config.settings.subsonic.volume;
        let player = &mut music_mut(cx).0.player;
        match act.clone() {
            MusicAsk::Status => {}
            MusicAsk::Play { name, mut songs, shuffle: mix } => {
                if songs.is_empty() {
                    return Err("no song to play".into());
                }
                if mix {
                    shuffle(&mut songs);
                }
                player.start(server, Station::List(name), songs);
            }
            MusicAsk::Album { id, name } => player.start(server, Station::Album { id, name }, Vec::new()),
            MusicAsk::Radio { genre } => player.start(server, Station::Genre(genre), Vec::new()),
            MusicAsk::Liked => player.start(server, Station::Liked, Vec::new()),
            MusicAsk::Queue { songs } => player.enqueue(server, songs),
            MusicAsk::Toggle => player.toggle_pause(),
            MusicAsk::Pause => {
                if player.playing() && !player.paused {
                    player.toggle_pause();
                }
            }
            MusicAsk::Resume => {
                if player.paused {
                    player.toggle_pause();
                }
            }
            MusicAsk::Next => player.skip(volume),
            MusicAsk::Previous => player.previous(volume),
            MusicAsk::Stop => player.stop(),
            MusicAsk::Seek { seconds } => player.seek(Duration::from_secs(seconds.into())),
            MusicAsk::Volume { percent: Some(p) } => {
                self.config.settings.subsonic.volume = f32::from(p.min(100)) / 100.0;
                self.share_config(cx);
            }
            MusicAsk::Volume { percent: None } => {}
        }
        cx.notify();
        let volume = self.config.settings.subsonic.volume;
        Ok(music(cx).player.status(volume))
    }

    pub(super) fn music_on(&self, act: MusicAct, cx: &Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.music_act(act.clone(), window, cx);
        })
    }

    /// The island's music: the library's places, then the radio (its genres in a list).
    pub(super) fn music_island(&self, g: &Glass, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let m = music(cx);
        let section = (self.page == Some(Page::Music)).then(|| nav_section(&m.lib.view));
        let error = m.player.error.clone();
        let row = |id: SharedString, active: bool| div().id(id).h(px(30.)).flex_none().flex().items_center().gap(px(9.)).px(px(10.)).rounded(px(8.)).cursor_pointer().when(active, |d| d.bg(g.picked)).when(!active, |d| d.hover(|s| s.bg(g.hover)));
        let mut list = div().id("music-island").flex().flex_col().gap(px(2.)).flex_1().min_h_0().overflow_y_scroll();
        for (k, (view, glyph, label)) in nav_entries(t).into_iter().enumerate() {
            let active = section == Some(k);
            list = list.child(row(SharedString::from(format!("music-nav-{k}")), active).child(icon(glyph, 14., if active { g.accent } else { g.muted })).child(text(13., if active { g.text } else { g.muted }, label)).on_click(self.music_on(MusicAct::Go(view), cx)));
        }
        let picker_open = self.music_ui.as_ref().is_some_and(|u| u.picker.is_some());
        list = list.child(div().h(px(6.))).child(
            row("music-nav-radio".into(), picker_open)
                .child(icon("music", 14., g.accent))
                .child(text(13., g.text, t.music_radio).flex_1())
                .when_some(error, |d, e| d.child(div().size(px(7.)).rounded_full().bg(crate::ui::colors::danger())).tooltip(super::tree::tooltip(e)))
                .child(icon("chevron-down", 11., g.muted))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.music_act(MusicAct::Picker(Some(ev.position)), window, cx);
                    }),
                ),
        );
        div().flex().flex_col().flex_1().min_h_0().gap(px(4.)).child(div().flex().items_center().h(px(28.)).px(px(4.)).child(text(12., g.muted, t.music_nav.to_uppercase()).font_weight(FontWeight::BOLD))).child(list).into_any_element()
    }

    /// The radio's list: all genres, the liked songs (shuffled, or from one of them), each genre.
    pub(super) fn music_picker(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ui = self.music_ui.as_ref()?;
        let at = ui.picker?;
        let t = self.config.settings.language.strings();
        let m = music(cx);
        let current = m.player.station.clone();
        let playing = m.player.current.as_ref().map(|s| s.id.clone());
        let item = |id: SharedString, label: String, on: bool| {
            div().id(id).h(px(28.)).flex_none().px(px(10.)).rounded(px(7.)).flex().items_center().gap(px(8.)).cursor_pointer().text_size(px(13.)).when(on, |d| d.bg(g.picked).text_color(g.accent)).when(!on, |d| d.hover(|s| s.bg(g.hover))).child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(label))
        };
        let note = |s: String, color| div().px(px(10.)).py(px(6.)).text_size(px(12.)).text_color(color).child(s);
        let mut rows: Vec<AnyElement> = Vec::new();
        rows.push(item("radio-all".into(), t.music_all_genres.to_owned(), current == Some(Station::Genre(None))).on_click(self.music_on(MusicAct::Radio(Station::Genre(None), None), cx)).into_any_element());
        let liked = m.player.liked.as_ref();
        let count = liked.and_then(|l| l.as_ref().ok()).map(|l| l.len());
        let label = match count {
            Some(n) => format!("♥  {}  ·  {n}", t.music_liked),
            None => format!("♥  {}", t.music_liked),
        };
        rows.push(item("radio-liked".into(), label, false).child(icon(if ui.picker_liked { "chevron-down" } else { "chevron-right" }, 11., g.muted)).on_click(self.music_on(MusicAct::PickerLiked, cx)).into_any_element());
        if ui.picker_liked {
            let mut sub = div().flex().flex_col().gap(px(1.)).pl(px(12.));
            match liked {
                None => sub = sub.child(note(t.music_loading.to_owned(), g.muted)),
                Some(Err(e)) => sub = sub.child(note(e.clone(), crate::ui::colors::danger())),
                Some(Ok(l)) if l.is_empty() => sub = sub.child(note(t.music_no_liked.to_owned(), g.muted)),
                Some(Ok(l)) => {
                    sub = sub.child(item("radio-shuffle-liked".into(), format!("⇄  {}", t.music_shuffle_liked), current == Some(Station::Liked)).on_click(self.music_on(MusicAct::Radio(Station::Liked, None), cx)));
                    for (k, song) in l.iter().enumerate() {
                        let on = playing.as_deref() == Some(song.id.as_str());
                        sub = sub.child(item(SharedString::from(format!("radio-liked-{k}")), format!("{}  —  {}", song.title, song.artist), on).tooltip(super::tree::tooltip(format!("{}\n{} · {}", song.title, song.artist, song.album))).on_click(self.music_on(MusicAct::Radio(Station::Liked, Some(song.clone())), cx)));
                    }
                }
            }
            rows.push(sub.into_any_element());
        }
        rows.push(div().h(px(1.)).mx(px(6.)).my(px(4.)).bg(g.edge).into_any_element());
        match &m.player.genres {
            None => rows.push(note(t.music_loading.to_owned(), g.muted).into_any_element()),
            Some(Err(e)) => rows.push(note(e.clone(), crate::ui::colors::danger()).into_any_element()),
            Some(Ok(genres)) => {
                for (k, genre) in genres.iter().enumerate() {
                    let station = Station::Genre(Some(genre.name.clone()));
                    let on = current.as_ref() == Some(&station);
                    rows.push(item(SharedString::from(format!("radio-genre-{k}")), genre.name.clone(), on).child(text(11.5, g.muted, genre.songs.to_string())).on_click(self.music_on(MusicAct::Radio(station, None), cx)).into_any_element());
                }
            }
        }
        let panel = glass_panel(g)
            .id("music-picker")
            .bg(with_alpha_hsla(g.panel, 0.97))
            .w(px(280.))
            .max_h(px(440.))
            .overflow_y_scroll()
            .p(px(6.))
            .rounded(px(14.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| this.music_act(MusicAct::Picker(None), window, cx)))
            .children(rows);
        Some(deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(panel)).with_priority(2).into_any_element())
    }

    /// The Cast devices: this computer, then those found on the network (the one playing marked).
    pub(super) fn music_cast_menu(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.music_ui.as_ref()?.cast?;
        let t = self.config.settings.language.strings();
        let m = music(cx);
        let current = m.player.cast_to.clone();
        let item = |id: SharedString, glyph: &'static str, label: String, on: bool| {
            div().id(id).h(px(30.)).flex_none().px(px(10.)).rounded(px(7.)).flex().items_center().gap(px(8.)).cursor_pointer().text_size(px(13.)).when(on, |d| d.bg(g.picked).text_color(g.accent)).when(!on, |d| d.hover(|s| s.bg(g.hover))).child(icon(glyph, 13., if on { g.accent } else { g.muted })).child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(label))
        };
        let note = |s: &str| div().px(px(10.)).py(px(6.)).text_size(px(12.)).text_color(g.muted).whitespace_normal().child(s.to_owned());
        let mut rows: Vec<AnyElement> = vec![div().px(px(10.)).pt(px(4.)).pb(px(4.)).text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).child(t.music_cast.to_uppercase()).into_any_element()];
        rows.push(item("cast-here".into(), "music", t.music_cast_here.to_owned(), current.is_none()).on_click(self.music_on(MusicAct::CastTo(None), cx)).into_any_element());
        match &m.player.devices {
            None => rows.push(note(t.music_cast_searching).into_any_element()),
            Some(found) if found.is_empty() => rows.push(note(t.music_cast_none).into_any_element()),
            Some(found) => {
                for (k, d) in found.iter().enumerate() {
                    let on = current.as_ref().is_some_and(|c| c.addr == d.addr);
                    rows.push(item(SharedString::from(format!("cast-{k}")), "cast", d.name.clone(), on).on_click(self.music_on(MusicAct::CastTo(Some(d.clone())), cx)).into_any_element());
                }
            }
        }
        let panel = glass_panel(g)
            .id("music-cast-menu")
            .bg(with_alpha_hsla(g.panel, 0.97))
            .w(px(260.))
            .p(px(6.))
            .rounded(px(14.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| this.music_act(MusicAct::Cast(None), window, cx)))
            .children(rows);
        Some(deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(panel)).with_priority(2).into_any_element())
    }

    /// The play queue: the song playing, then those coming (clicked: played now; ×: taken out).
    pub(super) fn music_queue(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ui = self.music_ui.as_ref()?;
        let at = ui.queue?;
        let t = self.config.settings.language.strings();
        let m = music(cx);
        let current = m.player.current.clone();
        let coming = m.player.upcoming();
        let heading = |s: &'static str| div().px(px(10.)).pt(px(6.)).pb(px(2.)).text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).child(s.to_uppercase());
        let song_text = |s: &Song| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(line(13., g.text, s.title.clone()))
                .child(line(11.5, g.muted, format!("{} · {}", s.artist, clock(s.duration as f32))))
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(s) = &current {
            rows.push(heading(t.music_queue_now).into_any_element());
            rows.push(div().px(px(10.)).py(px(4.)).rounded(px(7.)).bg(g.picked).flex().items_center().gap(px(8.)).child(icon("play", 11., g.accent)).child(song_text(s)).into_any_element());
        }
        rows.push(heading(t.music_queue_next).into_any_element());
        if coming.is_empty() {
            rows.push(div().px(px(10.)).py(px(6.)).text_size(px(12.)).text_color(g.muted).child(t.music_queue_empty).into_any_element());
        }
        for (k, s) in coming.iter().enumerate().take(300) {
            let group = SharedString::from(format!("queue-row-{k}"));
            rows.push(
                div()
                    .id(("queue-song", k))
                    .group(group.clone())
                    .px(px(10.))
                    .py(px(4.))
                    .rounded(px(7.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .on_click(self.music_on(MusicAct::QueueJump(k), cx))
                    .child(div().w(px(18.)).flex_none().text_size(px(11.)).text_color(g.muted).child((k + 1).to_string()))
                    .child(song_text(s))
                    .child(
                        div()
                            .id(("queue-remove", k))
                            .size(px(22.))
                            .flex_none()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .invisible()
                            .group_hover(group, |s| s.visible())
                            .hover(|s| s.bg(g.picked))
                            .tooltip(super::tree::tooltip(t.music_queue_remove))
                            .child(icon("x", 11., g.muted))
                            .on_click(self.music_on(MusicAct::QueueRemove(k), cx)),
                    )
                    .into_any_element(),
            );
        }
        let panel = glass_panel(g)
            .id("music-queue-list")
            .bg(with_alpha_hsla(g.panel, 0.97))
            .w(px(320.))
            .max_h(px(480.))
            .overflow_y_scroll()
            .p(px(6.))
            .rounded(px(14.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| this.music_act(MusicAct::Queue(None), window, cx)))
            .child(div().px(px(10.)).py(px(4.)).text_size(px(14.)).font_weight(FontWeight::BOLD).child(t.music_queue))
            .children(rows);
        Some(deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(panel)).with_priority(2).into_any_element())
    }

    /// The song's words: the line sung picked out and kept in view (synced words; a line clicked: the
    /// song goes there), else as they are; asked for as the song changes.
    pub(super) fn music_lyrics(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ui = self.music_ui.as_ref()?;
        let at = ui.lyrics?;
        let t = self.config.settings.language.strings();
        let song = music(cx).player.current.clone();
        let ms = music(cx).player.position().as_millis() as u64;
        let found = song.as_ref().map(|s| music_mut(cx).0.lib.lyrics(s).map(|l| l.cloned()));
        let note = |s: &str| div().px(px(14.)).py(px(10.)).text_size(px(12.5)).text_color(g.muted).child(s.to_owned()).into_any_element();
        let mut rows: Vec<AnyElement> = Vec::new();
        match &found {
            None | Some(None) => rows.push(note(t.music_loading)),
            Some(Some(None)) => rows.push(note(t.music_lyrics_none)),
            Some(Some(Some(lyrics))) => {
                let now = lyrics.line_at(ms);
                // Kept in view as it changes (the list scrolled by hand meanwhile stays).
                let key = (song.as_ref().map(|s| s.id.clone()).unwrap_or_default(), now);
                if *ui.lyrics_line.borrow() != key {
                    if let Some(k) = now {
                        ui.lyrics_scroll.scroll_to_item(k.saturating_sub(3));
                    }
                    *ui.lyrics_line.borrow_mut() = key;
                }
                for (k, (start, words)) in lyrics.lines.iter().enumerate() {
                    let current = now == Some(k);
                    let row = div()
                        .id(("lyrics-line", k))
                        .px(px(14.))
                        .py(px(3.))
                        .rounded(px(7.))
                        .text_size(px(if current { 15. } else { 13.5 }))
                        .text_color(if current { g.text } else if lyrics.synced() && now.is_some_and(|n| k < n) { with_alpha_hsla(g.muted, 0.6) } else { g.muted })
                        .when(current, |d| d.font_weight(FontWeight::BOLD))
                        .child(if words.is_empty() { " ".to_owned() } else { words.clone() });
                    rows.push(match start {
                        Some(ms) => row.cursor_pointer().hover(|s| s.bg(g.hover)).on_click(self.music_on(MusicAct::SeekTo(*ms), cx)).into_any_element(),
                        None => row.into_any_element(),
                    });
                }
            }
        }
        let title = song.as_ref().map(|s| format!("{}  ·  {}", s.title, s.artist)).unwrap_or_default();
        let list = div().id("music-lyrics-lines").flex_1().min_h_0().overflow_y_scroll().track_scroll(&ui.lyrics_scroll).flex().flex_col().gap(px(1.)).pb(px(8.)).children(rows);
        let panel = glass_panel(g)
            .id("music-lyrics")
            .bg(with_alpha_hsla(g.panel, 0.97))
            .w(px(380.))
            .h(px(520.))
            .p(px(6.))
            .rounded(px(14.))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| this.music_act(MusicAct::Lyrics(None), window, cx)))
            .child(div().px(px(10.)).pt(px(4.)).text_size(px(14.)).font_weight(FontWeight::BOLD).child(t.music_lyrics))
            .child(line(11.5, g.muted, title).px(px(10.)).pb(px(6.)))
            .child(list);
        Some(deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(panel)).with_priority(2).into_any_element())
    }

    /// The place in the song taken there, by the bar or the record's rim.
    fn scrub_start(&mut self, grip: Grip, at: Point<Pixels>, cx: &mut Context<Self>) {
        if music(cx).player.current.as_ref().is_none_or(|s| s.duration == 0) {
            return;
        }
        if let Some(ui) = self.music_ui.as_mut() {
            ui.scrubbing = Some(grip);
            music_mut(cx).0.player.scrub = None;
            self.scrub_to(at, cx);
        }
    }

    /// Dragged on, wherever the pointer is.
    fn scrub_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(ui) = &self.music_ui else { return };
        let Some(grip) = ui.scrubbing else { return };
        let player = &mut music_mut(cx).0.player;
        let to = match grip {
            Grip::Bar => {
                let b = ui.bar.get();
                if b.size.width <= px(0.) { 0. } else { ((at.x - b.origin.x) / b.size.width).clamp(0., 1.) }
            }
            Grip::Rim => {
                let turn = super::obsidian::disc_at(at - ui.disc.get().origin).1;
                player.scrub.map_or(turn, |from| super::obsidian::turned(from, turn))
            }
        };
        player.scrub = Some(to);
        cx.notify();
    }

    /// Let go of: the song moved there.
    fn scrub_end(&mut self, cx: &mut Context<Self>) {
        if self.music_ui.as_mut().and_then(|ui| ui.scrubbing.take()).is_none() {
            return;
        }
        let (m, _) = music_mut(cx);
        // (None: another song came meanwhile.)
        if let (Some(k), Some(song)) = (m.player.scrub.take(), &m.player.current) {
            let to = Duration::from_secs_f32(k * song.duration as f32);
            m.player.seek(to);
            if let Some(keys) = m.keys.as_mut() {
                keys.moved();
            }
        }
        cx.notify();
    }

    /// The card of the song playing, at the bottom of the island (while the radio plays): its cover,
    /// title and artist (clicked: its album), the heart, the station (to change it), the buttons, where
    /// it is (clicked or dragged: moved there). The wheel over it, but on the record: the volume.
    pub(super) fn music_card(&mut self, g: &Glass, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.config.settings.language.strings();
        if !music(cx).player.playing() {
            return None;
        }
        // (The song dragged needs it, the music's page never opened since the launch.)
        self.ensure_music_ui(cx);
        let cover_id = music(cx).player.current.as_ref().map(|s| s.cover.clone());
        let image = cover_id.and_then(|id| music_mut(cx).0.lib.cover(&id, COVER));
        let m = music(cx);
        let song = m.player.current.clone();
        let paused = m.player.paused;
        let casting = m.player.cast_to.is_some();
        let station = station_name(m.player.station.as_ref(), t);
        let position = m.player.position().as_secs_f32();
        let scrub = m.player.scrub;
        let volume = self.config.settings.subsonic.volume;
        let bar_cell = self.music_ui.as_ref().map(|u| u.bar.clone());
        // Obsidienne: the record itself, lying over the card (where there is the room for it).
        let record = if g.obsidian && f32::from(window.viewport_size().height) > 780. {
            let k = song.as_ref().filter(|s| s.duration > 0).map_or(0., |s| scrub.unwrap_or(position / s.duration as f32));
            let disc = super::obsidian::disc(self.light_aim(g), k, window, cx);
            let label = super::obsidian::label(self.light_aim(g), position, image.as_ref(), window, cx);
            // It turns while the song plays, Ronnie in front.
            if !paused && window.is_window_active() {
                self.spin(cx);
            }
            use super::obsidian::{DISC_H, DISC_W, LABEL_BOX};
            let (x, y, w, h) = LABEL_BOX;
            let cell = self.music_ui.as_ref().map(|u| u.disc.clone()).unwrap_or_default();
            let (c1, c2, c3) = (cell.clone(), cell.clone(), cell);
            // Its rim taken: the song moved, as by the bar. Elsewhere on it: paused, played.
            let on_rim = |at: Point<Pixels>, cell: &Cell<Bounds<Pixels>>| super::obsidian::disc_at(at - cell.get().origin).0;
            let toggle = self.music_on(MusicAct::Toggle, cx);
            let disc = div()
                .id("music-disc")
                .flex_none()
                .w(px(DISC_W))
                .h(px(DISC_H))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        if on_rim(ev.position, &c2) {
                            cx.stop_propagation();
                            this.scrub_start(Grip::Rim, ev.position, cx);
                        }
                    }),
                )
                .on_click(move |ev, window, cx| {
                    if !matches!(ev, ClickEvent::Mouse(m) if on_rim(m.down.position, &c3)) {
                        toggle(ev, window, cx);
                    }
                })
                .relative()
                .when(paused, |d| d.opacity(0.55))
                .child(canvas(move |b, _, _| c1.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                .child(img(disc).size_full().object_fit(gpui::ObjectFit::Fill))
                .child(img(label).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).object_fit(gpui::ObjectFit::Fill));
            // (Over it, neither the card's wheel nor its tooltip: the volume isn't changed from there.)
            Some(div().occlude().flex().justify_center().h(px(DISC_H - 8.)).mt(px(-10.)).child(disc))
        } else {
            None
        };
        let button = |id: &'static str, glyph: &'static str, tip: &'static str, act: MusicAct| {
            div().id(id).size(px(24.)).flex_none().rounded(px(6.)).flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(g.hover)).tooltip(super::tree::tooltip(tip)).child(icon(glyph, 12., if g.obsidian && id == "music-play" { g.on_accent } else { g.text })).on_click(self.music_on(act, cx))
        };
        let head = match &song {
            Some(s) => {
                let liked = s.liked();
                let tip = format!("{}\n{} · {}", s.title, s.artist, s.album);
                let album = s.album_id.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(
                        div()
                            .id("music-card-head")
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(9.))
                            .cursor_pointer()
                            .tooltip(super::tree::tooltip(tip))
                            .when(!album.is_empty(), |d| d.on_click(self.music_on(MusicAct::OpenAlbum(album.clone()), cx)))
                            .child(cover(g, image, 42., 5.))
                            .child(div().flex().flex_col().flex_1().min_w_0().gap(px(2.)).child(line(13., g.text, s.title.clone())).child(line(11.5, g.muted, s.artist.clone()))),
                    )
                    .child(
                        div()
                            .id("music-like")
                            .size(px(24.))
                            .flex_none()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(g.hover))
                            .tooltip(super::tree::tooltip(if liked { t.music_unlike } else { t.music_like }))
                            .child(icon(if liked { "heart-fill" } else { "heart" }, 14., if liked { g.accent } else { g.muted }))
                            .on_click(self.music_on(MusicAct::LikeCurrent, cx)),
                    )
                    .into_any_element()
            }
            None => div().flex().items_center().gap(px(9.)).child(cover(g, None, 42., 5.)).child(text(12.5, g.muted, t.music_loading)).into_any_element(),
        };
        // The station, on the line of the time: among the buttons, a letter of it was left.
        let station = div()
                .id("music-station")
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(4.))
                .px(px(5.))
                .h(px(22.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|s| s.bg(g.hover))
                .tooltip(super::tree::tooltip(t.music_change_genre))
                .child(line(11.5, g.accent, station).min_w_0())
                .child(icon("chevron-down", 10., g.muted))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.music_act(MusicAct::Picker(Some(ev.position)), window, cx);
                    }),
                );
        // (Always there, empty until the next song has come: the record over it would move down, then up.)
        let progress = {
            let duration = song.as_ref().map_or(0., |s| s.duration as f32);
            let known = duration > 0.;
            let k = if known { scrub.unwrap_or((position / duration).min(1.0)) } else { 0. };
            let accent = g.accent;
            let cell = bar_cell.clone().unwrap_or_default();
            let time = format!("{} / {}", clock(k * duration), clock(duration));
            let bar = div()
                .id("music-seek")
                .relative()
                .h(px(10.))
                .flex()
                .items_center()
                .cursor_pointer()
                .group("music-seek")
                .tooltip(super::tree::tooltip(format!("{} / {}", clock(k * duration), clock(duration))))
                .child(canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().size_full())
                .child(div().w_full().h(px(3.)).rounded(px(1.5)).bg(g.hover).group_hover("music-seek", |s| s.h(px(5.))).child(div().h_full().rounded(px(1.5)).bg(accent).w(gpui::relative(k))))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.scrub_start(Grip::Bar, ev.position, cx);
                    }),
                );
            // Where it is, and how long it lasts (1:20 / 3:40).
            div().flex().flex_col().gap(px(1.)).child(bar).child(div().flex().items_center().justify_between().gap(px(8.)).child(station).child(div().flex_none().text_size(px(10.5)).text_color(g.muted).child(time)))
        };
        // A block of its own under the island, while the music plays.
        let card = super::bare_panel(g)
            .id("music-card")
            .flex_none()
            .p(px(14.))
            .rounded(px(22.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .tooltip(super::tree::tooltip(t.music_volume.replace("{n}", &format!("{:.0}", volume * 100.0))))
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
                let dy = f32::from(ev.delta.pixel_delta(px(20.)).y);
                if dy != 0.0 {
                    let v = &mut this.config.settings.subsonic.volume;
                    *v = (*v + dy / 600.0).clamp(0.0, 1.0);
                    cx.notify();
                }
            }))
            // The place in the song dragged: every move of the window's mouse, the bar being thin.
            .when(self.music_ui.as_ref().is_some_and(|u| u.scrubbing.is_some()), |d| {
                let shell = cx.entity().downgrade();
                d.child(
                    canvas(
                        |_, _, _| {},
                        move |_, _, window, _| {
                            let up = shell.clone();
                            window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, _, cx| {
                                if phase == gpui::DispatchPhase::Capture {
                                    let _ = shell.update(cx, |this, cx| {
                                        // (Let go of out of the window.)
                                        if ev.pressed_button == Some(MouseButton::Left) { this.scrub_to(ev.position, cx) } else { this.scrub_end(cx) }
                                    });
                                }
                            });
                            window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, _, cx| {
                                if phase == gpui::DispatchPhase::Capture && ev.button == MouseButton::Left {
                                    let _ = up.update(cx, |this, cx| this.scrub_end(cx));
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_0(),
                )
            })
            .children(record)
            .child(head)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("music-queue")
                            .size(px(24.))
                            .flex_none()
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(g.hover))
                            .tooltip(super::tree::tooltip(t.music_queue))
                            .child(icon("list", 12., g.text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    let open = this.music_ui.as_ref().is_some_and(|u| u.queue.is_some());
                                    this.music_act(MusicAct::Queue((!open).then_some(ev.position)), window, cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("music-lyrics-button")
                            .size(px(24.))
                            .flex_none()
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(g.hover))
                            .tooltip(super::tree::tooltip(t.music_lyrics))
                            .child(icon("quote", 12., g.text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    let open = this.music_ui.as_ref().is_some_and(|u| u.lyrics.is_some());
                                    this.music_act(MusicAct::Lyrics((!open).then_some(ev.position)), window, cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("music-cast")
                            .size(px(24.))
                            .flex_none()
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(g.hover))
                            .when(casting, |d| d.bg(with_alpha_hsla(g.accent, 0.22)))
                            .tooltip(super::tree::tooltip(t.music_cast))
                            .child(icon("cast", 12., if casting { g.accent } else { g.text }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    let open = this.music_ui.as_ref().is_some_and(|u| u.cast.is_some());
                                    this.music_act(MusicAct::Cast((!open).then_some(ev.position)), window, cx);
                                }),
                            ),
                    )
                    .child(button("music-previous", "skip-back", t.music_previous, MusicAct::Previous))
                    .child({
                        let play = button("music-play", if paused { "play" } else { "pause" }, if paused { t.music_play } else { t.music_pause }, MusicAct::Toggle);
                        if g.obsidian { super::obsidian::thick(play.rounded_full(), g.accent) } else { play }
                    })
                    .child(button("music-next", "skip-forward", t.music_next, MusicAct::Next))
                    .child(button("music-stop", "stop", t.music_stop, MusicAct::Stop)),
            )
            .child(progress);
        // Its time going by.
        cx.global::<Shared>().waker.request_repaint_after(Duration::from_millis(500));
        Some(card.into_any_element())
    }
}

pub(super) fn lib_cover(cx: &mut gpui::App, id: &str, size: u32) -> Option<Arc<RenderImage>> {
    music_mut(cx).0.lib.cover(id, size)
}

pub(super) fn section_title(g: &Glass, s: &str) -> gpui::Div {
    div().text_size(px(17.)).font_weight(FontWeight::BOLD).text_color(g.text).child(s.to_owned())
}

pub(super) fn pill_button(g: &Glass, id: impl Into<gpui::ElementId>, label: &str, on: bool) -> gpui::Stateful<gpui::Div> {
    div().id(id).h(px(28.)).px(px(12.)).rounded(px(if g.obsidian { 8. } else { 14. })).flex().flex_none().items_center().cursor_pointer().text_size(px(12.5)).whitespace_nowrap().border_1().border_color(if on { g.accent } else { g.edge }).when(on, |d| d.bg(g.picked).text_color(g.accent)).when(!on, |d| d.bg(g.hover).hover(|s| s.bg(g.picked))).child(label.to_owned())
}

impl Shell {
    /// The music page: the bar (back, search, reload), then the place shown.
    pub(super) fn music_view(&mut self, g: &Glass, page_w: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.sleeve.on = false;
        self.ensure_music_ui(cx);
        let t = self.config.settings.language.strings();
        let Some(ui) = self.music_ui.as_ref() else { return div().into_any_element() };
        let (search, scroll) = (ui.search.clone(), ui.scroll.clone());
        let (view, can_back, no_server) = {
            let lib = &music(cx).lib;
            (lib.view.clone(), !lib.back.is_empty(), lib.server.is_none())
        };
        if no_server {
            return div().size_full().flex().items_center().justify_center().child(text(15., g.muted, t.lib_no_server)).into_any_element();
        }
        {
            let (m, waker) = music_mut(cx);
            // The playlists asked again once the changes waiting are made.
            let waits = m.lib.editing() && matches!(view, View::Playlists | View::Playlist(_));
            if !m.lib.pages.contains_key(&view) && !waits {
                m.lib.load(&waker, view.clone());
            }
        }
        // Obsidienne: an album or a list stands beside its songs, where there is the room for it.
        let record = g.obsidian && f32::from(window.viewport_size().width) >= 1120. && matches!(view, View::Album(_) | View::Playlist(_) | View::Liked);
        self.sleeve.on = record;
        let bar = div()
            .h(px(52.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .border_b_1()
            .border_color(g.edge)
            .child(
                div()
                    .id("lib-back")
                    .size(px(30.))
                    .flex_none()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(can_back, |d| d.cursor_pointer().hover(|s| s.bg(g.hover)).on_click(self.music_on(MusicAct::Back, cx)))
                    .tooltip(super::tree::tooltip(t.lib_back))
                    .child(icon("chevron-left", 16., if can_back { g.text } else { with_alpha_hsla(g.muted, 0.4) })),
            )
            .child(div().w(px(420.)).flex_shrink().min_w(px(120.)).child(super::dbpage::field_box(g, search).h(px(32.)).gap(px(6.))))
            .child(div().flex_1())
            .child(super::dbpage::icon_button(g, "lib-reload", "refresh", t.lib_reload).on_click(self.music_on(MusicAct::Reload, cx)));
        let page = music_mut(cx).0.lib.pages.remove(&view);
        let light = self.music_light(&view, page.as_ref(), cx);
        if g.obsidian && self.theater.page_light != light {
            self.theater.page_light = light;
            window.request_animation_frame();
        }
        if let (true, Some(Ok(shown))) = (record, &page) {
            let out = self.music_record(g, &view, shown, page_w, bar.into_any_element(), &scroll, window, cx);
            if let Some(page) = page {
                music_mut(cx).0.lib.pages.insert(view, page);
            }
            return out;
        }
        let body = match &page {
            None => vec![div().mt(px(40.)).child(text(13., g.muted, t.music_loading)).into_any_element()],
            // (Its margins and its edge off.)
            Some(page) => self.music_place(g, &view, page, page_w - 56. - 2., cx),
        };
        let more = matches!(&page, Some(Ok(LibPage::Albums(_, true)) | Ok(LibPage::Search(_, true))));
        if let Some(page) = page {
            music_mut(cx).0.lib.pages.insert(view.clone(), page);
        }
        // A list that goes on: more asked for a screen ahead of its end.
        let more_loading = music(cx).lib.more_loading;
        if more && !more_loading {
            let (offset, max) = (scroll.offset().y, scroll.max_offset().height);
            if max > px(0.) && -offset > max - window.viewport_size().height {
                let (m, waker) = music_mut(cx);
                m.lib.more(&waker, &view);
            }
        }
        let body = div().flex().flex_col().gap(px(0.)).children(body).when(more && more_loading, |d| d.child(div().mt(px(12.)).child(text(12.5, g.muted, t.music_loading))));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(div().id(SharedString::from(format!("lib-{view:?}"))).flex_1().min_h_0().overflow_y_scroll().track_scroll(&scroll).px(px(28.)).pt(px(22.)).pb(px(28.)).child(body))
            .children(self.music_add_menu(g, cx))
            .into_any_element()
    }

    /// The light of the music page: of the album's or the list's cover, else of the song playing.
    fn music_light(&mut self, view: &View, page: Option<&Result<LibPage, String>>, cx: &mut Context<Self>) -> Option<(Page, Hsla)> {
        let (id, size) = match (view, page) {
            (View::Album(_), Some(Ok(LibPage::Album(album, _)))) => (album.cover.clone(), COVER_BIG),
            (View::Playlist(_), Some(Ok(LibPage::Playlist(list, _)))) => (list.cover.clone(), COVER_BIG),
            _ => (music(cx).player.current.as_ref()?.cover.clone(), COVER),
        };
        let image = lib_cover(cx, &id, size);
        self.cover_light(image.as_ref()).map(|light| (Page::Music, light))
    }

    /// Obsidienne's album, playlist or liked songs: the sleeve and its record, the name and the buttons
    /// under them, the songs on a slab beside.
    #[allow(clippy::too_many_arguments)]
    fn music_record(&mut self, g: &Glass, view: &View, page: &LibPage, page_w: f32, bar: AnyElement, scroll: &ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let count = |songs: &[Song]| t.lib_songs_count.replace("{n}", &songs.len().to_string());
        let mut under: Vec<AnyElement> = Vec::new();
        let (name, songs, cover_id, what, artist) = match page {
            LibPage::Album(album, songs) => {
                let mut what = vec![];
                if album.year > 0 {
                    what.push(album.year.to_string());
                }
                if !album.genre.is_empty() {
                    what.push(album.genre.clone());
                }
                what.extend([count(songs), total(album.duration)]);
                under.push(self.list_buttons(g, songs, &album.name, Some(album), cx));
                (album.name.clone(), songs, album.cover.as_str(), what.join("  ·  "), Some((album.artist.clone(), album.artist_id.clone())))
            }
            LibPage::Playlist(list, songs) => {
                if !list.comment.is_empty() {
                    under.push(text(12.5, g.muted, list.comment.clone()).mb(px(12.)).into_any_element());
                }
                under.push(self.list_buttons(g, songs, &list.name, None, cx));
                let twice = songs.len() - songs.iter().map(|s| &s.id).collect::<std::collections::HashSet<_>>().len();
                under.push(self.playlist_tools(g, &list.id, &list.name, twice, cx));
                (list.name.clone(), songs, list.cover.as_str(), format!("{}  ·  {}", count(songs), total(list.duration)), None)
            }
            LibPage::Liked(songs, _) => {
                under.push(self.list_buttons(g, songs, t.music_liked, None, cx));
                (t.music_liked.to_owned(), songs, "", count(songs), None)
            }
            _ => return div().into_any_element(),
        };
        let player = &music(cx).player;
        let (paused, seconds) = (player.paused, player.position().as_secs_f32());
        let playing = player.current.as_ref().map(|s| s.id.clone()).filter(|_| player.playing());
        let here = playing.as_ref().is_some_and(|id| songs.iter().any(|s| s.id == *id));
        let image = lib_cover(cx, cover_id, COVER_BIG);
        let scene = self.sleeve_view(g, &format!("{view:?}"), &name, image, here && !paused, seconds, window, cx);
        // The rows in sight only: a list may hold thousands of songs.
        let covers = !matches!(page, LibPage::Album(..));
        let high = f32::from(scroll.bounds().size.height);
        let sight = (-f32::from(scroll.offset().y), if high > 0. { high } else { f32::from(window.viewport_size().height) });
        let list = if let LibPage::Playlist(p, _) = page { Some(p.id.as_str()) } else { None };
        let mut table = vec![];
        if songs.is_empty() {
            table.push(text(13., g.muted, if matches!(view, View::Liked) { t.music_no_liked } else { t.lib_empty }).p(px(12.)).into_any_element());
        }
        table.push(self.song_table(g, songs, &name, covers, list, playing.as_deref(), Some(sight), cx));
        if let LibPage::Liked(_, albums) = page
            && !albums.is_empty()
        {
            table.push(section_title(g, t.lib_albums).mt(px(26.)).mb(px(10.)).into_any_element());
            table.push(self.album_grid(g, albums, page_w * 0.54 - 20. - 24. - 2., cx));
        }
        div()
            .size_full()
            .flex()
            .gap(px(20.))
            .child(
                div()
                    .w(gpui::relative(0.46))
                    .flex_none()
                    .h_full()
                    .flex()
                    .flex_col()
                    .pl(px(8.))
                    .child(div().flex_1().min_h_0().child(scene))
                    .child(div().flex_none().font_family(super::obsidian::WIDE).text_size(px(30.)).line_height(px(36.)).line_clamp(2).child(name))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x(px(10.))
                            .mt(px(8.))
                            .mb(px(18.))
                            .when_some(artist.filter(|(name, _)| !name.is_empty()), |d, (name, id)| {
                                if id.is_empty() {
                                    d.child(text(14.5, g.accent, name))
                                } else {
                                    d.child(super::trackpage::link("lib-artist", &name, g.accent).text_size(px(14.5)).on_click(self.music_on(MusicAct::Go(View::Artist(id)), cx)))
                                }
                            })
                            .child(text(13., g.muted, what)),
                    )
                    .children(under),
            )
            .child(
                glass_panel(g)
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(px(super::slabs::RADIUS))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(bar)
                    .child(div().id(SharedString::from(format!("lib-{view:?}"))).flex_1().min_h_0().overflow_y_scroll().track_scroll(scroll).p(px(12.)).child(div().flex().flex_col().children(table))),
            )
            .children(self.music_add_menu(g, cx))
            .into_any_element()
    }

    fn music_place(&self, g: &Glass, view: &View, page: &Result<LibPage, String>, wide: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = self.config.settings.language.strings();
        let playing = music(cx).player.current.as_ref().map(|s| s.id.clone());
        let mut out: Vec<AnyElement> = Vec::new();
        match page {
            Err(e) => out.push(text(13., crate::ui::colors::danger(), e.clone()).into_any_element()),
            Ok(LibPage::Home(rows)) => {
                // Everything within the width, for the page to scroll one way only: a line of cards, then small
                // ones, two lines for each order. The rest behind "see all".
                for (k, (order, albums)) in rows.iter().filter(|(_, albums)| !albums.is_empty()).enumerate() {
                    out.push(div().flex().items_center().gap(px(12.)).mb(px(10.)).child(section_title(g, order_label(*order, t))).child(super::trackpage::link(SharedString::from(format!("see-all-{}", *order as u8)), t.lib_see_all, g.accent).on_click(self.music_on(MusicAct::Go(View::Albums(*order)), cx))).into_any_element());
                    let key = format!("home-{}", *order as u8);
                    let line = if k == 0 {
                        let (n, w) = columns(wide, CARD_W, CARD_GAP);
                        div().flex().gap(px(CARD_GAP)).children(albums.iter().take(n).map(|a| self.album_card(g, a, &key, w, cx)).collect::<Vec<_>>())
                    } else {
                        let (n, w) = columns(wide, TILE_W, TILE_GAP);
                        div().flex().flex_wrap().gap(px(TILE_GAP)).children(albums.iter().take(2 * n).map(|a| self.album_tile(g, a, &key, w, cx)).collect::<Vec<_>>())
                    };
                    out.push(line.mb(px(24.)).into_any_element());
                }
            }
            Ok(LibPage::Albums(albums, _)) => {
                let View::Albums(current) = view else { return out };
                out.push(div().flex().flex_wrap().gap(px(8.)).mb(px(18.)).children(ORDERS.iter().map(|o| pill_button(g, SharedString::from(format!("order-{}", *o as u8)), order_label(*o, t), current == o).on_click(self.music_on(MusicAct::Go(View::Albums(*o)), cx)))).into_any_element());
                out.push(self.album_grid(g, albums, wide, cx));
            }
            Ok(LibPage::Artists(artists)) => {
                if artists.is_empty() {
                    out.push(text(13., g.muted, t.lib_empty).into_any_element());
                }
                let (_, w) = columns(wide, CARD_W, CARD_GAP);
                let mut grid = div().flex().flex_wrap().gap(px(CARD_GAP));
                for (k, a) in artists.iter().enumerate() {
                    let image = lib_cover(cx, &a.cover, COVER);
                    let gid = SharedString::from(format!("artist-{k}"));
                    grid = grid.child(
                        div()
                            .id(gid.clone())
                            .group(gid.clone())
                            .w(px(w))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(4.))
                            .cursor_pointer()
                            .child(div().rounded_full().border_2().border_color(gpui::transparent_black()).group_hover(gid.clone(), |s| s.border_color(g.accent)).child(cover(g, image, w - 4., w / 2.)))
                            .child(line(13.5, g.text, a.name.clone()).max_w(px(w)))
                            .child(text(11.5, g.muted, t.lib_albums_count.replace("{n}", &a.albums.to_string())))
                            .on_click(self.music_on(MusicAct::Go(View::Artist(a.id.clone())), cx)),
                    );
                }
                out.push(grid.into_any_element());
            }
            Ok(LibPage::Liked(songs, albums)) => {
                out.push(self.lib_header(g, None, t.music_liked, &t.lib_songs_count.replace("{n}", &songs.len().to_string()), None, vec![self.list_buttons(g, songs, t.music_liked, None, cx)], cx));
                if songs.is_empty() {
                    out.push(text(13., g.muted, t.music_no_liked).into_any_element());
                }
                out.push(self.song_table(g, songs, t.music_liked, true, None, playing.as_deref(), None, cx));
                if !albums.is_empty() {
                    out.push(section_title(g, t.lib_albums).mt(px(26.)).mb(px(10.)).into_any_element());
                    out.push(self.album_grid(g, albums, wide, cx));
                }
            }
            Ok(LibPage::Playlists(playlists)) => {
                let naming = self.music_ui.as_ref().is_some_and(|u| u.naming == Some(Naming::Create) && u.add_menu.is_none());
                out.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .mb(px(18.))
                        .child(section_title(g, t.lib_playlists))
                        .child(div().flex_1())
                        .map(|d| match (naming, self.music_ui.as_ref()) {
                            (true, Some(ui)) => d.child(div().w(px(300.)).child(super::dbpage::field_box(g, ui.name.clone()).h(px(32.)))).child(pill_button(g, "pl-new-cancel", t.cancel, false).on_click(self.music_on(MusicAct::Naming(None), cx))),
                            _ => d.child(pill_button(g, "pl-new", &format!("+  {}", t.music_pl_new), false).on_click(self.music_on(MusicAct::Naming(Some(Naming::Create)), cx))),
                        })
                        .into_any_element(),
                );
                if playlists.is_empty() {
                    out.push(text(13., g.muted, t.music_pl_none).into_any_element());
                }
                let (_, w) = columns(wide, CARD_W, CARD_GAP);
                let mut grid = div().flex().flex_wrap().gap(px(CARD_GAP));
                for (k, p) in playlists.iter().enumerate() {
                    let image = lib_cover(cx, &p.cover, COVER);
                    let gid = SharedString::from(format!("playlist-{k}"));
                    let what = format!("{} · {}", t.lib_songs_count.replace("{n}", &p.songs.to_string()), total(p.duration));
                    grid = grid.child(
                        div()
                            .id(gid.clone())
                            .group(gid.clone())
                            .w(px(w))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .cursor_pointer()
                            .child(div().rounded(px(10.)).border_2().border_color(gpui::transparent_black()).group_hover(gid.clone(), |s| s.border_color(g.accent)).child(cover(g, image, w - 4., 8.)))
                            .child(line(13.5, g.text, p.name.clone()).mt(px(5.)))
                            .child(line(11.5, g.muted, what))
                            .on_click(self.music_on(MusicAct::Go(View::Playlist(p.id.clone())), cx)),
                    );
                }
                out.push(grid.into_any_element());
            }
            Ok(LibPage::Album(album, songs)) => {
                let mut what = vec![];
                if album.year > 0 {
                    what.push(album.year.to_string());
                }
                if !album.genre.is_empty() {
                    what.push(album.genre.clone());
                }
                what.push(t.lib_songs_count.replace("{n}", &songs.len().to_string()));
                what.push(total(album.duration));
                let artist = (!album.artist_id.is_empty()).then(|| (album.artist.clone(), album.artist_id.clone()));
                out.push(self.lib_header(g, Some(&album.cover), &album.name, &what.join("  ·  "), artist, vec![self.list_buttons(g, songs, &album.name, Some(album), cx)], cx));
                out.push(self.song_table(g, songs, &album.name, false, None, playing.as_deref(), None, cx));
            }
            Ok(LibPage::Artist(artist, albums)) => {
                out.push(self.lib_header(g, Some(&artist.cover), &artist.name, &t.lib_albums_count.replace("{n}", &albums.len().to_string()), None, vec![], cx));
                out.push(self.album_grid(g, albums, wide, cx));
            }
            Ok(LibPage::Playlist(playlist, songs)) => {
                let what = format!("{}  ·  {}", t.lib_songs_count.replace("{n}", &songs.len().to_string()), total(playlist.duration));
                let twice = songs.len() - songs.iter().map(|s| &s.id).collect::<std::collections::HashSet<_>>().len();
                let mut under = vec![self.list_buttons(g, songs, &playlist.name, None, cx), self.playlist_tools(g, &playlist.id, &playlist.name, twice, cx)];
                if !playlist.comment.is_empty() {
                    under.insert(0, text(12.5, g.muted, playlist.comment.clone()).mb(px(8.)).into_any_element());
                }
                out.push(self.lib_header(g, Some(&playlist.cover), &playlist.name, &what, None, under, cx));
                if songs.is_empty() {
                    out.push(text(13., g.muted, t.lib_empty).into_any_element());
                }
                out.push(self.song_table(g, songs, &playlist.name, true, Some(&playlist.id), playing.as_deref(), None, cx));
            }
            Ok(LibPage::Stats(stats)) => out.extend(self.music_stats(g, stats, playing.as_deref(), cx)),
            Ok(LibPage::Search(found, _)) => {
                if found.artists.is_empty() && found.albums.is_empty() && found.songs.is_empty() {
                    out.push(text(14., g.muted, t.lib_no_results).into_any_element());
                }
                if !found.artists.is_empty() {
                    out.push(section_title(g, t.lib_artists).mb(px(8.)).into_any_element());
                    out.push(div().flex().flex_wrap().gap(px(8.)).mb(px(22.)).children(found.artists.iter().enumerate().map(|(k, a)| pill_button(g, SharedString::from(format!("found-artist-{k}")), &a.name, false).on_click(self.music_on(MusicAct::Go(View::Artist(a.id.clone())), cx)))).into_any_element());
                }
                if !found.albums.is_empty() {
                    out.push(section_title(g, t.lib_albums).mb(px(10.)).into_any_element());
                    out.push(self.album_grid(g, &found.albums, wide, cx));
                    out.push(div().h(px(14.)).into_any_element());
                }
                if !found.songs.is_empty() {
                    let View::Search(query) = view else { return out };
                    out.push(section_title(g, t.lib_songs).mb(px(8.)).into_any_element());
                    out.push(self.song_table(g, &found.songs, query, true, None, playing.as_deref(), None, cx));
                }
            }
        }
        out
    }

    /// An album as a card `w` wide: its cover, its name and artist; a play button on the cover when
    /// hovered. `place`: which list it is in (an album may be in several of the page).
    fn album_card(&self, g: &Glass, album: &Album, place: &str, w: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let image = lib_cover(cx, &album.cover, COVER);
        let gid = SharedString::from(format!("album-{place}-{}", album.id));
        let by = if album.year > 0 { format!("{} · {}", album.artist, album.year) } else { album.artist.clone() };
        div()
            .id(gid.clone())
            .group(gid.clone())
            .w(px(w))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(3.))
            .cursor_pointer()
            .child(
                div()
                    .relative()
                    .rounded(px(10.))
                    .border_2()
                    .border_color(gpui::transparent_black())
                    .group_hover(gid.clone(), |s| s.border_color(g.accent))
                    .child(cover(g, image, w - 4., 8.))
                    .child(
                        div()
                            .id(SharedString::from(format!("album-play-{place}-{}", album.id)))
                            .absolute()
                            .right(px(8.))
                            .bottom(px(8.))
                            .size(px(38.))
                            .rounded_full()
                            .bg(g.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(0.)
                            .group_hover(gid.clone(), |s| s.opacity(1.))
                            .hover(|s| s.bg(g.text))
                            .tooltip(super::tree::tooltip(t.lib_play))
                            .child(icon("play", 15., g.on_accent))
                            .on_click(self.music_on(MusicAct::PlayAlbum(album.clone()), cx)),
                    ),
            )
            .child(line(13.5, g.text, album.name.clone()).mt(px(5.)))
            .child(line(11.5, g.muted, by))
            .on_click(self.music_on(MusicAct::Go(View::Album(album.id.clone())), cx))
            .into_any_element()
    }

    /// An album small, on the home page: its cover beside its name and artist; hovered, the cover plays it.
    fn album_tile(&self, g: &Glass, album: &Album, place: &str, w: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let image = lib_cover(cx, &album.cover, COVER);
        let gid = SharedString::from(format!("tile-{place}-{}", album.id));
        div()
            .id(gid.clone())
            .group(gid.clone())
            .w(px(w))
            .h(px(TILE_H))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pr(px(10.))
            .rounded(px(8.))
            .overflow_hidden()
            .bg(g.hover)
            .cursor_pointer()
            .hover(|s| s.bg(g.picked))
            .child(
                div().relative().flex_none().child(cover(g, image, TILE_H, 8.)).child(
                    div()
                        .id(SharedString::from(format!("tile-play-{place}-{}", album.id)))
                        .absolute()
                        .top(px((TILE_H - 32.) / 2.))
                        .left(px((TILE_H - 32.) / 2.))
                        .size(px(32.))
                        .rounded_full()
                        .bg(g.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(0.)
                        .group_hover(gid, |s| s.opacity(1.))
                        .hover(|s| s.bg(g.text))
                        .tooltip(super::tree::tooltip(t.lib_play))
                        .child(icon("play", 13., g.on_accent))
                        .on_click(self.music_on(MusicAct::PlayAlbum(album.clone()), cx)),
                ),
            )
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(line(13., g.text, album.name.clone())).child(line(11.5, g.muted, album.artist.clone())))
            .on_click(self.music_on(MusicAct::Go(View::Album(album.id.clone())), cx))
            .into_any_element()
    }

    fn album_grid(&self, g: &Glass, albums: &[Album], wide: f32, cx: &mut Context<Self>) -> AnyElement {
        if albums.is_empty() {
            let t = self.config.settings.language.strings();
            return text(13., g.muted, t.lib_empty).into_any_element();
        }
        let (_, w) = columns(wide, CARD_W, CARD_GAP);
        let cards: Vec<AnyElement> = albums.iter().map(|a| self.album_card(g, a, "grid", w, cx)).collect();
        div().flex().flex_wrap().gap(px(CARD_GAP)).children(cards).into_any_element()
    }

    /// An album's, an artist's or a playlist's head: the cover, the name, what it holds, the artist as a
    /// link, and `under` (its buttons) beside the cover too: the songs start higher.
    fn lib_header(&self, g: &Glass, cover_id: Option<&str>, title: &str, what: &str, artist: Option<(String, String)>, under: Vec<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let image = cover_id.map(|id| lib_cover(cx, id, COVER_BIG));
        div()
            .flex()
            .items_center()
            .gap(px(22.))
            .mb(px(18.))
            .when_some(image, |d, image| d.child(cover(g, image, 168., 10.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                                        .child(line(28., g.text, title.to_owned()).font_weight(FontWeight::BOLD))
                    .when_some(artist, |d, (name, id)| d.child(div().flex().child(super::trackpage::link("lib-artist", &name, g.accent).text_size(px(15.)).on_click(self.music_on(MusicAct::Go(View::Artist(id)), cx)))))
                    .child(text(12.5, g.muted, what.to_owned()))
                    .when(!under.is_empty(), |d| d.child(div().flex().flex_col().mt(px(8.)).children(under))),
            )
            .into_any_element()
    }

    /// "Play", "Shuffle", and the album's heart.
    fn list_buttons(&self, g: &Glass, songs: &[Song], name: &str, album: Option<&Album>, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let round = |id: &'static str, glyph: &'static str, label: &str, primary: bool, enabled: bool| {
            div()
                .id(id)
                .h(px(36.))
                .px(px(18.))
                .rounded(px(if g.obsidian { 9. } else { 18. }))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.5))
                .when(primary, |d| if g.obsidian { super::obsidian::thick(d, g.accent) } else { d.bg(g.accent) }.text_color(g.on_accent).font_weight(FontWeight::SEMIBOLD))
                .when(!primary && g.obsidian, |d| super::obsidian::raise(d.relative(), g.accent))
                .when(!primary && !g.obsidian, |d| d.bg(g.hover).border_1().border_color(g.edge))
                .when(enabled, |d| d.cursor_pointer().hover(|s| s.opacity(0.85)))
                .when(!enabled, |d| d.opacity(0.45))
                .child(icon(glyph, 13., if primary { g.on_accent } else { g.text }))
                .child(label.to_owned())
        };
        let all = Rc::new(songs.to_vec());
        let mut row = div().flex().flex_none().flex_wrap().items_center().gap(px(10.)).mb(px(14.));
        // Obsidienne: these songs playing, the button pauses them.
        let player = &music(cx).player;
        let here = g.obsidian && player.playing() && player.current.as_ref().is_some_and(|now| songs.iter().any(|s| s.id == now.id));
        let play = match (here, player.paused) {
            (true, false) => round("lib-play", "pause", t.music_pause, true, true),
            (true, true) => round("lib-play", "play", t.music_play, true, true),
            _ => round("lib-play", "play", t.lib_play, true, !songs.is_empty()),
        };
        row = row.child(if here { play.on_click(self.music_on(MusicAct::Toggle, cx)) } else if songs.is_empty() { play } else { play.on_click(self.music_on(MusicAct::Play(all.clone(), 0, name.to_owned()), cx)) });
        let mix = round("lib-shuffle", "shuffle", t.lib_shuffle, false, songs.len() > 1);
        row = row.child(if songs.len() > 1 { mix.on_click(self.music_on(MusicAct::Shuffle(all, name.to_owned()), cx)) } else { mix });
        if !songs.is_empty() {
            let all = Rc::new(songs.to_vec());
            row = row.child(
                round("lib-add", "plus", t.music_pl_add_to, false, true).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.music_act(MusicAct::AddMenu(Some((ev.position, all.clone()))), window, cx);
                    }),
                ),
            );
        }
        if let Some(album) = album {
            let liked = album.starred.is_some();
            row = row.child(
                div()
                    .id("lib-album-like")
                    .size(px(36.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(g.hover))
                    .tooltip(super::tree::tooltip(if liked { t.music_unlike } else { t.music_like }))
                    .child(icon(if liked { "heart-fill" } else { "heart" }, 17., if liked { g.accent } else { g.muted }))
                    .on_click(self.music_on(MusicAct::LikeAlbum(album.clone(), !liked), cx)),
            );
        }
        row.into_any_element()
    }

    /// The songs, a row each: number (or the one playing), title and artist, album, length, heart. A
    /// click plays from that song. `covers`: each with its album's cover (lists of songs from anywhere).
    /// `sight`: only the rows seen are made, from how far down the list, over how much.
    fn song_table(&self, g: &Glass, songs: &[Song], name: &str, covers: bool, playlist: Option<&str>, playing: Option<&str>, sight: Option<(f32, f32)>, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let row_h = if covers { 48. } else { 40. };
        let all = Rc::new(songs.to_vec());
        let (from, to) = sight.map_or((0, songs.len()), |(top, high)| rows_seen(top, high, row_h, songs.len()));
        let mut rows: Vec<AnyElement> = Vec::with_capacity(to - from);
        for (k, song) in songs.iter().enumerate().take(to).skip(from) {
            let current = playing == Some(song.id.as_str());
            let gid = SharedString::from(format!("song-{k}"));
            let color = if current { g.accent } else { g.text };
            let number = if current { "♪".to_owned() } else if covers { (k + 1).to_string() } else { song.track.max(k as u32 + 1).to_string() };
            let liked = song.liked();
            // (On the narrower slab, the album goes with the artist.)
            let by = if covers && sight.is_some() && !song.album.is_empty() { format!("{}  ·  {}", song.artist, song.album) } else { song.artist.clone() };
            let image = if covers { Some(lib_cover(cx, &song.cover, COVER)) } else { None };
            rows.push(
                div()
                    .id(gid.clone())
                    .group(gid.clone())
                    .h(px(row_h))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(current && g.obsidian, |d| super::obsidian::raise(d.relative(), g.accent))
                    .when(current && !g.obsidian, |d| d.bg(g.picked))
                    .when(!current, |d| d.hover(|s| s.bg(with_alpha_hsla(g.hover, g.hover.a * 0.9))))
                    .child(
                        div()
                            .w(px(24.))
                            .flex_none()
                            .relative()
                            .flex()
                            .justify_center()
                            .text_size(px(12.5))
                            .child(div().text_color(if current { g.accent } else { g.muted }).when(!current, |d| d.group_hover(gid.clone(), |s| s.opacity(0.))).child(number))
                            .when(!current, |d| d.child(div().absolute().top_0().left_0().size_full().flex().items_center().justify_center().opacity(0.).group_hover(gid.clone(), |s| s.opacity(1.)).child(icon("play", 11., g.accent)))),
                    )
                    .when_some(image, |d, image| d.child(cover(g, image, 36., 4.)))
                    .child(div().flex().flex_col().flex_1().min_w_0().gap(px(1.)).child(line(13.5, color, song.title.clone()).line_height(px(18.))).child(line(11.5, g.muted, by).line_height(px(15.))))
                    .when(covers && sight.is_none(), |d| d.child(line(12.5, g.muted, song.album.clone()).w(gpui::relative(0.28)).max_w(px(280.)).flex_shrink()))
                    // A playlist's: moved up or down, taken out.
                    .when_some(playlist, |d, id| {
                        let small = |key: &str, glyph: &'static str, tip: &'static str, enabled: bool| {
                            div()
                                .id(SharedString::from(format!("song-{key}-{k}")))
                                .size(px(26.))
                                .flex_none()
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(0.)
                                .when(enabled, |d| d.group_hover(gid.clone(), |s| s.opacity(1.)).cursor_pointer().hover(|s| s.bg(g.hover)))
                                .tooltip(super::tree::tooltip(tip))
                                .child(icon(glyph, 13., g.muted))
                        };
                        let n = songs.len();
                        d.child(small("up", "arrow-up", t.music_pl_up, k > 0).when(k > 0, |d| d.on_click(self.music_on(MusicAct::MoveInPlaylist(id.to_owned(), k, k - 1), cx))))
                            .child(small("down", "arrow-down", t.music_pl_down, k + 1 < n).when(k + 1 < n, |d| d.on_click(self.music_on(MusicAct::MoveInPlaylist(id.to_owned(), k, k + 1), cx))))
                            .child(small("remove", "x", t.music_pl_remove, true).on_click(self.music_on(MusicAct::RemoveFromPlaylist(id.to_owned(), k), cx)))
                    })
                    // Into a playlist (another, from a playlist).
                    .child(div().opacity(0.).group_hover(gid.clone(), |s| s.opacity(1.)).child(self.add_button(g, SharedString::from(format!("song-add-{k}")), Rc::new(vec![song.clone()]), cx)))
                    .child(
                        div()
                            .id(SharedString::from(format!("song-like-{k}")))
                            .size(px(26.))
                            .flex_none()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(!liked, |d| d.opacity(0.).group_hover(gid.clone(), |s| s.opacity(1.)))
                            .hover(|s| s.bg(g.hover))
                            .tooltip(super::tree::tooltip(if liked { t.music_unlike } else { t.music_like }))
                            .child(icon(if liked { "heart-fill" } else { "heart" }, 14., if liked { g.accent } else { g.muted }))
                            .on_click(self.music_on(MusicAct::Like(song.clone(), !liked), cx)),
                    )
                    .child(div().w(px(44.)).flex_none().flex().justify_end().child(text(12.5, g.muted, clock(song.duration as f32))))
                    .on_click(self.music_on(MusicAct::Play(all.clone(), k, name.to_owned()), cx))
                    .into_any_element(),
            );
        }
        div().flex().flex_col().pt(px(from as f32 * row_h)).pb(px((songs.len() - to) as f32 * row_h)).children(rows).into_any_element()
    }
}

impl Shell {
    /// A playlist's own buttons: rename (its name typed in place), delete (asked twice).
    fn playlist_tools(&self, g: &Glass, id: &str, name: &str, twice: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = self.config.settings.language.strings();
        let Some(ui) = self.music_ui.as_ref() else { return div().into_any_element() };
        let renaming = ui.naming == Some(Naming::Rename(id.to_owned()));
        let deleting = ui.deleting.as_ref().is_some_and(|(d, at)| d == id && at.elapsed() < Duration::from_secs(4));
        let mut row = div().flex().items_center().gap(px(8.)).mb(px(14.));
        if renaming {
            row = row.child(div().w(px(320.)).child(super::dbpage::field_box(g, ui.name.clone()).h(px(32.)))).child(pill_button(g, "pl-rename-cancel", t.cancel, false).on_click(self.music_on(MusicAct::Naming(None), cx)));
        } else {
            row = row.child(
                pill_button(g, "pl-rename", t.music_pl_rename, false).child(div().ml(px(6.)).child(icon("pencil", 12., g.muted))).on_click(self.music_on(MusicAct::Naming(Some(Naming::Rename(id.to_owned()))), cx)),
            );
        }
        let delete = div()
            .id("pl-delete")
            .h(px(28.))
            .px(px(12.))
            .rounded(px(if g.obsidian { 8. } else { 14. }))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .text_size(px(12.5))
            .border_1()
            .map(|d| if deleting { d.bg(crate::ui::colors::danger()).border_color(crate::ui::colors::danger()).text_color(g.on_accent) } else { d.bg(g.hover).border_color(g.edge).hover(|s| s.bg(g.picked)) })
            .child(icon("trash", 12., if deleting { g.on_accent } else { g.muted }))
            .child(if deleting { t.music_pl_delete_confirm } else { t.music_pl_delete })
            .on_click(self.music_on(MusicAct::DeletePlaylist(id.to_owned(), name.to_owned()), cx));
        // Songs there more than once: taken out (kept where they first come).
        if twice > 0 {
            let label = if twice == 1 { t.music_pl_dedupe_one.to_owned() } else { t.music_pl_dedupe.replace("{n}", &twice.to_string()) };
            row = row.child(pill_button(g, "pl-dedupe", &label, false).on_click(self.music_on(MusicAct::Dedupe(id.to_owned()), cx)));
        }
        row.child(delete).into_any_element()
    }

    /// The playlists to add the songs to (with how many each holds), and a new one, named in place.
    fn music_add_menu(&self, g: &Glass, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ui = self.music_ui.as_ref()?;
        let (at, songs) = ui.add_menu.clone()?;
        let t = self.config.settings.language.strings();
        let creating = ui.naming == Some(Naming::Create);
        let item = |id: SharedString, glyph: &'static str, label: String| {
            div().id(id).h(px(30.)).flex_none().px(px(10.)).rounded(px(7.)).flex().items_center().gap(px(8.)).cursor_pointer().text_size(px(13.)).hover(|s| s.bg(g.hover)).child(icon(glyph, 13., g.muted)).child(div().flex_1().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(label))
        };
        let head = if songs.len() == 1 { format!("{}  ·  {}", t.music_pl_add_to, songs[0].title) } else { format!("{}  ·  {}", t.music_pl_add_to, t.lib_songs_count.replace("{n}", &songs.len().to_string())) };
        let mut rows: Vec<AnyElement> = vec![div().px(px(10.)).pt(px(4.)).pb(px(4.)).text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(g.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(head.to_uppercase()).into_any_element()];
        if creating {
            rows.push(div().px(px(4.)).py(px(2.)).child(super::dbpage::field_box(g, ui.name.clone()).h(px(30.))).into_any_element());
        } else {
            rows.push(item("add-new".into(), "plus", t.music_pl_new.to_owned()).text_color(g.accent).on_click(self.music_on(MusicAct::Naming(Some(Naming::Create)), cx)).into_any_element());
        }
        rows.push(div().h(px(1.)).mx(px(6.)).my(px(4.)).bg(g.edge).into_any_element());
        match music(cx).lib.pages.get(&View::Playlists) {
            None => rows.push(div().px(px(10.)).py(px(6.)).text_size(px(12.)).text_color(g.muted).child(t.music_loading).into_any_element()),
            Some(Err(e)) => rows.push(div().px(px(10.)).py(px(6.)).text_size(px(12.)).text_color(crate::ui::colors::danger()).child(e.clone()).into_any_element()),
            Some(Ok(LibPage::Playlists(list))) => {
                if list.is_empty() {
                    rows.push(div().px(px(10.)).py(px(6.)).text_size(px(12.)).text_color(g.muted).child(t.music_pl_none).into_any_element());
                }
                for (k, p) in list.iter().enumerate() {
                    rows.push(item(SharedString::from(format!("add-to-{k}")), "list", p.name.clone()).child(text(11.5, g.muted, p.songs.to_string())).on_click(self.music_on(MusicAct::AddTo(p.id.clone(), p.name.clone()), cx)).into_any_element());
                }
            }
            Some(Ok(_)) => {}
        }
        let panel = glass_panel(g)
            .id("music-add-menu")
            .bg(with_alpha_hsla(g.panel, 0.97))
            .w(px(290.))
            .max_h(px(420.))
            .overflow_y_scroll()
            .p(px(6.))
            .rounded(px(14.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| this.music_act(MusicAct::AddMenu(None), window, cx)))
            .children(rows);
        Some(deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(panel)).with_priority(2).into_any_element())
    }
}

impl Shell {
    /// Development: the page opened on a place, comma separated steps — `albums` `artists` `liked`
    /// `playlists` `album:<id>` `artist:<id>` `playlist:<id>` `search:<text>`, `radio` (all genres
    /// playing), `picker` (the radio's list open), `pickliked` (its liked songs unfolded).
    pub(super) fn music_steps(&mut self, steps: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_music(None, window, cx);
        for step in steps.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let act = match step.split_once(':') {
                Some(("album", id)) => MusicAct::Go(View::Album(id.into())),
                Some(("artist", id)) => MusicAct::Go(View::Artist(id.into())),
                Some(("playlist", id)) => MusicAct::Go(View::Playlist(id.into())),
                Some(("search", q)) => MusicAct::Go(View::Search(q.into())),
                _ => match step {
                    "albums" => MusicAct::Go(View::Albums(AlbumOrder::Newest)),
                    "artists" => MusicAct::Go(View::Artists),
                    "liked" => MusicAct::Go(View::Liked),
                    "playlists" => MusicAct::Go(View::Playlists),
                    "stats" => MusicAct::Go(View::Stats),
                    "radio" => MusicAct::Radio(Station::Genre(None), None),
                    "picker" => MusicAct::Picker(Some(point(px(150.), px(420.)))),
                    "pickliked" => MusicAct::PickerLiked,
                    _ => continue,
                },
            };
            self.music_act(act, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_fill_the_line_without_going_past_it() {
        for wide in [120., 300., 914., 1500., 2600.] {
            let (n, w) = columns(wide, CARD_W, CARD_GAP);
            let line = n as f32 * w + (n - 1) as f32 * CARD_GAP;
            assert!(line <= wide && wide - line < n as f32 + 1., "{wide}: {n} of {w}");
        }
        assert_eq!(columns(100., CARD_W, CARD_GAP).0, 1);
    }

    #[test]
    fn only_the_rows_seen_are_made() {
        assert_eq!(rows_seen(0., 400., 40., 14), (0, 14));
        assert_eq!(rows_seen(0., 400., 40., 1000), (0, 16));
        assert_eq!(rows_seen(4000., 400., 40., 1000), (94, 116));
        // Pulled above the top, past the end, nothing to show.
        assert_eq!(rows_seen(-50., 400., 40., 1000), (0, 16));
        assert_eq!(rows_seen(90_000., 400., 40., 1000), (1000, 1000));
        assert_eq!(rows_seen(0., 400., 40., 0), (0, 0));
    }
}
