//! The music's data, shared by the windows (`Shared::music`): the radio (songs drawn from the Subsonic
//! server, played while they download) and the library's pages and covers. As egui's (app/music.rs and
//! app/library.rs): see musicpage.rs for the page, the card and the island.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use gpui::RenderImage;

use crate::i18n::Strings;
use crate::subsonic::{Album, AlbumOrder, Artist, Failure, Found, Genre, Playlist, Server, Song};
use crate::waker::Waker;

/// Songs asked for at a time; more once only a few are left.
const BATCH: u32 = 40;
/// Downloads failed in a row before the radio gives up.
const MAX_FAILURES: u32 = 4;

enum Msg {
    Genres(Result<Vec<Genre>, Failure>),
    /// For the radio of that generation.
    Songs(u64, Result<Vec<Song>, Failure>),
    Track(u64, Box<Song>, Result<Box<Track>, Failure>),
    Liked(Result<Vec<Song>, Failure>),
    /// A like (or its removal) the server refused: the song, and what was asked.
    LikeFailed(String, bool, Failure),
    /// The Cast devices found on the network.
    Devices(Vec<crate::cast::Device>),
}

/// The music sent to a Cast device: the song plays there, the player here follows it, silent.
struct Casting {
    session: crate::cast::Session,
    ready: bool,
    /// The song sent to it.
    loaded: Option<String>,
    /// The song here held, waiting for the device to play (and when it was sent).
    waiting: Option<Instant>,
    /// The volume last told to it.
    volume: Option<f32>,
}

/// What the radio plays.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Station {
    /// Songs drawn at random, of a genre (None: any).
    Genre(Option<String>),
    /// The songs liked, shuffled, again and again.
    Liked,
    /// An album, in order (its songs asked for once).
    Album { id: String, name: String },
    /// Songs given (a playlist, a search…), in order; then songs like them (`Similar`).
    List(String),
    /// After an album or a list: songs like the last one, again and again (its artist's name).
    Similar(String),
}

impl Station {
    /// Its songs come once (then songs like them follow), rather than again and again.
    fn finite(&self) -> bool {
        matches!(self, Self::Album { .. } | Self::List(_))
    }
}

/// Songs played before the one playing, for "previous".
const HISTORY: usize = 50;

/// A song's bytes as they arrive (filled by a thread of their own), shared with its reader.
#[derive(Default)]
struct Buffer {
    data: Vec<u8>,
    done: bool,
    /// Skipped or stopped: the reader ends, the download stops.
    cancelled: bool,
}

type Buf = Arc<(Mutex<Buffer>, Condvar)>;

fn cancel(shared: &Buf) {
    shared.0.lock().unwrap().cancelled = true;
    shared.1.notify_all();
}

/// The decoder's side: reads wait for what hasn't arrived yet, so the song plays while it downloads.
struct Growing {
    shared: Buf,
    pos: u64,
    len: Option<u64>,
}

impl Read for Growing {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let (lock, arrived) = &*self.shared;
        let mut buffer = lock.lock().unwrap();
        loop {
            if buffer.cancelled {
                return Ok(0);
            }
            let have = buffer.data.len() as u64;
            if have > self.pos {
                let n = out.len().min((have - self.pos) as usize);
                let from = self.pos as usize;
                out[..n].copy_from_slice(&buffer.data[from..from + n]);
                self.pos += n as u64;
                return Ok(n);
            }
            if buffer.done {
                return Ok(0);
            }
            buffer = arrived.wait(buffer).unwrap();
        }
    }
}

impl Seek for Growing {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::Current(d) => self.pos as i64 + d,
            SeekFrom::End(d) => {
                // The size unknown: known once all of it is there.
                let len = match self.len {
                    Some(len) => len,
                    None => {
                        let (lock, arrived) = &*self.shared;
                        let buffer = arrived.wait_while(lock.lock().unwrap(), |b| !b.done && !b.cancelled).unwrap();
                        buffer.data.len() as u64
                    }
                };
                len as i64 + d
            }
        };
        self.pos = u64::try_from(pos).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        Ok(self.pos)
    }
}

/// A song ready to play: its decoder, reading from what arrives.
struct Track {
    source: rodio::Decoder<Growing>,
    shared: Buf,
    len: Option<u64>,
}

/// Starts the song's download and opens its decoder as soon as enough has come to know its format.
fn open(server: &Server, song: &Song) -> Result<Track, Failure> {
    let stream = server.stream(song)?;
    let shared: Buf = Arc::default();
    let filler = shared.clone();
    let mut reader = stream.reader;
    std::thread::spawn(move || {
        let mut chunk = vec![0; 64 * 1024];
        loop {
            let read = reader.read(&mut chunk);
            let (lock, arrived) = &*filler;
            let mut buffer = lock.lock().unwrap();
            match read {
                _ if buffer.cancelled => return,
                Ok(0) => buffer.done = true,
                Ok(n) => buffer.data.extend_from_slice(&chunk[..n]),
                Err(e) => {
                    crate::log::error(&format!("music: download: {e}"));
                    buffer.done = true;
                }
            }
            let done = buffer.done;
            drop(buffer);
            arrived.notify_all();
            if done {
                return;
            }
        }
    });
    let growing = Growing { shared: shared.clone(), pos: 0, len: stream.len };
    let mut builder = rodio::Decoder::builder().with_data(growing).with_seekable(true);
    if let Some(len) = stream.len {
        builder = builder.with_byte_len(len);
    }
    match builder.build() {
        Ok(source) => Ok(Track { source, shared, len: stream.len }),
        Err(e) => {
            cancel(&shared);
            Err(Failure::Server(format!("{} : {e}", song.title)))
        }
    }
}

/// The sound device (closed when dropped) and what plays on it.
struct Audio {
    device: rodio::MixerDeviceSink,
    player: rodio::Player,
}

pub(super) struct Music {
    server: Option<Server>,
    pub(super) genres: Option<Result<Vec<Genre>, String>>,
    genres_loading: bool,
    /// The radio playing; None when stopped.
    pub(super) station: Option<Station>,
    /// The songs liked, as the server last said (and as changed here since).
    pub(super) liked: Option<Result<Vec<Song>, String>>,
    liked_loading: bool,
    /// Bumped at each new radio: what arrives for an older one is dropped.
    generation: u64,
    /// Songs to come, then the next one, ready (arriving while the other one plays).
    queue: VecDeque<Song>,
    asking: bool,
    next: Option<(Song, Box<Track>)>,
    /// The download of the song playing (how much is there, to stop it).
    playing_stream: Option<(Buf, Option<u64>)>,
    downloading: bool,
    pub(super) current: Option<Song>,
    audio: Option<Audio>,
    pub(super) paused: bool,
    /// The progress bar dragged: where it is, 0 to 1 (the song moves there when let go of).
    pub(super) scrub: Option<f32>,
    /// A finite radio's songs have all come.
    all_asked: bool,
    history: Vec<Song>,
    /// The song playing was told to the server as played.
    scrobbled: bool,
    failures: u32,
    pub(super) error: Option<String>,
    /// Taken up again after a restart: the song shown paused at this point, nothing downloaded until
    /// it is played.
    parked: Option<Duration>,
    /// Where the song starting goes once enough of it has come (a parked one played).
    seek_to: Option<Duration>,
    /// The device the music goes to (None: this computer), and its connection while something plays.
    pub(super) cast_to: Option<crate::cast::Device>,
    casting: Option<Casting>,
    waker: Option<Waker>,
    /// The Cast devices found (None: being looked for).
    pub(super) devices: Option<Vec<crate::cast::Device>>,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
}

