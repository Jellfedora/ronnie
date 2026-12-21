//! The music server: any that speaks the Subsonic API (Navidrome, Gonic, Airsonic, Ampache…). Its address and user in the settings,
//! its password with the others (ssh::save_password), under `PASSWORD_ID`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The key of the server's password among the saved passwords (those of hosts and connections are
/// random ids: this one can't meet them).
pub const PASSWORD_ID: Uuid = Uuid::from_u128(0x6e61_7669_6472_6f6d_6500_0000_0000_0001);

/// Why the server didn't let us in.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// No answer, or not over HTTP.
    Unreachable(String),
    /// Wrong user or password.
    Refused,
    /// Something answered, but not a Subsonic server.
    NotSubsonic,
    /// The server's own error message.
    Server(String),
    /// The server doesn't take the salted token (some only take the password).
    NoToken,
}

/// The address as typed, made usable: https:// when no scheme is given, no "/" at the end.
pub fn normalize_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    if url.is_empty() || url.contains("://") { url.to_owned() } else { format!("https://{url}") }
}

/// Where the server is, and who we are on it.
#[derive(Clone, Debug)]
pub struct Server {
    url: String,
    user: String,
    password: String,
    /// The server refused the token once: the password goes instead (shared by the clones).
    plain: Arc<AtomicBool>,
}

/// A genre of the library, with how many songs it has.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Genre {
    #[serde(rename = "value")]
    pub name: String,
    #[serde(rename = "songCount", default)]
    pub songs: u32,
}

/// A song, as the server lists it (and as `ronnie music` hands it to the window).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Song {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    /// In seconds.
    #[serde(default)]
    pub duration: u32,
    /// The file's kind ("flac", "mp3"…).
    #[serde(default)]
    pub suffix: String,
    /// Liked (starred): when.
    #[serde(default)]
    pub starred: Option<String>,
    #[serde(rename = "albumId", default)]
    pub album_id: String,
    #[serde(rename = "artistId", default)]
    pub artist_id: String,
    #[serde(rename = "coverArt", default)]
    pub cover: String,
    #[serde(default)]
    pub track: u32,
    #[serde(rename = "discNumber", default)]
    pub disc: u32,
    #[serde(default)]
    pub year: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub genre: String,
    /// Times played, on every player of the server (OpenSubsonic, Navidrome).
    #[serde(rename = "playCount", default, skip_serializing_if = "is_zero")]
    pub plays: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// An album, as listed.
#[derive(Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Album {
    pub id: String,
    #[serde(default, alias = "title")]
    pub name: String,
    #[serde(default)]
    pub artist: String,
    #[serde(rename = "artistId", default)]
    pub artist_id: String,
    #[serde(rename = "coverArt", default)]
    pub cover: String,
    #[serde(rename = "songCount", default)]
    pub songs: u32,
    /// In seconds.
    #[serde(default)]
    pub duration: u32,
    #[serde(default)]
    pub year: u32,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub starred: Option<String>,
    /// Times its songs were played, on every player of the server.
    #[serde(rename = "playCount", default)]
    pub plays: u64,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Artist {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "albumCount", default)]
    pub albums: u32,
    #[serde(rename = "coverArt", default)]
    pub cover: String,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Playlist {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "songCount", default)]
    pub songs: u32,
    #[serde(default)]
    pub duration: u32,
    #[serde(rename = "coverArt", default)]
    pub cover: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub comment: String,
}

/// Which albums, in which order (getAlbumList2's "type").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlbumOrder {
    Newest,
    Recent,
    Frequent,
    Random,
    ByName,
    ByArtist,
    Starred,
}

impl AlbumOrder {
    fn key(self) -> &'static str {
        match self {
            Self::Newest => "newest",
            Self::Recent => "recent",
            Self::Frequent => "frequent",
            Self::Random => "random",
            Self::ByName => "alphabeticalByName",
            Self::ByArtist => "alphabeticalByArtist",
            Self::Starred => "starred",
        }
    }
}

/// Albums and songs a search asks for at a time.
pub const SEARCH_ALBUMS: usize = 30;
pub const SEARCH_SONGS: usize = 50;

/// What a search found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub artists: Vec<Artist>,
    pub albums: Vec<Album>,
    pub songs: Vec<Song>,
}

impl Song {
    pub fn liked(&self) -> bool {
        self.starred.is_some()
    }
}

