//! What was listened to most, as the Subsonic server counts it: every player of the account (the phone,
//! other computers, Ronnie) since the server started counting. The server keeps a count per album and
//! per song, not the plays themselves: no period, all time only.
//!
//! The albums come from its « most played » list, with their counts. The songs most played are read
//! from those albums, in that order, until no album left can hold a song played more than the last of
//! the top (a song is never played more than its album). The artists add up their albums.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, Context, FontWeight, MouseButton, MouseDownEvent, SharedString, div, prelude::*, px,
};

use super::musicdata::{COVER, View};
use super::musicpage::{MusicAct, cover, lib_cover, pill_button, section_title, total};
use super::trackpage::{line, text};
use super::{Shell, with_alpha_hsla};
use crate::subsonic::{Album, AlbumOrder, Failure, Server, Song};
use crate::ui::colors::Glass;
use crate::ui::icons::icon;

const TOP_SONGS: usize = 25;
const TOP_ALBUMS: usize = 12;
const TOP_ARTISTS: usize = 12;
/// Albums read for their songs, at most.
const ALBUMS_READ: usize = 60;
/// Albums asked for at a time (getAlbumList2's most), and pages at most.
const PAGE: u32 = 500;
const PAGES: u32 = 4;

/// An artist of the top: id (may be empty), name, a cover of theirs, plays.
pub(super) type TopArtist = (String, String, String, u64);

/// What the server counts.
#[derive(Clone, Debug, Default)]
pub(super) struct ServerStats {
    /// The server gives the counts (else: its order only, no numbers).
    pub counted: bool,
    pub plays: u64,
    /// About: each album's plays times its songs' mean length.
    pub seconds: u64,
    pub albums_played: usize,
    pub artists_played: usize,
    pub songs: Vec<Song>,
    pub albums: Vec<Album>,
    pub artists: Vec<TopArtist>,
    pub recent: Vec<Album>,
}

/// Asked of the server (in the library's thread).
pub(super) fn gather(server: &Server) -> Result<ServerStats, Failure> {
    let mut albums: Vec<Album> = Vec::new();
    for page in 0..PAGES {
        let got = server.albums(AlbumOrder::Frequent, PAGE, page * PAGE)?;
        let (n, done) = (got.len(), got.iter().any(|a| a.plays == 0));
        albums.extend(got);
        if n < PAGE as usize || done {
            break;
        }
    }
    let counted = albums.iter().any(|a| a.plays > 0);
    if counted {
        albums.retain(|a| a.plays > 0);
        albums.sort_by(|a, b| b.plays.cmp(&a.plays));
    }
    let recent = server.albums(AlbumOrder::Recent, TOP_ALBUMS as u32, 0)?;
    // The songs, from the albums most played, a few at a time.
    let mut songs: Vec<Song> = Vec::new();
    if counted {
        for chunk in albums
            .iter()
            .take(ALBUMS_READ)
            .collect::<Vec<_>>()
            .chunks(8)
        {
            // No album left can beat the last of the top.
            let floor = if songs.len() >= TOP_SONGS {
                songs[TOP_SONGS - 1].plays
            } else {
                0
            };
            if floor > 0 && chunk[0].plays <= floor {
                break;
            }
            let read: Vec<Vec<Song>> = std::thread::scope(|scope| {
                let jobs: Vec<_> = chunk
                    .iter()
                    .map(|a| {
                        scope.spawn(move || server.album(&a.id).map(|(_, s)| s).unwrap_or_default())
                    })
                    .collect();
                jobs.into_iter()
                    .map(|j| j.join().unwrap_or_default())
                    .collect()
            });
            songs.extend(read.into_iter().flatten().filter(|s| s.plays > 0));
            songs.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| a.title.cmp(&b.title)));
            songs.truncate(TOP_SONGS);
        }
    }
    // The artists, adding up their albums.
    let mut by_artist: HashMap<String, TopArtist> = HashMap::new();
    for a in &albums {
        let key = if a.artist_id.is_empty() {
            a.artist.to_lowercase()
        } else {
            a.artist_id.clone()
        };
        let entry = by_artist
            .entry(key)
            .or_insert_with(|| (a.artist_id.clone(), a.artist.clone(), a.cover.clone(), 0));
        entry.3 += a.plays;
    }
    let artists_played = by_artist.len();
    let mut artists: Vec<TopArtist> = by_artist.into_values().collect();
    artists.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.1.cmp(&b.1)));
    artists.truncate(TOP_ARTISTS);
    let plays = albums.iter().map(|a| a.plays).sum();
    let seconds = albums
        .iter()
        .map(|a| a.plays * u64::from(a.duration) / u64::from(a.songs.max(1)))
        .sum();
    let albums_played = albums.len();
    albums.truncate(if counted { TOP_ALBUMS } else { TOP_ALBUMS * 2 });
    Ok(ServerStats {
        counted,
        plays,
        seconds,
        albums_played,
        artists_played,
        songs,
        albums,
        artists,
        recent,
    })
}

