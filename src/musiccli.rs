//! `ronnie music …`: Ronnie's music driven by Claude. The library and the playlists are asked of the
//! Subsonic server here (its address and password as Ronnie keeps them); what plays is asked of the
//! Ronnie running (`drive::Ask::Music`), which plays it.

use crate::drive::{Ask, MusicAsk, ask};
use crate::subsonic::{Album, AlbumOrder, Server, Song};

pub const USAGE: &str = "\
Music (Ronnie's player, its Subsonic server: ids as these commands print them). Asked for songs to listen
to (\"une file de chansons Disney\"…), find them (`search`, several searches, `random --genre`, `liked`),
pick, then `play` their ids at once: a queue in Ronnie's player, nothing saved. A playlist on the server
only when the user asks for one (`playlist new`).
  ronnie music                          what plays: the song, where in it, paused or not, what comes next
  ronnie music search <words…>          artists, albums and songs matching
  ronnie music genres | artists         the genres (song counts), the artists
  ronnie music artist <id>              an artist's albums
  ronnie music albums [newest|recent|frequent|random|starred|name] [--count N]
  ronnie music album <id>               an album's songs
  ronnie music liked                    the songs liked
  ronnie music random [--genre G] [--count N]
                                        songs drawn at random (to pick from for a playlist)
  ronnie music playlists                the playlists
  ronnie music playlist <id>            a playlist's songs (numbered from 0)
  ronnie music playlist new <name> [song id…]
  ronnie music playlist add <id> <song id…>
  ronnie music playlist remove <id> <index…>
  ronnie music playlist rename <id> <name>
  ronnie music playlist delete <id>     (ask the user first)
  ronnie music like|unlike <song id…>
  ronnie music play <song id…>          play these songs, in order (play the user's request at once)
  ronnie music play playlist <id> [--shuffle] | album <id> | liked | radio [genre]
  ronnie music queue <song id…>         play these after the songs coming
  ronnie music pause | resume | next | previous | stop
  ronnie music volume [0-100]           the volume (said, or set)
  ronnie music seek <seconds>           where in the song playing";

fn server() -> Result<Server, String> {
    let config = crate::config::load_config().map_err(|e| format!("Ronnie's settings: {e}"))?;
    let s = &config.settings.subsonic;
    if s.url.is_empty() || !s.password_saved {
        return Err("no music server is set in Ronnie (Settings › Music)".into());
    }
    let password = crate::ssh::load_password(crate::subsonic::PASSWORD_ID).ok_or("the music server's password can't be read")?;
    Ok(Server::new(&s.url, &s.user, &password))
}

fn failed(e: crate::subsonic::Failure) -> String {
    format!("the music server: {e:?}")
}

fn duration(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub fn song_line(s: &Song) -> String {
    let year = if s.year > 0 { format!(", {}", s.year) } else { String::new() };
    let liked = if s.liked() { " ♥" } else { "" };
    format!("{}\t{} — {} ({}{year}) {}{liked}", s.id, s.title, s.artist, s.album, duration(s.duration))
}

fn album_line(a: &Album) -> String {
    let year = if a.year > 0 { format!("{}, ", a.year) } else { String::new() };
    format!("{}\t{} — {} ({year}{} songs)", a.id, a.name, a.artist, a.songs)
}

fn songs_text(songs: &[Song]) -> String {
    if songs.is_empty() { "none".into() } else { songs.iter().map(song_line).collect::<Vec<_>>().join("\n") }
}

/// `--name value` taken out of `args`.
fn option(args: &mut Vec<&str>, name: &str) -> Result<Option<String>, String> {
    let Some(k) = args.iter().position(|a| *a == name) else { return Ok(None) };
    if k + 1 >= args.len() {
        return Err(format!("{name}: a value"));
    }
    let value = args.remove(k + 1).to_owned();
    args.remove(k);
    Ok(Some(value))
}

fn count(args: &mut Vec<&str>, default: u32) -> Result<u32, String> {
    option(args, "--count")?.map_or(Ok(default), |n| n.parse::<u32>().map_err(|_| "--count: a number".to_owned()).map(|n| n.clamp(1, 500)))
}

/// The songs of these ids, in order.
fn songs_of(server: &Server, ids: &[&str]) -> Result<Vec<Song>, String> {
    ids.iter().map(|id| server.song(id).map_err(|e| format!("song {id}: {}", failed(e)))).collect()
}

fn ids(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).to_owned()).collect()
}

pub fn cli(args: &[&str]) -> Result<String, String> {
    let mut args: Vec<&str> = args.to_vec();
    let play = |act: MusicAsk| ask(Ask::Music { act });
    match args.as_slice() {
        [] | ["now"] => play(MusicAsk::Status),
        ["help"] => Ok(USAGE.into()),
        ["pause"] => play(MusicAsk::Pause),
        ["resume"] => play(MusicAsk::Resume),
        ["toggle"] => play(MusicAsk::Toggle),
        ["next"] => play(MusicAsk::Next),
        ["previous"] => play(MusicAsk::Previous),
        ["stop"] => play(MusicAsk::Stop),
        ["volume"] => play(MusicAsk::Volume { percent: None }),
        ["volume", n] => play(MusicAsk::Volume { percent: Some(n.trim_end_matches('%').parse::<u8>().map_err(|_| "volume: 0 to 100")?.min(100)) }),
        ["seek", s] => play(MusicAsk::Seek { seconds: s.parse().map_err(|_| "seek: seconds")? }),
        ["search", words @ ..] if !words.is_empty() => {
            let found = server()?.search(&words.join(" ")).map_err(failed)?;
            let artists: Vec<String> = found.artists.iter().map(|a| format!("{}\t{} ({} albums)", a.id, a.name, a.albums)).collect();
            let albums: Vec<String> = found.albums.iter().map(album_line).collect();
            Ok(format!("artists:\n{}\nalbums:\n{}\nsongs:\n{}", artists.join("\n"), albums.join("\n"), songs_text(&found.songs)))
        }
        ["genres"] => Ok(server()?.genres().map_err(failed)?.iter().map(|g| format!("{}\t{} songs", g.name, g.songs)).collect::<Vec<_>>().join("\n")),
        ["artists"] => Ok(server()?.artists().map_err(failed)?.iter().map(|a| format!("{}\t{} ({} albums)", a.id, a.name, a.albums)).collect::<Vec<_>>().join("\n")),
        ["artist", id] => {
            let (artist, albums) = server()?.artist(id).map_err(failed)?;
            Ok(format!("{}\n{}", artist.name, albums.iter().map(album_line).collect::<Vec<_>>().join("\n")))
        }
        ["albums", ..] => {
            args.remove(0);
            let n = count(&mut args, 40)?;
            let order = match args.as_slice() {
                [] | ["newest"] => AlbumOrder::Newest,
                ["recent"] => AlbumOrder::Recent,
                ["frequent"] => AlbumOrder::Frequent,
                ["random"] => AlbumOrder::Random,
                ["starred"] | ["liked"] => AlbumOrder::Starred,
                ["name"] => AlbumOrder::ByName,
                _ => return Err(USAGE.into()),
            };
            Ok(server()?.albums(order, n, 0).map_err(failed)?.iter().map(album_line).collect::<Vec<_>>().join("\n"))
        }
        ["album", id] => {
            let (album, songs) = server()?.album(id).map_err(failed)?;
            Ok(format!("{}\n{}", album_line(&album), songs_text(&songs)))
        }
        ["liked"] => Ok(songs_text(&server()?.liked().map_err(failed)?)),
        ["random", ..] => {
            args.remove(0);
            let genre = option(&mut args, "--genre")?;
            let n = count(&mut args, 30)?;
            Ok(songs_text(&server()?.random_songs(genre.as_deref(), n).map_err(failed)?))
        }
        ["playlists"] => Ok(server()?.playlists().map_err(failed)?.iter().map(|p| format!("{}\t{} ({} songs, {})", p.id, p.name, p.songs, duration(p.duration))).collect::<Vec<_>>().join("\n")),
        ["playlist", "new", name, songs @ ..] => {
            let id = server()?.create_playlist(name, &ids(songs)).map_err(failed)?;
            Ok(format!("playlist made{}", id.map(|id| format!(": {id}")).unwrap_or_default()))
        }
        ["playlist", "add", id, songs @ ..] if !songs.is_empty() => server()?.update_playlist(id, None, &ids(songs), &[]).map_err(failed).map(|()| "added".into()),
        ["playlist", "remove", id, places @ ..] if !places.is_empty() => {
            let places: Vec<usize> = places.iter().map(|p| p.parse::<usize>().map_err(|_| format!("{p}: a place in the playlist, from 0"))).collect::<Result<_, _>>()?;
            server()?.update_playlist(id, None, &[], &places).map_err(failed).map(|()| "removed".into())
        }
        ["playlist", "rename", id, name @ ..] if !name.is_empty() => server()?.update_playlist(id, Some(&name.join(" ")), &[], &[]).map_err(failed).map(|()| "renamed".into()),
        ["playlist", "delete", id] => server()?.delete_playlist(id).map_err(failed).map(|()| "deleted".into()),
        ["playlist", id] => {
            let (playlist, songs) = server()?.playlist(id).map_err(failed)?;
            let lines: Vec<String> = songs.iter().enumerate().map(|(k, s)| format!("{k}\t{}", song_line(s))).collect();
            Ok(format!("{} ({} songs)\n{}", playlist.name, songs.len(), lines.join("\n")))
        }
        ["like" | "unlike", songs @ ..] if !songs.is_empty() => {
            let on = args[0] == "like";
            let server = server()?;
            for id in songs {
                server.like(id, on).map_err(failed)?;
            }
            Ok(if on { "liked" } else { "no longer liked" }.into())
        }
        ["play", "playlist", id, rest @ ..] => {
            let shuffle = rest == ["--shuffle"];
            let (playlist, songs) = server()?.playlist(id).map_err(failed)?;
            play(MusicAsk::Play { name: playlist.name, songs, shuffle })
        }
        ["play", "album", id] => {
            let (album, _) = server()?.album(id).map_err(failed)?;
            play(MusicAsk::Album { id: album.id, name: album.name })
        }
        ["play", "liked"] => play(MusicAsk::Liked),
        ["play", "radio", genre @ ..] => play(MusicAsk::Radio { genre: (!genre.is_empty()).then(|| genre.join(" ")) }),
        ["play", songs @ ..] if !songs.is_empty() => {
            let songs = songs_of(&server()?, songs)?;
            play(MusicAsk::Play { name: "Claude".into(), songs, shuffle: false })
        }
        ["queue", songs @ ..] if !songs.is_empty() => {
            let songs = songs_of(&server()?, songs)?;
            play(MusicAsk::Queue { songs })
        }
        _ => Err(USAGE.into()),
    }
}