/// The kinds of files played as they are, from their first bytes. The others are converted to MP3 by
/// the server: M4A often keeps its index at the very end (nothing plays until all of it is there), an
/// OGG may hold Opus (not decoded here).
const PLAYABLE: [&str; 3] = ["mp3", "flac", "wav"];

/// A song's audio as it arrives, and its size when the server says it.
pub struct Stream {
    pub reader: Box<dyn std::io::Read + Send>,
    pub len: Option<u64>,
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(rename = "subsonic-response")]
    response: Response,
}

#[derive(Deserialize)]
struct Response {
    status: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(rename = "serverVersion")]
    server_version: Option<String>,
    version: Option<String>,
    error: Option<ApiError>,
    genres: Option<Genres>,
    #[serde(rename = "randomSongs")]
    random_songs: Option<Songs>,
    starred2: Option<Songs>,
    #[serde(rename = "similarSongs2")]
    similar_songs: Option<Songs>,
    #[serde(rename = "albumList2")]
    album_list: Option<Albums>,
    album: Option<AlbumWithSongs>,
    artists: Option<ArtistIndex>,
    artist: Option<ArtistWithAlbums>,
    playlists: Option<Playlists>,
    playlist: Option<PlaylistWithSongs>,
    song: Option<Song>,
    #[serde(rename = "searchResult3")]
    search: Option<SearchResult>,
    #[serde(rename = "lyricsList")]
    lyrics_list: Option<LyricsList>,
    lyrics: Option<PlainLyrics>,
}

#[derive(Deserialize)]
struct LyricsList {
    #[serde(rename = "structuredLyrics", default)]
    structured: Vec<Structured>,
}

#[derive(Deserialize)]
struct Structured {
    #[serde(default)]
    synced: bool,
    #[serde(default)]
    offset: i64,
    #[serde(default)]
    line: Vec<StructuredLine>,
}

#[derive(Deserialize)]
struct StructuredLine {
    start: Option<i64>,
    #[serde(default)]
    value: String,
}

#[derive(Deserialize)]
struct PlainLyrics {
    #[serde(default)]
    value: String,
}

/// A song's words, line by line, each with when it is sung (ms) when the source tells.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lyrics {
    pub lines: Vec<(Option<u64>, String)>,
}

impl Lyrics {
    pub fn synced(&self) -> bool {
        self.lines.iter().any(|l| l.0.is_some())
    }

    /// The line being sung at `ms` (synced words only).
    pub fn line_at(&self, ms: u64) -> Option<usize> {
        self.lines.iter().rposition(|(at, _)| at.is_some_and(|at| at <= ms))
    }

    /// LRC ("[01:23.45] words", a line sung several times with several times), else plain text.
    pub fn parse(text: &str) -> Option<Self> {
        let mut timed: Vec<(Option<u64>, String)> = Vec::new();
        let mut plain: Vec<(Option<u64>, String)> = Vec::new();
        for raw in text.lines() {
            let mut rest = raw.trim();
            let mut times = Vec::new();
            while let Some(after) = rest.strip_prefix('[') {
                let Some((tag, more)) = after.split_once(']') else { break };
                match lrc_time(tag) {
                    Some(ms) => times.push(ms),
                    // [ar:…], [offset:…]: not words.
                    None if tag.contains(':') => {}
                    None => break,
                }
                rest = more.trim_start();
            }
            if raw.trim_start().starts_with('[') && times.is_empty() && rest.is_empty() {
                continue;
            }
            for ms in &times {
                timed.push((Some(*ms), rest.trim().to_owned()));
            }
            if times.is_empty() {
                plain.push((None, raw.trim_end().to_owned()));
            }
        }
        let mut lines = if timed.is_empty() { plain } else { timed };
        lines.sort_by_key(|l| l.0);
        // No blank lines at either end.
        while lines.first().is_some_and(|l| l.1.is_empty()) {
            lines.remove(0);
        }
        while lines.last().is_some_and(|l| l.1.is_empty()) {
            lines.pop();
        }
        (!lines.is_empty()).then_some(Self { lines })
    }
}