impl Default for Music {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { server: None, genres: None, genres_loading: false, station: None, liked: None, liked_loading: false, generation: 0, queue: VecDeque::new(), asking: false, next: None, playing_stream: None, downloading: false, current: None, audio: None, paused: false, scrub: None, all_asked: false, history: Vec::new(), scrobbled: false, failures: 0, error: None, parked: None, seek_to: None, cast_to: None, casting: None, waker: None, devices: None, tx, rx }
    }
}

/// The configured server, with its saved password; None until both are set.
pub(super) fn configured_server(settings: &crate::config::Settings) -> Option<Server> {
    // Development: a server given whole (url, user, password), the settings left alone.
    if let Ok(given) = std::env::var("RONNIE_GPUI_SUBSONIC") {
        let mut parts = given.split(' ');
        if let (Some(url), Some(user), Some(password)) = (parts.next(), parts.next(), parts.next()) {
            return Some(Server::new(url, user, password));
        }
    }
    let server = &settings.subsonic;
    if server.url.is_empty() || !server.password_saved {
        return None;
    }
    let password = crate::ssh::load_password(crate::subsonic::PASSWORD_ID)?;
    Some(Server::new(&server.url, &server.user, &password))
}

pub(super) fn describe(failure: &Failure, t: &Strings) -> String {
    match failure {
        Failure::Unreachable(e) => format!("{} : {e}", t.subsonic_unreachable),
        Failure::Refused => t.subsonic_refused.to_owned(),
        Failure::NotSubsonic => t.subsonic_not_subsonic.to_owned(),
        Failure::Server(e) => e.clone(),
        Failure::NoToken => t.subsonic_refused.to_owned(),
    }
}

impl Music {
    pub(super) fn playing(&self) -> bool {
        self.station.is_some()
    }

    fn spawn(&self, waker: &Waker, job: impl FnOnce(&Server) -> Msg + Send + 'static) {
        let Some(server) = self.server.clone() else { return };
        let (tx, waker) = (self.tx.clone(), waker.clone());
        std::thread::spawn(move || {
            let _ = tx.send(job(&server));
            waker.request_repaint();
        });
    }

    /// A call whose answer doesn't matter.
    fn spawn_quiet(&self, job: impl FnOnce(&Server) + Send + 'static) {
        let Some(server) = self.server.clone() else { return };
        std::thread::spawn(move || job(&server));
    }

    /// The genres, asked for once (again after a failure).
    pub(super) fn load_genres(&mut self, waker: &Waker, server: Option<Server>) {
        if self.genres_loading || matches!(self.genres, Some(Ok(_))) {
            return;
        }
        if server.is_some() {
            self.server = server;
        }
        self.genres_loading = true;
        self.genres = None;
        self.spawn(waker, |server| Msg::Genres(server.genres()));
    }

    /// The songs liked, asked for again each time the menu opens.
    pub(super) fn load_liked(&mut self, waker: &Waker) {
        if self.liked_loading {
            return;
        }
        self.liked_loading = true;
        self.spawn(waker, |server| Msg::Liked(server.liked()));
    }

    /// A new radio; `first`: the songs it starts with.
    pub(super) fn start(&mut self, server: Option<Server>, station: Station, first: Vec<Song>) {
        self.stop();
        if server.is_some() {
            self.server = server;
        }
        // Given whole: nothing more to ask for.
        self.all_asked = matches!(station, Station::List(_));
        self.station = Some(station);
        self.queue.extend(first);
        self.error = None;
    }


    /// Likes the song playing, or no longer.
    pub(super) fn toggle_like(&mut self, waker: &Waker) -> Option<(String, bool)> {
        let song = self.current.as_ref()?;
        let (id, on) = (song.id.clone(), !song.liked());
        self.like(waker, song.clone(), on);
        Some((id, on))
    }

    /// Likes `song` (`on`), or no longer: shown at once, then told to the server.
    pub(super) fn like(&mut self, waker: &Waker, mut song: Song, on: bool) {
        song.starred = on.then(|| chrono::Local::now().to_rfc3339());
        for s in self.current.iter_mut().chain(self.queue.iter_mut()).chain(self.next.iter_mut().map(|(s, _)| s)).filter(|s| s.id == song.id) {
            s.starred = song.starred.clone();
        }
        if let Some(Ok(liked)) = &mut self.liked {
            liked.retain(|s| s.id != song.id);
            if on {
                liked.insert(0, song.clone());
            }
        }
        let id = song.id;
        self.spawn(waker, move |server| match server.like(&id, on) {
            Ok(()) => Msg::Liked(server.liked()),
            Err(e) => Msg::LikeFailed(id, on, e),
        });
    }

    /// The song before (or this one from its start, when well into it).
    pub(super) fn previous(&mut self, volume: f32) {
        if self.position() > Duration::from_secs(4) || self.history.is_empty() {
            self.seek(Duration::ZERO);
            return;
        }
        let Some(before) = self.history.pop() else { return };
        // The one ahead goes back in line, after the one playing.
        if let Some((song, track)) = self.next.take() {
            cancel(&track.shared);
            self.queue.push_front(song);
        }
        if let Some(song) = self.current.clone() {
            self.queue.push_front(song);
        }
        self.queue.push_front(before);
        self.skip_without_history(volume);
    }

    /// The downloads stopped, and the reader of the one playing let go (it may be waiting for data).
    fn cancel_streams(&mut self) {
        if let Some((_, track)) = self.next.take() {
            cancel(&track.shared);
        }
        if let Some((shared, _)) = self.playing_stream.take() {
            cancel(&shared);
        }
    }

    /// The song the ones like it are drawn from: the last one coming, else the one playing, else the
    /// last one played.
    fn seed(&self) -> Option<&Song> {
        self.queue.back().or(self.next.as_ref().map(|(s, _)| s)).or(self.current.as_ref()).or(self.history.last())
    }

    pub(super) fn stop(&mut self) {
        self.generation += 1;
        self.station = None;
        self.history.clear();
        self.all_asked = false;
        self.queue.clear();
        self.cancel_streams();
        self.current = None;
        self.asking = false;
        self.downloading = false;
        self.paused = false;
        self.failures = 0;
        self.parked = None;
        self.seek_to = None;
        // The device closed too: nothing keeps the sound output busy.
        self.audio = None;
        // The Cast device's app closed (it was playing this radio).
        self.casting = None;
    }

