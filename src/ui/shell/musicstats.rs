//! What was listened to most: each song heard well enough (half of it, or four minutes) is written
//! down here, in music-plays.json, and the library's « Statistics » place counts them by period — the
//! songs, albums and artists most played, the time spent, the days. The Subsonic server keeps only its
//! own counts (no list of the songs most played), hence this history of Ronnie's own.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, Context, FontWeight, MouseButton, MouseDownEvent, SharedString, div, prelude::*, px,
};
use serde::{Deserialize, Serialize};

use super::musicdata::{COVER, View};
use super::musicpage::{MusicAct, cover, lib_cover, pill_button, section_title, total};
use super::trackpage::{line, text};
use super::{Shell, with_alpha_hsla};
use crate::subsonic::Song;
use crate::ui::colors::Glass;
use crate::ui::icons::icon;

/// The plays kept at most: the oldest go beyond (years of listening).
const KEPT: usize = 50_000;
/// The rows of each top.
const TOP_SONGS: usize = 25;
const TOP_ALBUMS: usize = 12;
const TOP_ARTISTS: usize = 12;

/// The history as written: each song once, then the plays (when, which).
#[derive(Serialize, Deserialize, Default)]
struct Store {
    #[serde(default)]
    songs: HashMap<String, Song>,
    /// Seconds since 1970, and the song's id.
    #[serde(default)]
    plays: Vec<(i64, String)>,
}

/// The plays, read the first time they are wanted; written when they changed.
#[derive(Default)]
pub(super) struct Plays {
    loaded: bool,
    store: Store,
    dirty: bool,
}

fn path() -> Option<std::path::PathBuf> {
    crate::config::config_dir().map(|d| d.join("music-plays.json"))
}

impl Plays {
    fn ensure(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        self.store = match crate::config::load(path()) {
            Ok(store) => store,
            Err(e) => {
                crate::log::error(&format!("music: {e:#}"));
                Store::default()
            }
        };
    }

    /// A song heard: counted.
    pub(super) fn record(&mut self, song: Song) {
        self.ensure();
        self.store
            .plays
            .push((chrono::Local::now().timestamp(), song.id.clone()));
        self.store.songs.insert(song.id.clone(), song);
        if self.store.plays.len() > KEPT {
            let extra = self.store.plays.len() - KEPT;
            self.store.plays.drain(..extra);
            let kept: std::collections::HashSet<&String> =
                self.store.plays.iter().map(|(_, id)| id).collect();
            let gone: Vec<String> = self
                .store
                .songs
                .keys()
                .filter(|id| !kept.contains(id))
                .cloned()
                .collect();
            for id in gone {
                self.store.songs.remove(&id);
            }
        }
        self.dirty = true;
    }

    /// Written in the background when it changed (a few times an hour at most: a song each time).
    pub(super) fn save(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let (Some(path), Ok(json)) = (path(), serde_json::to_string(&self.store)) else {
            return;
        };
        std::thread::spawn(move || {
            if let Err(e) = crate::claude::write_atomic(&path, &json) {
                crate::log::error(&format!("music: plays: {e}"));
            }
        });
    }

    /// A song liked or no longer: kept so in the history.
    pub(super) fn set_liked(&mut self, id: &str, starred: Option<String>) {
        if let Some(song) = self.store.songs.get_mut(id) {
            song.starred = starred;
        }
    }
}

/// The period the statistics count.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Period {
    Week,
    #[default]
    Month,
    Year,
    All,
}

impl Period {
    const ALL: [Period; 4] = [Period::Week, Period::Month, Period::Year, Period::All];

    fn label(self, t: &crate::i18n::Strings) -> &'static str {
        match self {
            Period::Week => t.stats_week,
            Period::Month => t.stats_month,
            Period::Year => t.stats_year,
            Period::All => t.stats_all,
        }
    }

    fn days(self) -> Option<i64> {
        match self {
            Period::Week => Some(7),
            Period::Month => Some(30),
            Period::Year => Some(365),
            Period::All => None,
        }
    }
}