/// "01:23.45", "1:23", "01:23:450" in ms.
fn lrc_time(tag: &str) -> Option<u64> {
    let (min, sec) = tag.split_once(':')?;
    let min: u64 = min.trim().parse().ok()?;
    let (secs, frac) = match sec.split_once(['.', ':']) {
        Some((s, f)) => (s, f),
        None => (sec, ""),
    };
    let secs: u64 = secs.trim().parse().ok()?;
    let frac_ms = if frac.is_empty() {
        0
    } else {
        let digits: String = frac.chars().take(3).collect();
        let n: u64 = digits.parse().ok()?;
        n * 10u64.pow(3 - digits.len() as u32)
    };
    Some(min * 60_000 + secs * 1000 + frac_ms)
}

/// LRCLIB's answer (lrclib.net: words people gave, synced most often).
#[derive(Deserialize)]
struct LrcLib {
    #[serde(rename = "syncedLyrics")]
    synced: Option<String>,
    #[serde(rename = "plainLyrics")]
    plain: Option<String>,
}

/// The words of `song` on LRCLIB (no account): the exact song (its artist, title, album, length), else
/// the first found by artist and title.
pub fn lrclib_lyrics(song: &Song) -> Option<Lyrics> {
    let agent = ureq::config::Config::builder()
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .user_agent("Ronnie (music player)")
        .build()
        .new_agent();
    let read = |l: LrcLib| l.synced.as_deref().and_then(Lyrics::parse).or_else(|| l.plain.as_deref().and_then(Lyrics::parse));
    let duration = song.duration.to_string();
    let mut exact = agent.get("https://lrclib.net/api/get").query("artist_name", &song.artist).query("track_name", &song.title);
    if !song.album.is_empty() {
        exact = exact.query("album_name", &song.album);
    }
    if song.duration > 0 {
        exact = exact.query("duration", &duration);
    }
    if let Ok(mut answer) = exact.call()
        && answer.status().is_success()
        && let Ok(found) = answer.body_mut().read_json::<LrcLib>()
        && let Some(lyrics) = read(found)
    {
        return Some(lyrics);
    }
    let mut answer = agent.get("https://lrclib.net/api/search").query("artist_name", &song.artist).query("track_name", &song.title).call().ok()?;
    if !answer.status().is_success() {
        return None;
    }
    let found: Vec<LrcLib> = answer.body_mut().read_json().ok()?;
    // The synced ones first.
    let (synced, others): (Vec<LrcLib>, Vec<LrcLib>) = found.into_iter().partition(|l| l.synced.as_deref().is_some_and(|s| !s.trim().is_empty()));
    synced.into_iter().chain(others).find_map(read)
}

#[derive(Deserialize)]
struct ApiError {
    code: u32,
    message: Option<String>,
}

#[derive(Deserialize)]
struct Genres {
    #[serde(default)]
    genre: Vec<Genre>,
}

#[derive(Deserialize)]
struct Songs {
    #[serde(default)]
    song: Vec<Song>,
}

#[derive(Deserialize)]
struct Albums {
    #[serde(default)]
    album: Vec<Album>,
}

#[derive(Deserialize)]
struct AlbumWithSongs {
    #[serde(flatten)]
    album: Album,
    #[serde(default)]
    song: Vec<Song>,
}

#[derive(Deserialize)]
struct ArtistIndex {
    #[serde(default)]
    index: Vec<ArtistLetter>,
}

#[derive(Deserialize)]
struct ArtistLetter {
    #[serde(default)]
    artist: Vec<Artist>,
}

#[derive(Deserialize)]
struct ArtistWithAlbums {
    #[serde(flatten)]
    artist: Artist,
    #[serde(default)]
    album: Vec<Album>,
}

#[derive(Deserialize)]
struct Playlists {
    #[serde(default)]
    playlist: Vec<Playlist>,
}

#[derive(Deserialize)]
struct PlaylistWithSongs {
    #[serde(flatten)]
    playlist: Playlist,
    #[serde(default)]
    entry: Vec<Song>,
}

#[derive(Deserialize)]
struct SearchResult {
    #[serde(default)]
    artist: Vec<Artist>,
    #[serde(default)]
    album: Vec<Album>,
    #[serde(default)]
    song: Vec<Song>,
}

impl Server {
    /// Where it is and who we are on it (what tells two servers apart).
    pub fn address(&self) -> (&str, &str) {
        (&self.url, &self.user)
    }

    pub fn new(url: &str, user: &str, password: &str) -> Self {
        Self { url: url.to_owned(), user: user.to_owned(), password: password.to_owned(), plain: Arc::default() }
    }