    /// The Cast devices on the network, looked for again.
    pub(super) fn find_devices(&mut self, waker: &Waker) {
        self.devices = None;
        let (tx, waker) = (self.tx.clone(), waker.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Devices(crate::cast::discover(Duration::from_secs(3))));
            waker.request_repaint();
        });
    }

    /// The music sent to `device` (None: played here again), the song playing taken up there where it is.
    pub(super) fn cast(&mut self, device: Option<crate::cast::Device>, waker: &Waker) {
        if self.cast_to == device {
            return;
        }
        self.casting = None;
        self.cast_to = device;
        // Here again: the song goes on, heard (the volume set back by `tick`).
        if self.cast_to.is_none() {
            if let Some(audio) = &self.audio
                && !self.paused
                && self.current.is_some()
            {
                audio.player.play();
            }
            return;
        }
        if self.current.is_some() && self.parked.is_none() {
            self.connect_cast(waker);
            self.cast_current(self.position().as_secs_f64());
        }
    }

    fn connect_cast(&mut self, waker: &Waker) {
        if self.casting.is_none()
            && let Some(device) = self.cast_to.clone()
        {
            self.casting = Some(Casting { session: crate::cast::Session::start(device, waker.clone()), ready: false, loaded: None, waiting: None, volume: None });
        }
    }

    /// The song playing sent to the device, from `start`; here, it waits for the device to play.
    fn cast_current(&mut self, start: f64) {
        let (Some(casting), Some(song), Some(server)) = (self.casting.as_mut(), &self.current, &self.server) else { return };
        if let Some(audio) = &self.audio {
            audio.player.pause();
        }
        casting.waiting = Some(Instant::now());
        casting.loaded = Some(song.id.clone());
        let (url, kind) = server.stream_url(song);
        let cover = (!song.cover.is_empty()).then(|| server.cover_url(&song.cover, 600));
        casting.session.load(crate::cast::Media { url, content_type: kind.to_owned(), title: song.title.clone(), artist: song.artist.clone(), album: song.album.clone(), cover, start });
    }

    /// What the Cast device told: the song here follows it.
    fn follow_cast(&mut self, volume: f32, t: &Strings) {
        let Some(casting) = self.casting.as_mut() else { return };
        let mut closed = None;
        let mut load = false;
        for report in casting.session.poll() {
            match report {
                crate::cast::Report::Ready => {
                    casting.ready = true;
                    load = casting.loaded.is_none();
                }
                crate::cast::Report::Status { state, idle_reason, time } => match (state.as_str(), idle_reason.as_deref()) {
                    ("PLAYING", _) => {
                        if casting.waiting.take().is_some() {
                            if let Some(audio) = &self.audio {
                                let _ = audio.player.try_seek(Duration::from_secs_f64(time));
                                audio.player.play();
                            }
                            self.paused = false;
                        } else if self.paused {
                            // Played again from the device (or a phone).
                            self.paused = false;
                            if let Some(audio) = &self.audio {
                                audio.player.play();
                            }
                        }
                    }
                    ("PAUSED", _) if !self.paused && casting.waiting.is_none() => {
                        self.paused = true;
                        if let Some(audio) = &self.audio {
                            audio.player.pause();
                        }
                    }
                    ("IDLE", Some("ERROR")) => closed = Some(t.music_cast_failed.to_owned()),
                    // Stopped from elsewhere (another app on the device, the remote).
                    ("IDLE", Some("CANCELLED" | "INTERRUPTED")) => closed = Some(String::new()),
                    _ => {}
                },
                crate::cast::Report::Closed(why) => closed = Some(if why.is_empty() { String::new() } else { format!("{} : {why}", t.music_cast_failed) }),
            }
        }
        // Too long waiting for the device: the song goes on here, still silent.
        if let Some(casting) = self.casting.as_mut()
            && casting.waiting.is_some_and(|at| at.elapsed() > Duration::from_secs(15))
        {
            casting.waiting = None;
            if let Some(audio) = &self.audio
                && !self.paused
            {
                audio.player.play();
            }
        }
        if let Some(why) = closed {
            crate::log::error(&format!("music: cast: {why}"));
            self.cast_to = None;
            self.casting = None;
            if !why.is_empty() {
                self.error = Some(why);
            }
            if let Some(audio) = &self.audio
                && !self.paused
            {
                audio.player.play();
            }
            return;
        }
        if load {
            self.cast_current(self.position().as_secs_f64());
        }
        // The volume set here goes to the device (not the first one: the device keeps its own).
        if let Some(casting) = self.casting.as_mut() {
            match casting.volume {
                None => casting.volume = Some(volume),
                Some(v) if (v - volume).abs() > 0.005 => {
                    casting.volume = Some(volume);
                    casting.session.volume(volume);
                }
                _ => {}
            }
        }
    }

    /// What the media keys (or the system's player) asked.
    pub(super) fn command(&mut self, command: crate::media_keys::Command, volume: f32) {
        use crate::media_keys::Command;
        match command {
            Command::Toggle => self.toggle_pause(),
            Command::Play if self.paused => self.toggle_pause(),
            Command::Pause if !self.paused => self.toggle_pause(),
            Command::Play | Command::Pause => {}
            Command::Next => self.skip(volume),
            Command::Previous => self.previous(volume),
            Command::Stop => self.stop(),
            Command::Seek(secs) => self.seek(Duration::from_secs_f64(secs.max(0.0))),
        }
    }

    /// The song, as shown in the system's player; None between two songs.
    pub(super) fn now_playing(&self) -> Option<crate::media_keys::NowPlaying> {
        let song = self.current.as_ref()?;
        Some(crate::media_keys::NowPlaying { title: song.title.clone(), artist: song.artist.clone(), album: song.album.clone(), duration: song.duration as f64, elapsed: self.position().as_secs_f64(), paused: self.paused })
    }

    pub(super) fn seek(&mut self, to: Duration) {
        if self.parked.is_some() {
            self.parked = Some(to);
            return;
        }
        let (Some(audio), Some(song), Some((shared, len))) = (&self.audio, &self.current, &self.playing_stream) else { return };
        // Not past what has arrived (the sound would wait for it, and the window with it).
        let buffer = shared.0.lock().unwrap();
        let ready = match len {
            _ if buffer.done => 1.0,
            Some(len) if *len > 0 => buffer.data.len() as f64 / *len as f64 * 0.97,
            _ => 0.0,
        };
        drop(buffer);
        if ready == 0.0 {
            return;
        }
        let to = to.min(Duration::from_secs_f64(song.duration as f64 * ready));
        if let Some(casting) = &self.casting {
            casting.session.seek(to.as_secs_f64());
        }
        {
            if let Err(e) = audio.player.try_seek(to) {
                crate::log::error(&format!("music: seek: {e}"));
            }
        }
    }

    pub(super) fn toggle_pause(&mut self) {
        // Taken up after a restart: the song downloaded now, and played from where it was.
        if let Some(at) = self.parked.take() {
            if let Some(song) = self.current.take() {
                self.queue.push_front(song);
            }
            self.seek_to = (at > Duration::from_secs(2)).then_some(at);
            self.paused = false;
            return;
        }
        self.paused = !self.paused;
        if let Some(casting) = &self.casting {
            if self.paused { casting.session.pause() } else { casting.session.play() }
        }
        if let Some(audio) = &self.audio
            && self.casting.as_ref().is_none_or(|c| c.waiting.is_none())
        {
            if self.paused { audio.player.pause() } else { audio.player.play() }
        }
    }

    /// The song playing stops; the next one starts as soon as it is there.
    pub(super) fn skip(&mut self, volume: f32) {
        if let Some(song) = self.current.clone() {
            self.remember(song);
        }
        self.skip_without_history(volume);
    }

    fn remember(&mut self, song: Song) {
        self.history.push(song);
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
    }

    fn skip_without_history(&mut self, volume: f32) {
        if let Some((shared, _)) = self.playing_stream.take() {
            cancel(&shared);
        }
        if let Some(audio) = &mut self.audio {
            audio.player = rodio::Player::connect_new(audio.device.mixer());
            audio.player.set_volume(volume);
        }
        self.current = None;
        self.paused = false;
        self.parked = None;
        self.seek_to = None;
        self.scrub = None;
    }

    /// What arrived, what to ask for, and the next song when this one ends. Each frame.
    pub(super) fn tick(&mut self, waker: &Waker, volume: f32, t: &'static Strings) {
        self.waker = Some(waker.clone());
        self.follow_cast(volume, t);
        // Sent to a device: silent here.
        if let Some(audio) = &self.audio {
            audio.player.set_volume(if self.cast_to.is_some() { 0.0 } else { volume });
        }
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Genres(result) => {
                    self.genres_loading = false;
                    self.genres = Some(result.map_err(|e| describe(&e, t)));
                }
                Msg::Songs(generation, result) if generation == self.generation => {
                    self.asking = false;
                    match result {
                        Ok(songs) if songs.is_empty() && self.queue.is_empty() && self.next.is_none() && self.current.is_none() => {
                            let liked = self.station == Some(Station::Liked);
                            self.stop();
                            self.error = Some(if liked { t.music_no_liked } else { t.music_no_songs }.to_owned());
                        }
                        Ok(mut songs) => {
                            if self.station.as_ref().is_some_and(Station::finite) {
                                self.all_asked = true;
                            }
                            // The liked ones come round again: not twice in a row.
                            if self.station == Some(Station::Liked) {
                                shuffle(&mut songs);
                                let near: Vec<String> = self.queue.iter().chain(self.current.as_ref()).chain(self.next.as_ref().map(|(s, _)| s)).map(|s| s.id.clone()).collect();
                                if songs.len() > near.len() {
                                    songs.retain(|s| !near.contains(&s.id));
                                }
                            }
                            self.queue.extend(songs);
                        }
                        Err(e) => {
                            self.stop();
                            self.error = Some(describe(&e, t));
                        }
                    }
                }
                Msg::Track(generation, song, result) if generation == self.generation => {
                    self.downloading = false;
                    match result {
                        Ok(track) => self.next = Some((*song, track)),
                        Err(e) => self.failed(describe(&e, t)),
                    }
                }
                Msg::Liked(result) => {
                    self.liked_loading = false;
                    self.liked = Some(result.map_err(|e| describe(&e, t)));
                }
                Msg::LikeFailed(id, on, e) => {
                    // Shown as it was.
                    if let Some(song) = self.current.as_mut().filter(|s| s.id == id && s.liked() == on) {
                        song.starred = if on { None } else { Some(String::new()) };
                    }
                    self.error = Some(describe(&e, t));
                }
                Msg::Devices(found) => self.devices = Some(found),
                // For a radio stopped since.
                Msg::Songs(..) | Msg::Track(..) => {}
            }
        }
        let Some(station) = self.station.clone() else { return };
        // Parked (after a restart): nothing asked nor downloaded until it is played.
        if self.parked.is_some() {
            return;
        }
        // A parked song played: moved to where it was once that much of it has come.
        if let (Some(to), Some(song), Some((shared, len))) = (self.seek_to, &self.current, &self.playing_stream) {
            let buffer = shared.0.lock().unwrap();
            let ready = match len {
                _ if buffer.done => 1.0,
                Some(len) if *len > 0 => buffer.data.len() as f64 / *len as f64 * 0.97,
                _ => 0.0,
            };
            drop(buffer);
            if ready * song.duration as f64 >= to.as_secs_f64() {
                self.seek_to = None;
                self.seek(to);
                if let Some(audio) = &self.audio
                    && !self.paused
                {
                    audio.player.play();
                }
            } else {
                waker.request_repaint_after(Duration::from_millis(250));
            }
        }
        // An album or a list come to its end: songs like the last one go on after it, never stopping.
        let mut station = station;
        if station.finite() && self.all_asked && self.queue.is_empty()
            && let Some(seed) = self.seed()
        {
            station = Station::Similar(seed.artist.clone());
            self.station = Some(station.clone());
            self.all_asked = false;
        }
        if self.queue.len() < 3 && !self.asking && !self.all_asked {
            self.asking = true;
            let generation = self.generation;
            let station = station.clone();
            let seed = self.seed().cloned();
            let near: Vec<String> = self.history.iter().chain(&self.queue).chain(self.current.as_ref()).chain(self.next.as_ref().map(|(s, _)| s)).map(|s| s.id.clone()).collect();
            self.spawn(waker, move |server| {
                let songs = match &station {
                    Station::Genre(genre) => server.random_songs(genre.as_deref(), BATCH),
                    Station::Liked => server.liked(),
                    Station::Album { id, .. } => server.album(id).map(|(_, songs)| songs),
                    Station::List(_) => Ok(Vec::new()),
                    Station::Similar(_) => similar(server, seed.as_ref(), &near),
                };
                Msg::Songs(generation, songs)
            });
        }
        // Played well enough to count (half of it, or four minutes): told to the server.
        if let Some(song) = &self.current
            && !self.scrobbled
            && self.position().as_secs() >= (song.duration as u64 / 2).clamp(1, 240)
        {
            self.scrobbled = true;
            let id = song.id.clone();
            self.spawn_quiet(move |server| {
                let _ = server.scrobble(&id, true);
            });
        }
        // One song ahead, downloaded while the other plays.
        if self.next.is_none() && !self.downloading && let Some(song) = self.queue.pop_front() {
            self.downloading = true;
            let generation = self.generation;
            self.spawn(waker, move |server| {
                let track = open(server, &song).map(Box::new);
                Msg::Track(generation, Box::new(song), track)
            });
        }
        let ended = self.audio.as_ref().is_none_or(|a| a.player.empty());
        if ended && !self.paused {
            if let Some(song) = self.current.take() {
                self.remember(song);
            }
            // A finite radio, over.
            if self.all_asked && self.queue.is_empty() && self.next.is_none() && !self.downloading && station.finite() {
                self.stop();
                return;
            }
            if let Some((shared, _)) = self.playing_stream.take() {
                cancel(&shared);
            }
            if let Some((song, track)) = self.next.take() {
                self.play(song, track, t);
            }
        }
        // To see the song end, and the time go by.
        waker.request_repaint_after(Duration::from_millis(500));
    }

    fn failed(&mut self, error: String) {
        self.failures += 1;
        crate::log::error(&format!("music: {error}"));
        if self.failures >= MAX_FAILURES {
            self.stop();
            self.error = Some(error);
        }
    }

    #[allow(clippy::boxed_local)] // Boxed as it came in the message (a decoder is big).
    fn play(&mut self, song: Song, track: Box<Track>, t: &Strings) {
        if self.audio.is_none() {
            match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(mut device) => {
                    device.log_on_drop(false);
                    let player = rodio::Player::connect_new(device.mixer());
                    self.audio = Some(Audio { device, player });
                }
                Err(e) => {
                    cancel(&track.shared);
                    self.stop();
                    self.error = Some(format!("{} : {e}", t.music_no_device));
                    return;
                }
            }
        }
        if let Some(audio) = &self.audio {
            audio.player.append(track.source);
            // A parked song: silent until it is where it was.
            if self.seek_to.is_none() {
                audio.player.play();
            } else {
                audio.player.pause();
            }
        }
        self.playing_stream = Some((track.shared, track.len));
        // A drag of the bar left over: not over the new song.
        self.scrub = None;
        self.failures = 0;
        self.scrobbled = false;
        // "Now playing", for the server's other players.
        let id = song.id.clone();
        self.spawn_quiet(move |server| {
            let _ = server.scrobble(&id, false);
        });
        self.current = Some(song);
        // Sent to a device: it plays it, this one waits for it.
        if self.cast_to.is_some() {
            if let Some(audio) = &self.audio {
                audio.player.set_volume(0.0);
            }
            if let Some(waker) = self.waker.clone() {
                self.connect_cast(&waker);
            }
            // Kept by the connection until the device's app is open.
            self.cast_current(self.seek_to.map_or(0.0, |d| d.as_secs_f64()));
        }
    }

    /// The songs coming, in order: the one ready next, then the others.
    pub(super) fn upcoming(&self) -> Vec<Song> {
        self.next.iter().map(|(s, _)| s.clone()).chain(self.queue.iter().cloned()).collect()
    }

    /// The `k`th song coming (as `upcoming` lists them) played now; those before it go by.
    pub(super) fn jump(&mut self, k: usize, volume: f32) {
        let mut skip = k;
        if skip > 0
            && let Some((song, track)) = self.next.take()
        {
            cancel(&track.shared);
            self.remember(song);
            skip -= 1;
        }
        for _ in 0..skip.min(self.queue.len()) {
            if let Some(song) = self.queue.pop_front() {
                self.remember(song);
            }
        }
        self.skip(volume);
    }

    /// The `k`th song coming taken out of the queue.
    pub(super) fn remove_upcoming(&mut self, k: usize) {
        match (&self.next, k) {
            (Some(_), 0) => {
                if let Some((_, track)) = self.next.take() {
                    cancel(&track.shared);
                }
                self.downloading = false;
            }
            (Some(_), k) => {
                self.queue.remove(k - 1);
            }
            (None, k) => {
                self.queue.remove(k);
            }
        }
    }

    /// Songs played after those coming; a new radio of them when nothing plays.
    pub(super) fn enqueue(&mut self, server: Option<Server>, songs: Vec<Song>) {
        if self.station.is_none() {
            self.start(server, Station::List("Claude".into()), songs);
            return;
        }
        self.queue.extend(songs);
        // A radio drawing songs by itself goes on after them.
        if matches!(self.station, Some(Station::List(_))) {
            self.all_asked = true;
        }
    }

    /// What plays and what comes, for Claude (`ronnie music`).
    pub(super) fn status(&self, volume: f32) -> String {
        let mut out = String::new();
        let station = match &self.station {
            None => {
                out.push_str("nothing plays");
                if let Some(e) = &self.error {
                    out.push_str(&format!(" (last error: {e})"));
                }
                return out;
            }
            Some(Station::Genre(None)) => "radio, any genre".to_owned(),
            Some(Station::Genre(Some(g))) => format!("radio, genre {g}"),
            Some(Station::Liked) => "the songs liked, shuffled".to_owned(),
            Some(Station::Album { name, .. }) => format!("album {name}"),
            Some(Station::List(name)) => format!("list {name}"),
            Some(Station::Similar(artist)) => format!("songs like {artist}'s, after the album or list ended"),
        };
        match &self.current {
            Some(song) => out.push_str(&format!(
                "{}: {}\n{} / {}{}",
                if self.paused { "paused" } else { "playing" },
                crate::musiccli::song_line(song),
                fmt_secs(self.position().as_secs() as u32),
                fmt_secs(song.duration),
                if self.paused { " (paused)" } else { "" }
            )),
            None => out.push_str("loading the next song"),
        }
        out.push_str(&format!("\nfrom: {station}\nvolume: {}%", (volume * 100.0).round()));
        let coming: Vec<String> = self.next.iter().map(|(s, _)| s).chain(self.queue.iter()).take(15).map(crate::musiccli::song_line).collect();
        if !coming.is_empty() {
            let more = self.queue.len() + usize::from(self.next.is_some());
            out.push_str(&format!("\nnext ({more}):\n{}", coming.join("\n")));
        }
        if let Some(e) = &self.error {
            out.push_str(&format!("\nlast error: {e}"));
        }
        out
    }

    pub(super) fn position(&self) -> Duration {
        if let Some(at) = self.parked {
            return at;
        }
        self.audio.as_ref().map_or(Duration::ZERO, |a| a.player.get_pos())
    }
}