/// What a period holds, counted.
struct Counted {
    plays: usize,
    seconds: u64,
    songs: Vec<(Song, usize)>,
    /// Album id, its name, artist, cover; plays.
    albums: Vec<(String, String, String, String, usize)>,
    /// Artist id (may be empty), name, a cover of theirs; plays.
    artists: Vec<(String, String, String, usize)>,
    /// The bars: a label, plays.
    bars: Vec<(String, usize)>,
    first: Option<i64>,
    distinct: usize,
    artist_count: usize,
}

fn count(store: &Store, period: Period) -> Counted {
    let now = chrono::Local::now();
    let from = period.days().map(|d| now.timestamp() - d * 86_400);
    let plays: Vec<&(i64, String)> = store
        .plays
        .iter()
        .filter(|(at, _)| from.is_none_or(|f| *at >= f))
        .collect();
    let mut by_song: HashMap<&str, usize> = HashMap::new();
    let mut seconds = 0u64;
    for (_, id) in &plays {
        *by_song.entry(id.as_str()).or_default() += 1;
        seconds += store.songs.get(id).map_or(0, |s| u64::from(s.duration));
    }
    let mut songs: Vec<(Song, usize)> = by_song
        .iter()
        .filter_map(|(id, n)| Some((store.songs.get(*id)?.clone(), *n)))
        .collect();
    songs.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.title.to_lowercase().cmp(&b.0.title.to_lowercase()))
    });
    let mut albums: HashMap<String, (String, String, String, usize)> = HashMap::new();
    let mut artists: HashMap<String, (String, String, String, usize)> = HashMap::new();
    for (song, n) in &songs {
        if !song.album_id.is_empty() {
            let a = albums.entry(song.album_id.clone()).or_insert_with(|| {
                (
                    song.album.clone(),
                    song.artist.clone(),
                    song.cover.clone(),
                    0,
                )
            });
            a.3 += n;
        }
        let key = if song.artist_id.is_empty() {
            song.artist.to_lowercase()
        } else {
            song.artist_id.clone()
        };
        if !song.artist.is_empty() {
            let a = artists.entry(key).or_insert_with(|| {
                (
                    song.artist_id.clone(),
                    song.artist.clone(),
                    song.cover.clone(),
                    0,
                )
            });
            a.3 += n;
        }
    }
    let mut albums: Vec<_> = albums
        .into_iter()
        .map(|(id, (name, artist, cover, n))| (id, name, artist, cover, n))
        .collect();
    albums.sort_by(|a, b| b.4.cmp(&a.4).then_with(|| a.1.cmp(&b.1)));
    albums.truncate(TOP_ALBUMS);
    let artist_count = artists.len();
    let distinct = songs.len();
    let mut artists: Vec<_> = artists.into_values().collect();
    artists.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.1.cmp(&b.1)));
    artists.truncate(TOP_ARTISTS);
    // The bars: a day each over a week or a month, a month each over a year or more (the last 12).
    let local = |at: i64| {
        chrono::DateTime::from_timestamp(at, 0)
            .map(|d| d.with_timezone(&chrono::Local).date_naive())
    };
    let today = now.date_naive();
    let bars = match period {
        Period::Week | Period::Month => {
            let days = period.days().unwrap_or(7);
            (0..days)
                .rev()
                .map(|back| {
                    let day = today - chrono::Duration::days(back);
                    let n = plays
                        .iter()
                        .filter(|(at, _)| local(*at) == Some(day))
                        .count();
                    (day.format("%d/%m").to_string(), n)
                })
                .collect()
        }
        Period::Year | Period::All => {
            use chrono::Datelike;
            let month = |d: chrono::NaiveDate| d.year() * 12 + d.month0() as i32;
            let this = month(today);
            (0..12)
                .rev()
                .map(|back| {
                    let m = this - back;
                    let n = plays
                        .iter()
                        .filter(|(at, _)| local(*at).map(month) == Some(m))
                        .count();
                    (format!("{:02}/{:02}", m % 12 + 1, (m / 12) % 100), n)
                })
                .collect()
        }
    };
    songs.truncate(TOP_SONGS);
    Counted {
        plays: plays.len(),
        seconds,
        songs,
        albums,
        artists,
        bars,
        first: store.plays.first().map(|(at, _)| *at),
        distinct,
        artist_count,
    }
}