    /// Asks the server whether it answers and accepts the user. Its name and version when it does
    /// ("navidrome 0.53.3").
    pub fn ping(&self) -> Result<String, Failure> {
        let response = self.call("ping", &[])?;
        let name = response.kind.unwrap_or_else(|| "Subsonic".into());
        Ok(match response.server_version.or(response.version) {
            Some(version) => format!("{name} {version}"),
            None => name,
        })
    }

    /// The library's genres, the biggest first.
    pub fn genres(&self) -> Result<Vec<Genre>, Failure> {
        let mut genres = self.call("getGenres", &[])?.genres.map(|g| g.genre).unwrap_or_default();
        genres.retain(|g| g.songs > 0 && !g.name.trim().is_empty());
        genres.sort_by(|a, b| b.songs.cmp(&a.songs).then_with(|| a.name.cmp(&b.name)));
        Ok(genres)
    }

    /// Up to `count` songs drawn at random, of `genre` (any when None).
    pub fn random_songs(&self, genre: Option<&str>, count: u32) -> Result<Vec<Song>, Failure> {
        let count = count.to_string();
        let mut query = vec![("size", count.as_str())];
        if let Some(genre) = genre {
            query.push(("genre", genre));
        }
        Ok(self.call("getRandomSongs", &query)?.random_songs.map(|s| s.song).unwrap_or_default())
    }

    /// Up to `count` songs like those of the artist `artist_id`: theirs and their likes' (the server
    /// asks Last.fm, so it may have none).
    pub fn similar_songs(&self, artist_id: &str, count: u32) -> Result<Vec<Song>, Failure> {
        let count = count.to_string();
        Ok(self.call("getSimilarSongs2", &[("id", artist_id), ("count", &count)])?.similar_songs.map(|s| s.song).unwrap_or_default())
    }

    /// The songs liked, the latest first.
    pub fn liked(&self) -> Result<Vec<Song>, Failure> {
        let mut songs = self.call("getStarred2", &[])?.starred2.map(|s| s.song).unwrap_or_default();
        songs.sort_by(|a, b| b.starred.cmp(&a.starred));
        Ok(songs)
    }

    /// Albums, `count` from `offset`, in `order`.
    pub fn albums(&self, order: AlbumOrder, count: u32, offset: u32) -> Result<Vec<Album>, Failure> {
        let (count, offset) = (count.to_string(), offset.to_string());
        Ok(self.call("getAlbumList2", &[("type", order.key()), ("size", &count), ("offset", &offset)])?.album_list.map(|a| a.album).unwrap_or_default())
    }

    /// An album and its songs, in order.
    pub fn album(&self, id: &str) -> Result<(Album, Vec<Song>), Failure> {
        let album = self.call("getAlbum", &[("id", id)])?.album.ok_or(Failure::NotSubsonic)?;
        let mut songs = album.song;
        songs.sort_by_key(|s| (s.disc, s.track));
        Ok((album.album, songs))
    }

    /// All the artists, by name.
    pub fn artists(&self) -> Result<Vec<Artist>, Failure> {
        let index = self.call("getArtists", &[])?.artists.map(|a| a.index).unwrap_or_default();
        Ok(index.into_iter().flat_map(|letter| letter.artist).collect())
    }

    /// An artist and their albums, the latest first.
    pub fn artist(&self, id: &str) -> Result<(Artist, Vec<Album>), Failure> {
        let artist = self.call("getArtist", &[("id", id)])?.artist.ok_or(Failure::NotSubsonic)?;
        let mut albums = artist.album;
        albums.sort_by(|a, b| b.year.cmp(&a.year).then_with(|| a.name.cmp(&b.name)));
        Ok((artist.artist, albums))
    }

    pub fn playlists(&self) -> Result<Vec<Playlist>, Failure> {
        Ok(self.call("getPlaylists", &[])?.playlists.map(|p| p.playlist).unwrap_or_default())
    }

    /// A playlist and its songs, in its order.
    pub fn playlist(&self, id: &str) -> Result<(Playlist, Vec<Song>), Failure> {
        let playlist = self.call("getPlaylist", &[("id", id)])?.playlist.ok_or(Failure::NotSubsonic)?;
        Ok((playlist.playlist, playlist.entry))
    }