/// In a random order (no need for a good one).
/// Songs like `seed`, none of `near` (played lately, or coming): the server's similar ones, shuffled,
/// else songs of its genre at random, else any.
fn similar(server: &Server, seed: Option<&Song>, near: &[String]) -> Result<Vec<Song>, Failure> {
    let fresh = |songs: Vec<Song>| songs.into_iter().filter(|s| !near.contains(&s.id)).collect::<Vec<_>>();
    let mut songs = seed.filter(|s| !s.artist_id.is_empty()).and_then(|s| server.similar_songs(&s.artist_id, BATCH).ok()).map(fresh).unwrap_or_default();
    shuffle(&mut songs);
    songs.truncate(BATCH as usize / 2);
    if songs.len() < 5
        && let Some(genre) = seed.map(|s| s.genre.as_str()).filter(|g| !g.is_empty())
        && let Ok(more) = server.random_songs(Some(genre), BATCH / 2)
    {
        songs.extend(fresh(more));
    }
    if songs.len() < 5 {
        songs.extend(fresh(server.random_songs(None, BATCH / 2)?));
    }
    Ok(songs)
}

pub(super) fn shuffle<T>(items: &mut [T]) {
    let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
    for i in (1..items.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        items.swap(i, (seed % (i as u64 + 1)) as usize);
    }
}