fn plays_label(t: &crate::i18n::Strings, n: u64) -> String {
    if n == 1 {
        t.stats_count_one.to_owned()
    } else {
        t.stats_count.replace("{n}", &n.to_string())
    }
}

impl Shell {
    /// The statistics' place: the figures, then the tops, then what was played lately.
    pub(super) fn music_stats(
        &self,
        g: &Glass,
        s: &ServerStats,
        playing: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = self.config.settings.language.strings();
        let mut out: Vec<AnyElement> = Vec::new();
        out.push(
            line(28., g.text, t.stats_title)
                .font_weight(FontWeight::BOLD)
                .mb(px(6.))
                .into_any_element(),
        );
        out.push(
            text(
                12.,
                g.muted,
                if s.counted {
                    t.stats_server_note
                } else {
                    t.stats_no_counts
                },
            )
            .mb(px(18.))
            .into_any_element(),
        );

        // The figures.
        if s.counted {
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
                    .mb(px(24.))
                    .child(tile(t.stats_plays, s.plays.to_string(), "play"))
                    .child(tile(
                        t.stats_time,
                        format!("≈ {}", total(s.seconds.min(u64::from(u32::MAX)) as u32)),
                        "clock",
                    ))
                    .child(tile(t.stats_albums, s.albums_played.to_string(), "disc"))
                    .child(tile(t.stats_artists, s.artists_played.to_string(), "user"))
                    .into_any_element(),
            );
        }
        if s.albums.is_empty() && s.recent.is_empty() {
            out.push(
                text(14., g.muted, t.stats_empty)
                    .mb(px(22.))
                    .into_any_element(),
            );
            return out;
        }

        // The songs most played.
        if !s.songs.is_empty() {
            let songs: Rc<Vec<Song>> = Rc::new(s.songs.clone());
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
            for (k, song) in s.songs.iter().enumerate() {
                let current = playing == Some(song.id.as_str());
                let image = lib_cover(cx, &song.cover, COVER);
                let gid = SharedString::from(format!("stats-song-{k}"));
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
                        .child(
                            div()
                                .opacity(0.)
                                .group_hover(gid.clone(), |s| s.opacity(1.))
                                .child(self.add_button(
                                    g,
                                    SharedString::from(format!("stats-add-{k}")),
                                    Rc::new(vec![song.clone()]),
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .w(px(84.))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .child(text(12.5, g.muted, plays_label(t, song.plays))),
                        )
                        .on_click(self.music_on(
                            MusicAct::Play(songs.clone(), k, t.stats_top_songs.to_owned()),
                            cx,
                        )),
                );
            }
            out.push(rows.into_any_element());
        }

        // The albums.
        if !s.albums.is_empty() {
            out.push(
                section_title(g, t.stats_top_albums)
                    .mb(px(10.))
                    .into_any_element(),
            );
            out.push(self.stats_albums(g, "stats-album", &s.albums, s.counted, cx));
        }

        // The artists.
        if s.counted && !s.artists.is_empty() {
            out.push(
                section_title(g, t.stats_top_artists)
                    .mb(px(10.))
                    .into_any_element(),
            );
            let max = s.artists.first().map_or(1, |a| a.3).max(1);
            let mut list = div().flex().flex_col().gap(px(4.)).mb(px(24.));
            for (k, (id, name, cover_id, n)) in s.artists.iter().enumerate() {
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

        // Played lately, on any player.
        if !s.recent.is_empty() {
            out.push(
                section_title(g, t.stats_recent)
                    .mb(px(10.))
                    .into_any_element(),
            );
            out.push(self.stats_albums(g, "stats-recent", &s.recent, false, cx));
        }
        out
    }

    /// Albums as cards, ranked (with their plays) or not.
    fn stats_albums(
        &self,
        g: &Glass,
        key: &str,
        albums: &[Album],
        ranked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.config.settings.language.strings();
        let mut grid = div().flex().flex_wrap().gap(px(16.)).mb(px(24.));
        for (k, a) in albums.iter().enumerate() {
            let image = lib_cover(cx, &a.cover, COVER);
            let gid = SharedString::from(format!("{key}-{k}"));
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
                            .when(ranked, |d| {
                                d.child(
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
                                )
                            }),
                    )
                    .child(line(13., g.text, a.name.clone()).mt(px(5.)))
                    .child(line(11.5, g.muted, a.artist.clone()))
                    .when(ranked && a.plays > 0, |d| {
                        d.child(text(11.5, g.accent, plays_label(t, a.plays)))
                    })
                    .on_click(self.music_on(MusicAct::Go(View::Album(a.id.clone())), cx)),
            );
        }
        grid.into_any_element()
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