    /// A song, by its id.
    pub fn song(&self, id: &str) -> Result<Song, Failure> {
        self.call("getSong", &[("id", id)])?.song.ok_or(Failure::NotSubsonic)
    }

    /// A new playlist of these songs, in this order; its id (when the server says it).
    pub fn create_playlist(&self, name: &str, songs: &[String]) -> Result<Option<String>, Failure> {
        let mut query = vec![("name", name)];
        query.extend(songs.iter().map(|id| ("songId", id.as_str())));
        Ok(self.call("createPlaylist", &query)?.playlist.map(|p| p.playlist.id))
    }

    /// A playlist renamed (`name`), songs added at its end (`add`), songs taken out (`remove`: their
    /// places in it, from 0).
    pub fn update_playlist(&self, id: &str, name: Option<&str>, add: &[String], remove: &[usize]) -> Result<(), Failure> {
        let remove: Vec<String> = remove.iter().map(usize::to_string).collect();
        let mut query = vec![("playlistId", id)];
        if let Some(name) = name {
            query.push(("name", name));
        }
        query.extend(add.iter().map(|s| ("songIdToAdd", s.as_str())));
        query.extend(remove.iter().map(|k| ("songIndexToRemove", k.as_str())));
        self.call("updatePlaylist", &query).map(|_| ())
    }

    /// A playlist's songs replaced by these, in this order (createPlaylist on an existing one).
    pub fn replace_playlist(&self, id: &str, songs: &[String]) -> Result<(), Failure> {
        let mut query = vec![("playlistId", id)];
        query.extend(songs.iter().map(|s| ("songId", s.as_str())));
        self.call("createPlaylist", &query).map(|_| ())
    }

    pub fn delete_playlist(&self, id: &str) -> Result<(), Failure> {
        self.call("deletePlaylist", &[("id", id)]).map(|_| ())
    }

    /// The words of `song` the server has (OpenSubsonic's, synced when it can; else the old getLyrics).
    pub fn lyrics(&self, song: &Song) -> Option<Lyrics> {
        if let Ok(answer) = self.call("getLyricsBySongId", &[("id", &song.id)])
            && let Some(list) = answer.lyrics_list
        {
            let best = list.structured.iter().find(|s| s.synced && !s.line.is_empty()).or_else(|| list.structured.iter().find(|s| !s.line.is_empty()));
            if let Some(s) = best {
                let lines: Vec<(Option<u64>, String)> = s.line.iter().map(|l| (if s.synced { l.start.map(|ms| (ms + s.offset).max(0) as u64) } else { None }, l.value.trim_end().to_owned())).collect();
                if lines.iter().any(|l| !l.1.trim().is_empty()) {
                    return Some(Lyrics { lines });
                }
            }
        }
        let answer = self.call("getLyrics", &[("artist", &song.artist), ("title", &song.title)]).ok()?;
        answer.lyrics.and_then(|l| Lyrics::parse(&l.value))
    }

    /// Artists, albums and songs matching `query`.
    pub fn search(&self, query: &str) -> Result<Found, Failure> {
        let (albums, songs) = (SEARCH_ALBUMS.to_string(), SEARCH_SONGS.to_string());
        let found = self.call("search3", &[("query", query), ("artistCount", "12"), ("albumCount", &albums), ("songCount", &songs)])?.search;
        Ok(found.map(|f| Found { artists: f.artist, albums: f.album, songs: f.song }).unwrap_or_default())
    }

    /// The songs matching `query` after the first `offset` (the next page of a search).
    pub fn search_songs(&self, query: &str, offset: usize) -> Result<Vec<Song>, Failure> {
        let (count, offset) = (SEARCH_SONGS.to_string(), offset.to_string());
        let found = self.call("search3", &[("query", query), ("artistCount", "0"), ("albumCount", "0"), ("songCount", &count), ("songOffset", &offset)])?.search;
        Ok(found.map(|f| f.song).unwrap_or_default())
    }