// The library.

/// Covers downloaded at once, at most.
const COVER_WORKERS: usize = 6;
/// The size covers are asked for: the grids', and the headers'.
pub(super) const COVER: u32 = 300;
pub(super) const COVER_BIG: u32 = 600;
/// Albums asked for at a time on the "Albums" page.
const PAGE: u32 = 60;
const HOME_ROWS: [AlbumOrder; 4] = [AlbumOrder::Newest, AlbumOrder::Recent, AlbumOrder::Frequent, AlbumOrder::Random];

/// A place in the library.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum View {
    Home,
    Albums(AlbumOrder),
    Artists,
    Liked,
    Playlists,
    Album(String),
    Artist(String),
    Playlist(String),
    Search(String),
    /// What was listened to most, as the server counts it (see musicstats.rs).
    Stats,
}

/// What a place shows, once loaded.
pub(super) enum LibPage {
    Home(Vec<(AlbumOrder, Vec<Album>)>),
    /// And whether there may be more.
    Albums(Vec<Album>, bool),
    Artists(Vec<Artist>),
    Liked(Vec<Song>, Vec<Album>),
    Playlists(Vec<Playlist>),
    Album(Album, Vec<Song>),
    Artist(Artist, Vec<Album>),
    Playlist(Playlist, Vec<Song>),
    /// And whether there may be more songs.
    Search(Found, bool),
    Stats(super::musicstats::ServerStats),
}

enum LibMsg {
    Page(View, Result<LibPage, Failure>),
    /// More albums for the "Albums" page.
    More(AlbumOrder, Result<Vec<Album>, Failure>),
    MoreSongs(String, Result<Vec<Song>, Failure>),
    Cover(String, u32, Option<Arc<RenderImage>>),
    /// A song's words (None: none found).
    Lyrics(String, Option<crate::subsonic::Lyrics>),
    /// A playlist's change done (or not), and the new one's id.
    Edited(PlaylistEdit, Result<Option<String>, Failure>),
}