fn plays_label(t: &crate::i18n::Strings, n: usize) -> String {
    if n == 1 {
        t.stats_count_one.to_owned()
    } else {
        t.stats_count.replace("{n}", &n.to_string())
    }
}

impl Shell {
    /// The statistics' place: the period, the figures, the days, then the tops.
    pub(super) fn music_stats(
        &self,
        g: &Glass,
        period: Period,
        playing: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = self.config.settings.language.strings();
        let fr = self.config.settings.language == crate::i18n::Lang::Fr;
        let counted = {
            let stats = &mut cx.global_mut::<super::Shared>().music.stats;
            stats.ensure();
            count(&stats.store, period)
        };
        let mut out: Vec<AnyElement> = Vec::new();
        out.push(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .mb(px(6.))
                .child(
                    line(28., g.text, t.stats_title)
                        .font_weight(FontWeight::BOLD)
                        .flex_none(),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .children(Period::ALL.iter().map(|p| {
                            pill_button(
                                g,
                                SharedString::from(format!("stats-period-{p:?}")),
                                p.label(t),
                                *p == period,
                            )
                            .on_click(self.music_on(MusicAct::StatsPeriod(*p), cx))
                        })),
                )
                .into_any_element(),
        );
        let since = match counted
            .first
            .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
        {
            Some(at) => t.stats_since.replace(
                "{date}",
                &at.with_timezone(&chrono::Local)
                    .format(if fr { "%d/%m/%Y" } else { "%Y-%m-%d" })
                    .to_string(),
            ),
            None => t.stats_since_now.to_owned(),
        };
        out.push(text(12., g.muted, since).mb(px(18.)).into_any_element());

        // The figures.
        let (distinct, artists_count) = (counted.distinct, counted.artist_count);
        let tile = |label: &'static str, value: String, glyph: &'static str| {
            div()
                .flex_1()
                .min_w(px(150.))
                .p(px(16.))
                .rounded(px(12.))
                .bg(g.hover)
                .border_1()
                .border_color(g.edge)
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(icon(glyph, 13., g.accent))
                        .child(text(12., g.muted, label)),
                )
                .child(text(24., g.text, value).font_weight(FontWeight::BOLD))
        };
        out.push(
            div()
                .flex()
                .flex_wrap()
                .gap(px(12.))
                .mb(px(22.))
                .child(tile(t.stats_plays, counted.plays.to_string(), "play"))
                .child(tile(
                    t.stats_time,
                    total(counted.seconds.min(u64::from(u32::MAX)) as u32),
                    "clock",
                ))
                .child(tile(t.stats_songs, distinct.to_string(), "music"))
                .child(tile(t.stats_artists, artists_count.to_string(), "user"))
                .into_any_element(),
        );
        if counted.plays == 0 {
            out.push(
                text(14., g.muted, t.stats_empty)
                    .mb(px(22.))
                    .into_any_element(),
            );
        } else {
            // The days (or months), as bars.
            let max = counted
                .bars
                .iter()
                .map(|(_, n)| *n)
                .max()
                .unwrap_or(0)
                .max(1);
            let few = counted.bars.len() <= 12;
            out.push(
                section_title(g, t.stats_activity)
                    .mb(px(10.))
                    .into_any_element(),
            );
            out.push(
                div()
                    .h(px(150.))
                    .flex()
                    .items_end()
                    .gap(px(if few { 10. } else { 4. }))
                    .mb(px(24.))
                    .p(px(14.))
                    .rounded(px(12.))
                    .bg(g.hover)
                    .border_1()
                    .border_color(g.edge)
                    .children(counted.bars.iter().enumerate().map(|(k, (label, n))| {
                        let h = 92. * *n as f32 / max as f32;
                        // Over a month, a date every fifth bar (and the last).
                        let show = few || k % 5 == 0 || k + 1 == counted.bars.len();
                        div()
                            .id(("stats-bar", k))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .justify_end()
                            .items_center()
                            .gap(px(4.))
                            .tooltip(super::tree::tooltip(format!(
                                "{label} · {}",
                                plays_label(t, *n)
                            )))
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(36.))
                                    .h(px(h.max(if *n > 0 { 3. } else { 1. })))
                                    .rounded_t(px(4.))
                                    .bg(if *n > 0 {
                                        g.accent
                                    } else {
                                        with_alpha_hsla(g.muted, 0.25)
                                    }),
                            )
                            .child(
                                div()
                                    .h(px(14.))
                                    .text_size(px(10.))
                                    .text_color(g.muted)
                                    .whitespace_nowrap()
                                    .when(show, |d| d.child(label.clone())),
                            )
                    }))
                    .into_any_element(),
            );

            // The songs most played.
            let songs: Rc<Vec<Song>> =
                Rc::new(counted.songs.iter().map(|(s, _)| s.clone()).collect());
            out.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .mb(px(8.))
                    .child(section_title(g, t.stats_top_songs))
                    .child(div().flex_1())
                    .child(
                        pill_button(g, "stats-play-top", t.stats_play_top, false).on_click(
                            self.music_on(
                                MusicAct::Play(songs.clone(), 0, t.stats_top_songs.to_owned()),
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
            );
            let mut rows = div().flex().flex_col().mb(px(24.));
            for (k, (song, n)) in counted.songs.iter().enumerate() {
                let current = playing == Some(song.id.as_str());
                let image = lib_cover(cx, &song.cover, COVER);
                let gid = SharedString::from(format!("stats-song-{k}"));
                let one = Rc::new(vec![song.clone()]);
                rows = rows.child(
                    div()
                        .id(gid.clone())
                        .group(gid.clone())
                        .h(px(48.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(current, |d| d.bg(g.picked))
                        .when(!current, |d| {
                            d.hover(|s| s.bg(with_alpha_hsla(g.hover, g.hover.a * 0.9)))
                        })
                        .child(
                            div()
                                .w(px(24.))
                                .flex_none()
                                .flex()
                                .justify_center()
                                .text_size(px(13.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if k < 3 { g.accent } else { g.muted })
                                .child(if current {
                                    "♪".to_owned()
                                } else {
                                    (k + 1).to_string()
                                }),
                        )
                        .child(cover(g, image, 36., 4.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(1.))
                                .child(line(
                                    13.5,
                                    if current { g.accent } else { g.text },
                                    song.title.clone(),
                                ))
                                .child(line(11.5, g.muted, song.artist.clone())),
                        )
                        .child(
                            line(12.5, g.muted, song.album.clone())
                                .w(gpui::relative(0.28))
                                .max_w(px(280.))
                                .flex_shrink(),
                        )
                        .child(self.add_button(
                            g,
                            SharedString::from(format!("stats-add-{k}")),
                            one,
                            cx,
                        ))
                        .child(
                            div()
                                .w(px(84.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .child(text(12.5, g.muted, plays_label(t, *n))),
                        )
                        .on_click(self.music_on(
                            MusicAct::Play(songs.clone(), k, t.stats_top_songs.to_owned()),
                            cx,
                        )),
                );
            }
            out.push(rows.into_any_element());

            // The albums.
            if !counted.albums.is_empty() {
                out.push(
                    section_title(g, t.stats_top_albums)
                        .mb(px(10.))
                        .into_any_element(),
                );
                let mut grid = div().flex().flex_wrap().gap(px(16.)).mb(px(24.));
                for (k, (id, name, artist, cover_id, n)) in counted.albums.iter().enumerate() {
                    let image = lib_cover(cx, cover_id, COVER);
                    let gid = SharedString::from(format!("stats-album-{k}"));
                    grid = grid.child(
                        div()
                            .id(gid.clone())
                            .group(gid.clone())
                            .w(px(150.))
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
                                    .child(cover(g, image, 146., 8.))
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(6.))
                                            .left(px(6.))
                                            .px(px(7.))
                                            .py(px(1.))
                                            .rounded(px(8.))
                                            .bg(with_alpha_hsla(g.panel, 0.85))
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::BOLD)
                                            .child(format!("#{}", k + 1)),
                                    ),
                            )
                            .child(line(13., g.text, name.clone()).mt(px(5.)))
                            .child(line(11.5, g.muted, artist.clone()))
                            .child(text(11.5, g.accent, plays_label(t, *n)))
                            .on_click(self.music_on(MusicAct::Go(View::Album(id.clone())), cx)),
                    );
                }
                out.push(grid.into_any_element());
            }

            // The artists.
            if !counted.artists.is_empty() {
                out.push(
                    section_title(g, t.stats_top_artists)
                        .mb(px(10.))
                        .into_any_element(),
                );
                let max = counted.artists.first().map_or(1, |a| a.3).max(1);
                let mut list = div().flex().flex_col().gap(px(4.)).mb(px(24.));
                for (k, (id, name, cover_id, n)) in counted.artists.iter().enumerate() {
                    let image = lib_cover(cx, cover_id, COVER);
                    let row = div()
                        .id(("stats-artist", k))
                        .h(px(44.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .child(
                            div()
                                .w(px(24.))
                                .flex_none()
                                .flex()
                                .justify_center()
                                .text_size(px(13.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if k < 3 { g.accent } else { g.muted })
                                .child((k + 1).to_string()),
                        )
                        .child(cover(g, image, 34., 17.))
                        .child(line(13.5, g.text, name.clone()).w(px(220.)).flex_none())
                        .child(
                            div().flex_1().h(px(8.)).rounded(px(4.)).bg(g.hover).child(
                                div()
                                    .h_full()
                                    .rounded(px(4.))
                                    .bg(with_alpha_hsla(g.accent, 0.8))
                                    .w(gpui::relative(*n as f32 / max as f32)),
                            ),
                        )
                        .child(
                            div()
                                .w(px(84.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .child(text(12.5, g.muted, plays_label(t, *n))),
                        );
                    let row = if id.is_empty() {
                        row
                    } else {
                        row.cursor_pointer()
                            .hover(|s| s.bg(g.hover))
                            .on_click(self.music_on(MusicAct::Go(View::Artist(id.clone())), cx))
                    };
                    list = list.child(row);
                }
                out.push(list.into_any_element());
            }
        }
        // The server's own count, over all time (other players included).
        out.push(
            div()
                .flex()
                .child(
                    super::trackpage::link(
                        "stats-server",
                        &format!("{}  →", t.stats_server),
                        g.accent,
                    )
                    .on_click(self.music_on(
                        MusicAct::Go(View::Albums(crate::subsonic::AlbumOrder::Frequent)),
                        cx,
                    )),
                )
                .into_any_element(),
        );
        out
    }

    /// A song's « + »: the list of playlists to add it to, opened under the pointer.
    pub(super) fn add_button(
        &self,
        g: &Glass,
        id: SharedString,
        songs: Rc<Vec<Song>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.config.settings.language.strings();
        div()
            .id(id)
            .size(px(26.))
            .flex_none()
            .rounded(px(5.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(g.hover))
            .tooltip(super::tree::tooltip(t.music_pl_add_to))
            .child(icon("plus", 14., g.muted))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.music_act(
                        MusicAct::AddMenu(Some((ev.position, songs.clone()))),
                        window,
                        cx,
                    );
                }),
            )
            .on_click(|_, _, cx| cx.stop_propagation())
            .into_any_element()
    }
}