    /// A cover, as an image file (JPEG, PNG…), about `size` pixels wide.
    pub fn cover(&self, id: &str, size: u32) -> Result<Vec<u8>, Failure> {
        let size = size.to_string();
        let mut answer = self.request("getCoverArt", Some(Duration::from_secs(30))).query("id", id).query("size", &size).call().map_err(|e| Failure::Unreachable(e.to_string()))?;
        let image = answer.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("image/"));
        if !image || !answer.status().is_success() {
            return Err(Failure::NotSubsonic);
        }
        answer.body_mut().with_config().limit(20 * 1024 * 1024).read_to_vec().map_err(|e| Failure::Unreachable(e.to_string()))
    }

    /// Tells the server a song is being played (`done` false), or was (it counts in "most played"
    /// and "recently played").
    pub fn scrobble(&self, id: &str, done: bool) -> Result<(), Failure> {
        self.call("scrobble", &[("id", id), ("submission", if done { "true" } else { "false" })]).map(|_| ())
    }

    /// Likes the album (`on`), or no longer.
    pub fn like_album(&self, id: &str, on: bool) -> Result<(), Failure> {
        self.call(if on { "star" } else { "unstar" }, &[("albumId", id)]).map(|_| ())
    }

    /// Likes the song (`on`), or no longer.
    pub fn like(&self, id: &str, on: bool) -> Result<(), Failure> {
        self.call(if on { "star" } else { "unstar" }, &[("id", id)]).map(|_| ())
    }

    /// A song's audio, as it comes: the file itself when it can be played as it is (nothing to wait
    /// for), else converted to MP3 by the server.
    pub fn stream(&self, song: &Song) -> Result<Stream, Failure> {
        self.again_without_token(|| self.stream_once(song))
    }

    fn stream_once(&self, song: &Song) -> Result<Stream, Failure> {
        let raw = PLAYABLE.contains(&song.suffix.to_lowercase().as_str());
        let request = self.request("stream", None).query("id", &song.id);
        let request = if raw { request.query("format", "raw") } else { request.query("format", "mp3").query("maxBitRate", "320") };
        let mut answer = request.call().map_err(|e| Failure::Unreachable(e.to_string()))?;
        // An error comes as JSON (or XML) instead of the audio.
        let text = answer.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.contains("json") || t.contains("xml") || t.contains("text/"));
        if text || !answer.status().is_success() {
            let bytes = answer.body_mut().read_to_vec().unwrap_or_default();
            return Err(match serde_json::from_slice::<Envelope>(&bytes) {
                Ok(envelope) => failure(envelope.response.error),
                Err(_) => Failure::Server(format!("HTTP {}", answer.status())),
            });
        }
        let len = answer.body().content_length();
        Ok(Stream { reader: Box::new(answer.into_body().into_with_config().limit(u64::MAX).reader()), len })
    }

    /// The address a Cast device plays the song from (its login in it: on the local network), and
    /// the audio's kind: the file itself when the device plays it, else MP3 converted by the server.
    pub fn stream_url(&self, song: &Song) -> (String, &'static str) {
        let suffix = song.suffix.to_lowercase();
        let kind = match suffix.as_str() {
            "mp3" => Some("audio/mpeg"),
            "flac" => Some("audio/flac"),
            "m4a" | "aac" | "mp4" => Some("audio/mp4"),
            "ogg" | "oga" | "opus" => Some("audio/ogg"),
            "wav" => Some("audio/wav"),
            _ => None,
        };
        let mut query = self.login_query();
        query.push(("id", song.id.clone()));
        match kind {
            Some(_) => query.push(("format", "raw".into())),
            None => {
                query.push(("format", "mp3".into()));
                query.push(("maxBitRate", "320".into()));
            }
        }
        (self.url_of("stream", &query), kind.unwrap_or("audio/mpeg"))
    }

    /// The address of a cover (for a Cast device to show it).
    pub fn cover_url(&self, id: &str, size: u32) -> String {
        let mut query = self.login_query();
        query.push(("id", id.to_owned()));
        query.push(("size", size.to_string()));
        self.url_of("getCoverArt", &query)
    }

    /// The login, as `request` puts it in a call.
    fn login_query(&self) -> Vec<(&'static str, String)> {
        let mut query = vec![("u", self.user.clone())];
        if self.plain.load(Ordering::Relaxed) {
            query.push(("p", format!("enc:{}", self.password.bytes().map(|b| format!("{b:02x}")).collect::<String>())));
        } else {
            let salt = Uuid::new_v4().simple().to_string();
            let token: String = Md5::digest(format!("{}{salt}", self.password)).iter().map(|b| format!("{b:02x}")).collect();
            query.push(("t", token));
            query.push(("s", salt));
        }
        query.push(("v", "1.16.1".into()));
        query.push(("c", "ronnie".into()));
        query
    }

    fn url_of(&self, method: &str, query: &[(&str, String)]) -> String {
        let encode = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
        let query: Vec<String> = query.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect();
        format!("{}/rest/{method}?{}", normalize_url(&self.url), query.join("&"))
    }

    /// One API call, answered in JSON.
    fn call(&self, method: &str, query: &[(&str, &str)]) -> Result<Response, Failure> {
        self.again_without_token(|| self.call_once(method, query))
    }

    /// Tried with the token, then with the password if the server only takes that.
    fn again_without_token<T>(&self, attempt: impl Fn() -> Result<T, Failure>) -> Result<T, Failure> {
        match attempt() {
            Err(Failure::NoToken) if !self.plain.swap(true, Ordering::Relaxed) => attempt(),
            other => other,
        }
    }

    fn call_once(&self, method: &str, query: &[(&str, &str)]) -> Result<Response, Failure> {
        let mut request = self.request(method, Some(Duration::from_secs(20)));
        for (key, value) in query {
            request = request.query(*key, *value);
        }
        let mut answer = request.call().map_err(|e| Failure::Unreachable(e.to_string()))?;
        let envelope: Envelope = answer.body_mut().read_json().map_err(|_| Failure::NotSubsonic)?;
        let response = envelope.response;
        if response.status == "ok" {
            return Ok(response);
        }
        Err(failure(response.error))
    }

    /// A request to the API, authenticated with a salted token (the password itself never goes over
    /// the wire), or with the password, hex-encoded, for the servers that only take that.
    /// `total`: None for a song, which takes as long as it takes (but must start answering soon).
    fn request(&self, method: &str, total: Option<Duration>) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
        let agent = ureq::config::Config::builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(total)
            .timeout_recv_response(Some(Duration::from_secs(30)))
            // A wrong password is a 200 with an error inside; anything else is read as an answer too.
            .http_status_as_error(false)
            .build()
            .new_agent();
        let request = agent.get(format!("{}/rest/{method}", normalize_url(&self.url))).query("u", &self.user);
        let request = if self.plain.load(Ordering::Relaxed) {
            request.query("p", format!("enc:{}", self.password.bytes().map(|b| format!("{b:02x}")).collect::<String>()))
        } else {
            let salt = Uuid::new_v4().simple().to_string();
            let token: String = Md5::digest(format!("{}{salt}", self.password)).iter().map(|b| format!("{b:02x}")).collect();
            request.query("t", token).query("s", salt)
        };
        request
            .query("v", "1.16.1")
            .query("c", "ronnie")
            .query("f", "json")
            .header("User-Agent", concat!("ronnie/", env!("CARGO_PKG_VERSION")))
    }
}