/// A change to the playlists, sent to the server one at a time (in the order asked: the places of
/// the songs taken out are those after the changes before).
#[derive(Clone, Debug)]
pub(super) enum PlaylistEdit {
    Create { name: String, songs: Vec<Song> },
    Rename { id: String, name: String },
    /// Songs added at its end (`name`: the playlist's, to tell it).
    Add { id: String, name: String, songs: Vec<Song> },
    /// The song at that place taken out.
    Remove { id: String, index: usize },
    /// Its songs, in their new order.
    Reorder { id: String, songs: Vec<String> },
    Delete { id: String, name: String },
}

enum Cover {
    Loading,
    Ready(Arc<RenderImage>),
    /// When it failed: asked again a little later (the network may be back, after a wake from sleep).
    Failed(Instant),
}

/// How long a cover that failed waits before it is asked again.
const COVER_RETRY: Duration = Duration::from_secs(10);

pub(super) struct Library {
    pub(super) server: Option<Server>,
    pub(super) view: View,
    pub(super) back: Vec<View>,
    pub(super) pages: HashMap<View, Result<LibPage, String>>,
    loading: HashSet<View>,
    pub(super) more_loading: bool,
    covers: HashMap<(String, u32), Cover>,
    /// Covers waiting for a worker, and how many work.
    waiting: VecDeque<(String, u32)>,
    workers: usize,
    tx: mpsc::Sender<LibMsg>,
    rx: mpsc::Receiver<LibMsg>,
    /// Songs' words, by song: None while asked for. Asked once a song (the server, then LRCLIB).
    lyrics: HashMap<String, Option<Option<crate::subsonic::Lyrics>>>,
    /// The song whose words to ask for next.
    lyrics_wanted: Option<Song>,
    /// The playlists' changes waiting, and one being made.
    edits: VecDeque<PlaylistEdit>,
    editing: bool,
    /// What to tell of the changes made (done, the text), for the window's notices.
    pub(super) told: Vec<(bool, String)>,
}

impl Default for Library {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { server: None, view: View::Home, back: Vec::new(), pages: HashMap::new(), loading: HashSet::new(), more_loading: false, covers: HashMap::new(), waiting: VecDeque::new(), workers: 0, lyrics: HashMap::new(), lyrics_wanted: None, tx, rx, edits: VecDeque::new(), editing: false, told: Vec::new() }
    }
}

/// The places of the library's navigation (in the page, and in the island): where each leads, its
/// icon, its name.
pub(super) fn nav_entries(t: &Strings) -> [(View, &'static str, &'static str); 6] {
    [(View::Home, "home", t.lib_home), (View::Albums(AlbumOrder::Newest), "disc", t.lib_albums), (View::Artists, "user", t.lib_artists), (View::Liked, "heart", t.music_liked), (View::Playlists, "list", t.lib_playlists), (View::Stats, "activity", t.lib_stats)]
}

/// Which of `nav_entries` a place belongs to (6: none, a search).
pub(super) fn nav_section(view: &View) -> usize {
    match view {
        View::Albums(_) | View::Album(_) => 1,
        View::Artists | View::Artist(_) => 2,
        View::Liked => 3,
        View::Playlists | View::Playlist(_) => 4,
        View::Stats => 5,
        View::Search(_) => 6,
        View::Home => 0,
    }
}

impl Library {
    /// The page opened, on `view` if given; the server taken again from the settings (it may have changed).
    pub(super) fn open(&mut self, server: Option<Server>, view: Option<View>) {
        let changed = match (&self.server, &server) {
            (Some(a), Some(b)) => a.address() != b.address(),
            _ => true,
        };
        if changed {
            self.pages.clear();
            self.covers.clear();
            self.back.clear();
            self.view = View::Home;
        }
        self.server = server;
        if let Some(view) = view {
            self.go(view);
        }
    }

    pub(super) fn needs_server(&self) -> bool {
        self.server.is_none()
    }

    pub(super) fn go(&mut self, view: View) {
        if view != self.view {
            self.back.push(std::mem::replace(&mut self.view, view));
        }
    }

    fn spawn(&self, waker: &Waker, job: impl FnOnce(&Server) -> LibMsg + Send + 'static) {
        let Some(server) = self.server.clone() else { return };
        let (tx, waker) = (self.tx.clone(), waker.clone());
        std::thread::spawn(move || {
            let _ = tx.send(job(&server));
            waker.request_repaint();
        });
    }

    pub(super) fn load(&mut self, waker: &Waker, view: View) {
        if self.loading.contains(&view) {
            return;
        }
        self.loading.insert(view.clone());
        self.spawn(waker, move |server| {
            let page = match &view {
                // The rows asked for together.
                View::Home => std::thread::scope(|scope| {
                    let rows: Vec<_> = HOME_ROWS.iter().map(|order| scope.spawn(move || server.albums(*order, 18, 0).map(|albums| (*order, albums)))).collect();
                    rows.into_iter().map(|row| row.join().unwrap_or(Err(Failure::NotSubsonic))).collect::<Result<Vec<_>, _>>().map(LibPage::Home)
                }),
                View::Albums(order) => server.albums(*order, PAGE, 0).map(|albums| {
                    let more = albums.len() as u32 == PAGE;
                    LibPage::Albums(albums, more)
                }),
                View::Artists => server.artists().map(LibPage::Artists),
                View::Liked => server.liked().and_then(|songs| Ok(LibPage::Liked(songs, server.albums(AlbumOrder::Starred, 100, 0)?))),
                View::Playlists => server.playlists().map(LibPage::Playlists),
                View::Album(id) => server.album(id).map(|(album, songs)| LibPage::Album(album, songs)),
                View::Artist(id) => server.artist(id).map(|(artist, albums)| LibPage::Artist(artist, albums)),
                View::Playlist(id) => server.playlist(id).map(|(playlist, songs)| LibPage::Playlist(playlist, songs)),
                View::Search(query) => server.search(query).map(|found| {
                    let more = found.songs.len() == crate::subsonic::SEARCH_SONGS;
                    LibPage::Search(found, more)
                }),
                View::Stats => super::musicstats::gather(server).map(LibPage::Stats),
            };
            LibMsg::Page(view, page)
        });
    }

    /// More albums for the "Albums" page, or more songs found.
    pub(super) fn more(&mut self, waker: &Waker, view: &View) {
        match view {
            View::Albums(order) => {
                let offset = match self.pages.get(view) {
                    Some(Ok(LibPage::Albums(albums, _))) => albums.len() as u32,
                    _ => return,
                };
                let order = *order;
                self.more_loading = true;
                self.spawn(waker, move |server| LibMsg::More(order, server.albums(order, PAGE, offset)));
            }
            View::Search(query) => {
                let offset = match self.pages.get(view) {
                    Some(Ok(LibPage::Search(found, _))) => found.songs.len(),
                    _ => return,
                };
                let query = query.clone();
                self.more_loading = true;
                self.spawn(waker, move |server| {
                    let songs = server.search_songs(&query, offset);
                    LibMsg::MoreSongs(query, songs)
                });
            }
            _ => {}
        }
    }

    /// What arrived, and the covers waiting given to the workers. Each frame.
    pub(super) fn poll(&mut self, waker: &Waker, t: &Strings) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                LibMsg::Page(view, page) => {
                    self.loading.remove(&view);
                    self.pages.insert(view, page.map_err(|e| describe(&e, t)));
                }
                LibMsg::More(order, albums) => {
                    self.more_loading = false;
                    if let Some(Ok(LibPage::Albums(albums_shown, may_have_more))) = self.pages.get_mut(&View::Albums(order)) {
                        match albums {
                            Ok(more) => {
                                *may_have_more = more.len() as u32 == PAGE;
                                albums_shown.extend(more);
                            }
                            // Not asked again and again: the end, until reloaded.
                            Err(e) => {
                                *may_have_more = false;
                                crate::log::error(&format!("music: more albums: {}", describe(&e, t)));
                            }
                        }
                    }
                }
                LibMsg::MoreSongs(query, songs) => {
                    self.more_loading = false;
                    if let Some(Ok(LibPage::Search(found, may_have_more))) = self.pages.get_mut(&View::Search(query)) {
                        match songs {
                            Ok(more) => {
                                *may_have_more = more.len() == crate::subsonic::SEARCH_SONGS;
                                // Not twice the same (the results may have moved meanwhile).
                                let known: HashSet<String> = found.songs.iter().map(|s| s.id.clone()).collect();
                                found.songs.extend(more.into_iter().filter(|s| !known.contains(&s.id)));
                            }
                            Err(e) => {
                                *may_have_more = false;
                                crate::log::error(&format!("music: more songs: {}", describe(&e, t)));
                            }
                        }
                    }
                }
                LibMsg::Edited(edit, result) => {
                    self.editing = false;
                    self.edited(edit, result, t);
                }
                LibMsg::Lyrics(id, found) => {
                    self.lyrics.insert(id, Some(found));
                }
                LibMsg::Cover(id, size, image) => {
                    self.workers -= 1;
                    let cover = match image {
                        Some(image) => Cover::Ready(image),
                        None => Cover::Failed(Instant::now()),
                    };
                    self.covers.insert((id, size), cover);
                }
            }
        }
        // The next change to the playlists.
        if !self.editing && let Some(edit) = self.edits.pop_front() {
            self.editing = true;
            self.spawn(waker, move |server| {
                let mut edit = edit;
                // Never twice the same song in a playlist: those already there (or given twice) left out.
                if let PlaylistEdit::Add { id, songs, .. } = &mut edit {
                    let mut there: HashSet<String> = match server.playlist(id) {
                        Ok((_, have)) => have.into_iter().map(|s| s.id).collect(),
                        Err(e) => return LibMsg::Edited(edit, Err(e)),
                    };
                    songs.retain(|s| there.insert(s.id.clone()));
                    if songs.is_empty() {
                        return LibMsg::Edited(edit, Ok(None));
                    }
                }
                let ids = |songs: &[Song]| songs.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
                let result = match &edit {
                    PlaylistEdit::Create { name, songs } => server.create_playlist(name, &ids(songs)),
                    PlaylistEdit::Rename { id, name } => server.update_playlist(id, Some(name), &[], &[]).map(|()| None),
                    PlaylistEdit::Add { id, songs, .. } => server.update_playlist(id, None, &ids(songs), &[]).map(|()| None),
                    PlaylistEdit::Remove { id, index } => server.update_playlist(id, None, &[], &[*index]).map(|()| None),
                    PlaylistEdit::Reorder { id, songs } => server.replace_playlist(id, songs).map(|()| None),
                    PlaylistEdit::Delete { id, .. } => server.delete_playlist(id).map(|()| None),
                };
                LibMsg::Edited(edit, result)
            });
            changed = true;
        }
        // Words asked for.
        if let Some(song) = self.lyrics_wanted.take() {
            self.spawn(waker, move |server| {
                let found = server.lyrics(&song).or_else(|| crate::subsonic::lrclib_lyrics(&song));
                LibMsg::Lyrics(song.id.clone(), found)
            });
            changed = true;
        }
        // The covers waiting, as workers free up.
        while self.workers < COVER_WORKERS {
            let Some((id, size)) = self.waiting.pop_front() else { break };
            self.workers += 1;
            self.spawn(waker, move |server| {
                let image = server.cover(&id, size).ok().and_then(|bytes| image::load_from_memory(&bytes).ok()).map(|image| {
                    let mut rgba = image.to_rgba8();
                    // GPUI draws BGRA.
                    for pixel in rgba.chunks_exact_mut(4) {
                        pixel.swap(0, 2);
                    }
                    Arc::new(RenderImage::new([image::Frame::new(rgba)]))
                });
                LibMsg::Cover(id, size, image)
            });
        }
        changed
    }

    /// A song's words: None while they are asked for, Some(None) when there are none.
    pub(super) fn lyrics(&mut self, song: &Song) -> Option<Option<&crate::subsonic::Lyrics>> {
        if !self.lyrics.contains_key(&song.id) && self.server.is_some() {
            self.lyrics.insert(song.id.clone(), None);
            self.lyrics_wanted = Some(song.clone());
        }
        self.lyrics.get(&song.id)?.as_ref().map(Option::as_ref)
    }

    /// A cover, asked for the first time it is wanted; None until it is there.
    pub(super) fn cover(&mut self, id: &str, size: u32) -> Option<Arc<RenderImage>> {
        if id.is_empty() {
            return None;
        }
        let key = (id.to_owned(), size);
        let ask = match self.covers.get(&key) {
            None => true,
            Some(Cover::Failed(at)) => at.elapsed() >= COVER_RETRY,
            _ => false,
        };
        if ask {
            self.covers.insert(key.clone(), Cover::Loading);
            self.waiting.push_back(key.clone());
        }
        match self.covers.get(&key) {
            Some(Cover::Ready(image)) => Some(image.clone()),
            _ => None,
        }
    }

    /// A song liked or no longer, everywhere it shows.
    pub(super) fn set_liked(&mut self, id: &str, on: bool) {
        let starred = on.then(|| chrono::Local::now().to_rfc3339());
        for page in self.pages.values_mut().flatten() {
            let songs = match page {
                LibPage::Album(_, songs) | LibPage::Playlist(_, songs) => songs,
                LibPage::Search(found, _) => &mut found.songs,
                LibPage::Liked(songs, _) => {
                    // Gone from the liked ones, or back (at its place once reloaded).
                    if !on {
                        songs.retain(|s| s.id != id);
                    }
                    songs
                }
                _ => continue,
            };
            for song in songs.iter_mut().filter(|s| s.id == id) {
                song.starred = starred.clone();
            }
        }
        if on {
            self.pages.remove(&View::Liked);
        }
    }

    /// A change to the playlists: shown at once (what can be), then made on the server.
    pub(super) fn edit(&mut self, edit: PlaylistEdit) {
        match &edit {
            PlaylistEdit::Rename { id, name } => {
                if let Some(Ok(LibPage::Playlist(p, _))) = self.pages.get_mut(&View::Playlist(id.clone())) {
                    p.name = name.clone();
                }
                if let Some(Ok(LibPage::Playlists(list))) = self.pages.get_mut(&View::Playlists) {
                    for p in list.iter_mut().filter(|p| &p.id == id) {
                        p.name = name.clone();
                    }
                }
            }
            PlaylistEdit::Remove { id, index } => {
                if let Some(Ok(LibPage::Playlist(p, songs))) = self.pages.get_mut(&View::Playlist(id.clone()))
                    && *index < songs.len()
                {
                    let song = songs.remove(*index);
                    p.songs = p.songs.saturating_sub(1);
                    p.duration = p.duration.saturating_sub(song.duration);
                }
            }
            PlaylistEdit::Delete { id, .. } => {
                self.pages.remove(&View::Playlist(id.clone()));
                if let Some(Ok(LibPage::Playlists(list))) = self.pages.get_mut(&View::Playlists) {
                    list.retain(|p| &p.id != id);
                }
                // Not to come back to it.
                self.back.retain(|v| v != &View::Playlist(id.clone()));
                if self.view == View::Playlist(id.clone()) {
                    self.view = self.back.pop().unwrap_or(View::Playlists);
                }
            }
            _ => {}
        }
        self.edits.push_back(edit);
    }

    /// The songs of a playlist moved: `from` to `to`, shown at once, then sent.
    pub(super) fn move_song(&mut self, id: &str, from: usize, to: usize) {
        let Some(Ok(LibPage::Playlist(_, songs))) = self.pages.get_mut(&View::Playlist(id.to_owned())) else { return };
        if from >= songs.len() || to >= songs.len() || from == to {
            return;
        }
        let song = songs.remove(from);
        songs.insert(to, song);
        let ids = songs.iter().map(|s| s.id.clone()).collect();
        self.edits.push_back(PlaylistEdit::Reorder { id: id.to_owned(), songs: ids });
    }

    /// The songs of a playlist there more than once: kept only where they first come, shown at once, then
    /// sent; how many went.
    pub(super) fn dedupe(&mut self, id: &str, t: &Strings) -> usize {
        let Some(Ok(LibPage::Playlist(playlist, songs))) = self.pages.get_mut(&View::Playlist(id.to_owned())) else { return 0 };
        let mut seen = HashSet::new();
        let before = songs.len();
        songs.retain(|s| seen.insert(s.id.clone()));
        let gone = before - songs.len();
        if gone > 0 {
            let ids = songs.iter().map(|s| s.id.clone()).collect();
            let text = if gone == 1 { t.music_pl_deduped_one.replace("{name}", &playlist.name) } else { t.music_pl_deduped.replace("{n}", &gone.to_string()).replace("{name}", &playlist.name) };
            self.told.push((true, text));
            self.edits.push_back(PlaylistEdit::Reorder { id: id.to_owned(), songs: ids });
            // Its count and length.
            self.pages.remove(&View::Playlists);
        }
        gone
    }

    /// The playlists' changes waiting (not to ask the server again meanwhile).
    pub(super) fn editing(&self) -> bool {
        self.editing || !self.edits.is_empty()
    }

    /// A change made: the pages it changed asked again, what to tell kept for the window.
    fn edited(&mut self, edit: PlaylistEdit, result: Result<Option<String>, Failure>, t: &Strings) {
        let id = match &edit {
            PlaylistEdit::Create { .. } => None,
            PlaylistEdit::Rename { id, .. } | PlaylistEdit::Add { id, .. } | PlaylistEdit::Remove { id, .. } | PlaylistEdit::Reorder { id, .. } | PlaylistEdit::Delete { id, .. } => Some(id.clone()),
        };
        match result {
            Err(e) => {
                let e = describe(&e, t);
                crate::log::error(&format!("music: playlist: {e}"));
                self.told.push((false, e));
                // What shows here may no longer be what the server has.
                self.pages.remove(&View::Playlists);
                if let Some(id) = id {
                    self.pages.remove(&View::Playlist(id));
                }
            }
            Ok(_) => {
                match &edit {
                    PlaylistEdit::Create { name, songs } => {
                        self.pages.remove(&View::Playlists);
                        let text = if songs.is_empty() { t.music_pl_created.replace("{name}", name) } else { added(t, songs.len(), name) };
                        self.told.push((true, text));
                    }
                    PlaylistEdit::Add { id, name, songs } => {
                        self.pages.remove(&View::Playlists);
                        self.pages.remove(&View::Playlist(id.clone()));
                        self.told.push((true, if songs.is_empty() { t.music_pl_already.replace("{name}", name) } else { added(t, songs.len(), name) }));
                    }
                    PlaylistEdit::Delete { name, .. } => self.told.push((true, t.music_pl_deleted.replace("{name}", name))),
                    // Its count and length.
                    PlaylistEdit::Remove { .. } => {
                        if let Some(Ok(LibPage::Playlists(_))) = self.pages.get(&View::Playlists)
                            && self.edits.is_empty()
                        {
                            self.pages.remove(&View::Playlists);
                        }
                    }
                    PlaylistEdit::Rename { .. } | PlaylistEdit::Reorder { .. } => {}
                }
            }
        }
    }

    pub(super) fn set_album_liked(&mut self, id: &str, on: bool) {
        let starred = on.then(|| chrono::Local::now().to_rfc3339());
        for page in self.pages.values_mut().flatten() {
            let albums: Vec<&mut Album> = match page {
                LibPage::Home(rows) => rows.iter_mut().flat_map(|(_, albums)| albums.iter_mut()).collect(),
                LibPage::Albums(albums, _) | LibPage::Artist(_, albums) | LibPage::Liked(_, albums) => albums.iter_mut().collect(),
                LibPage::Search(found, _) => found.albums.iter_mut().collect(),
                LibPage::Album(album, _) => vec![album],
                _ => continue,
            };
            for album in albums.into_iter().filter(|a| a.id == id) {
                album.starred = starred.clone();
            }
        }
        self.pages.remove(&View::Liked);
        self.pages.remove(&View::Albums(AlbumOrder::Starred));
    }
}