fn failure(error: Option<ApiError>) -> Failure {
    match error {
        // 40: wrong user or password; 41: tokens not taken.
        Some(ApiError { code: 40, .. }) => Failure::Refused,
        Some(ApiError { code: 41, .. }) => Failure::NoToken,
        Some(ApiError { message: Some(message), .. }) => Failure::Server(message),
        _ => Failure::NotSubsonic,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_lyrics() {
        let l = Lyrics::parse("[ar:Nightwish]\n[00:12.50]First line\n[00:20.00][01:05.1]Chorus\n[00:15]Second\n").unwrap();
        assert_eq!(l.lines, vec![(Some(12_500), "First line".to_owned()), (Some(15_000), "Second".to_owned()), (Some(20_000), "Chorus".to_owned()), (Some(65_100), "Chorus".to_owned())]);
        assert!(l.synced());
        assert_eq!((l.line_at(0), l.line_at(16_000), l.line_at(99_000)), (None, Some(1), Some(3)));
        let l = Lyrics::parse("\nOne\n\nTwo\n\n").unwrap();
        assert_eq!(l.lines, vec![(None, "One".to_owned()), (None, String::new()), (None, "Two".to_owned())]);
        assert!(!l.synced());
        assert!(Lyrics::parse("  \n").is_none());
    }

    use super::*;

    #[test]
    fn urls() {
        assert_eq!(normalize_url(" music.example.com/ "), "https://music.example.com");
        assert_eq!(normalize_url("http://192.168.1.10:4533/"), "http://192.168.1.10:4533");
        assert_eq!(normalize_url(""), "");
    }
}