/// "3 songs added to « Road »".
fn added(t: &Strings, n: usize, name: &str) -> String {
    if n == 1 { t.music_pl_added_one.replace("{name}", name) } else { t.music_pl_added.replace("{n}", &n.to_string()).replace("{name}", name) }
}

/// The radio, the library, and the media keys: shared by the windows (the music goes on whichever is open).
#[derive(Default)]
pub struct MusicData {
    pub(super) player: Music,
    pub(super) lib: Library,
    pub(super) keys: Option<crate::media_keys::MediaKeys>,
}

fn fmt_secs(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// What played when Ronnie quit, to be taken up again at its next start (paused).
#[derive(serde::Serialize, serde::Deserialize)]
struct Resume {
    station: Station,
    current: Song,
    /// Seconds into it.
    at: u64,
    /// The songs that came next.
    queue: Vec<Song>,
    all_asked: bool,
}

fn resume_path() -> Option<std::path::PathBuf> {
    crate::config::config_dir().map(|d| d.join("music-resume.json"))
}

impl Music {
    /// What plays written down for the next start; nothing (the file removed) when nothing plays.
    pub(super) fn save_resume(&self) {
        let Some(path) = resume_path() else { return };
        let (Some(station), Some(current)) = (self.station.clone(), self.current.clone()) else {
            let _ = std::fs::remove_file(path);
            return;
        };
        let queue: Vec<Song> = self.next.iter().map(|(s, _)| s.clone()).chain(self.queue.iter().cloned()).take(500).collect();
        let resume = Resume { station, current, at: self.position().as_secs(), queue, all_asked: self.all_asked };
        if let Ok(json) = serde_json::to_string(&resume) {
            let _ = crate::claude::write_atomic(&path, &json);
        }
    }

    /// What played when Ronnie quit, shown again, paused where it was (played when asked).
    pub(super) fn take_up(&mut self, server: Option<Server>) {
        if self.station.is_some() || server.is_none() {
            return;
        }
        let Some(resume) = resume_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Resume>(&t).ok()) else { return };
        self.server = server;
        self.generation += 1;
        self.station = Some(resume.station);
        self.queue = resume.queue.into();
        self.all_asked = resume.all_asked;
        self.current = Some(resume.current);
        self.paused = true;
        self.parked = Some(Duration::from_secs(resume.at));
    }
}
