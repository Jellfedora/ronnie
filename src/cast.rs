//! The music sent to a Google Cast device (a Google Home, a Chromecast, a TV): found on the local
//! network by mDNS, then driven by the Cast protocol (JSON messages in a small protobuf frame, over
//! TLS on port 8009). The device plays the song's address on the music server itself; Ronnie only
//! tells it what to play, pause, seek, and hears how it goes.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::waker::Waker;

/// A Cast device found on the network.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub addr: SocketAddr,
}

/// The Cast devices answering on the local network within `wait`, by name.
pub fn discover(wait: Duration) -> Vec<Device> {
    let Ok(daemon) = mdns_sd::ServiceDaemon::new() else {
        return Vec::new();
    };
    let Ok(events) = daemon.browse("_googlecast._tcp.local.") else {
        let _ = daemon.shutdown();
        return Vec::new();
    };
    let mut found: Vec<Device> = Vec::new();
    let end = Instant::now() + wait;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        let Ok(event) = events.recv_timeout(left) else {
            break;
        };
        if let mdns_sd::ServiceEvent::ServiceResolved(info) = event {
            let Some(ip) = info.get_addresses_v4().into_iter().next() else {
                continue;
            };
            // Its name as set by its owner ("Salon"), else the instance's.
            let name = info
                .get_property_val_str("fn")
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    info.fullname
                        .split('.')
                        .next()
                        .unwrap_or_default()
                        .to_owned()
                });
            let device = Device {
                name,
                addr: SocketAddr::new(IpAddr::V4(ip), info.get_port()),
            };
            if !found.iter().any(|d| d.addr == device.addr) {
                found.push(device);
            }
        }
    }
    let _ = daemon.shutdown();
    found.sort_by_key(|d| d.name.to_lowercase());
    found
}

/// A song to play on the device.
#[derive(Clone, Debug)]
pub struct Media {
    pub url: String,
    pub content_type: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<String>,
    /// Where to start, in seconds.
    pub start: f64,
}

enum Cmd {
    Load(Box<Media>),
    Play,
    Pause,
    Seek(f64),
    Volume(f32),
}

/// How the device's playing goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Report {
    /// The device answers, the media app open.
    Ready,
    /// PLAYING, PAUSED, BUFFERING or IDLE (then why: FINISHED, ERROR, CANCELLED, INTERRUPTED); where it is.
    Status {
        state: String,
        idle_reason: Option<String>,
        time: f64,
    },
    /// Gone: the connection lost, or the app stopped on the device (by someone else).
    Closed(String),
}

/// A connection to a device, its media app open (closed when dropped).
pub struct Session {
    tx: Sender<Cmd>,
    rx: Receiver<Report>,
}

impl Session {
    pub fn start(device: Device, waker: Waker) -> Session {
        let (tx, commands) = channel();
        let (reports, rx) = channel();
        let addr = device.addr;
        let _ = std::thread::Builder::new()
            .name("cast".into())
            .spawn(move || {
                let why = match run(addr, &commands, &reports, &waker) {
                    Ok(()) => String::new(),
                    Err(e) => e,
                };
                let _ = reports.send(Report::Closed(why));
                waker.request_repaint();
            });
        Session { tx, rx }
    }

    pub fn load(&self, media: Media) {
        let _ = self.tx.send(Cmd::Load(Box::new(media)));
    }

    pub fn play(&self) {
        let _ = self.tx.send(Cmd::Play);
    }

    pub fn pause(&self) {
        let _ = self.tx.send(Cmd::Pause);
    }

    pub fn seek(&self, to: f64) {
        let _ = self.tx.send(Cmd::Seek(to));
    }

    /// The device's own volume, 0 to 1.
    pub fn volume(&self, level: f32) {
        let _ = self.tx.send(Cmd::Volume(level.clamp(0.0, 1.0)));
    }

    /// What it told since last asked.
    pub fn poll(&self) -> Vec<Report> {
        self.rx.try_iter().collect()
    }
}

const SENDER: &str = "sender-0";
const RECEIVER: &str = "receiver-0";
const CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
const HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const RECEIVER_NS: &str = "urn:x-cast:com.google.cast.receiver";
const MEDIA_NS: &str = "urn:x-cast:com.google.cast.media";
/// Google's Default Media Receiver: plays an address it is given.
const MEDIA_APP: &str = "CC1AD845";

/// The device's certificate is its own, signed by Google: not checked (on the local network, found
/// by mDNS), only the handshake's signatures are.
#[derive(Debug)]
struct AnyCertificate(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

fn connect(addr: SocketAddr) -> Result<Tls, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::IpAddress(addr.ip().into());
    let connection =
        rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    let tcp =
        TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_millis(100)))
        .map_err(|e| e.to_string())?;
    let _ = tcp.set_nodelay(true);
    Ok(rustls::StreamOwned::new(connection, tcp))
}

/// A protobuf varint.
fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// A CastMessage: protocol 0, from, to, namespace, a text payload.
fn encode(from: &str, to: &str, namespace: &str, payload: &str) -> Vec<u8> {
    let mut m = Vec::new();
    let text = |m: &mut Vec<u8>, field: u64, s: &str| {
        varint(m, field << 3 | 2);
        varint(m, s.len() as u64);
        m.extend_from_slice(s.as_bytes());
    };
    varint(&mut m, 1 << 3);
    varint(&mut m, 0);
    text(&mut m, 2, from);
    text(&mut m, 3, to);
    text(&mut m, 4, namespace);
    varint(&mut m, 5 << 3);
    varint(&mut m, 0);
    text(&mut m, 6, payload);
    let mut frame = (m.len() as u32).to_be_bytes().to_vec();
    frame.extend(m);
    frame
}

/// A CastMessage read: its source, namespace and text payload.
fn decode(mut m: &[u8]) -> Option<(String, String, String)> {
    let read_varint = |m: &mut &[u8]| -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let (&b, rest) = m.split_first()?;
            *m = rest;
            v |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return Some(v);
            }
        }
        None
    };
    let (mut source, mut namespace, mut payload) = (String::new(), String::new(), String::new());
    while !m.is_empty() {
        let key = read_varint(&mut m)?;
        match key & 7 {
            0 => {
                read_varint(&mut m)?;
            }
            2 => {
                let len = read_varint(&mut m)? as usize;
                if len > m.len() {
                    return None;
                }
                let (bytes, rest) = m.split_at(len);
                m = rest;
                let s = String::from_utf8_lossy(bytes).into_owned();
                match key >> 3 {
                    2 => source = s,
                    4 => namespace = s,
                    6 => payload = s,
                    _ => {}
                }
            }
            _ => return None,
        }
    }
    Some((source, namespace, payload))
}

struct Link {
    tls: Tls,
    pending: Vec<u8>,
    request: u64,
}

impl Link {
    fn send(&mut self, to: &str, namespace: &str, mut payload: Value) -> Result<(), String> {
        if let Some(o) = payload.as_object_mut()
            && o.get("type")
                .is_some_and(|t| t != "PING" && t != "PONG" && t != "CONNECT")
        {
            self.request += 1;
            o.insert("requestId".into(), json!(self.request));
        }
        self.tls
            .write_all(&encode(SENDER, to, namespace, &payload.to_string()))
            .map_err(|e| e.to_string())?;
        self.tls.flush().map_err(|e| e.to_string())
    }

    /// The messages arrived (none within the read's timeout).
    fn receive(&mut self) -> Result<Vec<(String, String, Value)>, String> {
        let mut chunk = [0u8; 16 * 1024];
        match self.tls.read(&mut chunk) {
            Ok(0) => return Err("connection closed".into()),
            Ok(n) => self.pending.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e.to_string()),
        }
        let mut out = Vec::new();
        while self.pending.len() >= 4 {
            let len = u32::from_be_bytes([
                self.pending[0],
                self.pending[1],
                self.pending[2],
                self.pending[3],
            ]) as usize;
            if len > 1 << 20 {
                return Err("message too big".into());
            }
            if self.pending.len() < 4 + len {
                break;
            }
            let frame: Vec<u8> = self.pending.drain(..4 + len).skip(4).collect();
            if let Some((source, namespace, payload)) = decode(&frame) {
                out.push((
                    source,
                    namespace,
                    serde_json::from_str(&payload).unwrap_or(Value::Null),
                ));
            }
        }
        Ok(out)
    }
}

fn media_payload(media: &Media, session: &str) -> Value {
    let mut metadata = json!({"metadataType": 3, "title": media.title, "artist": media.artist, "albumName": media.album});
    if let Some(cover) = &media.cover {
        metadata["images"] = json!([{"url": cover}]);
    }
    json!({
        "type": "LOAD",
        "sessionId": session,
        "media": {"contentId": media.url, "streamType": "BUFFERED", "contentType": media.content_type, "metadata": metadata},
        "autoplay": true,
        "currentTime": media.start,
    })
}

fn run(
    addr: SocketAddr,
    commands: &Receiver<Cmd>,
    reports: &Sender<Report>,
    waker: &Waker,
) -> Result<(), String> {
    let mut link = Link {
        tls: connect(addr)?,
        pending: Vec::new(),
        request: 0,
    };
    link.send(
        RECEIVER,
        CONNECTION,
        json!({"type": "CONNECT", "origin": {}}),
    )?;
    link.send(
        RECEIVER,
        RECEIVER_NS,
        json!({"type": "LAUNCH", "appId": MEDIA_APP}),
    )?;
    // The app's: where its messages go, its session; the song playing's.
    let mut app: Option<(String, String)> = None;
    let mut media_session: Option<i64> = None;
    let mut waiting: Vec<Cmd> = Vec::new();
    let mut last_ping = Instant::now();
    let started = Instant::now();
    loop {
        if app.is_none() && started.elapsed() > Duration::from_secs(20) {
            return Err("the device didn't open its media app".into());
        }
        // The user's commands: sent once the app is open (kept until then).
        loop {
            match commands.try_recv() {
                Ok(cmd) => waiting.push(cmd),
                Err(TryRecvError::Empty) => break,
                // Ronnie let go: the app closed on the device.
                Err(TryRecvError::Disconnected) => {
                    if let Some((_, session)) = &app {
                        let _ = link.send(
                            RECEIVER,
                            RECEIVER_NS,
                            json!({"type": "STOP", "sessionId": session}),
                        );
                    }
                    return Ok(());
                }
            }
        }
        if let Some((transport, session)) = app.clone() {
            for cmd in std::mem::take(&mut waiting) {
                match cmd {
                    Cmd::Load(media) => {
                        link.send(&transport, MEDIA_NS, media_payload(&media, &session))?
                    }
                    Cmd::Volume(level) => link.send(
                        RECEIVER,
                        RECEIVER_NS,
                        json!({"type": "SET_VOLUME", "volume": {"level": level}}),
                    )?,
                    other => {
                        let Some(id) = media_session else { continue };
                        let payload = match other {
                            Cmd::Play => json!({"type": "PLAY", "mediaSessionId": id}),
                            Cmd::Pause => json!({"type": "PAUSE", "mediaSessionId": id}),
                            Cmd::Seek(to) => {
                                json!({"type": "SEEK", "mediaSessionId": id, "currentTime": to})
                            }
                            Cmd::Load(_) | Cmd::Volume(_) => continue,
                        };
                        link.send(&transport, MEDIA_NS, payload)?;
                    }
                }
            }
        }
        if last_ping.elapsed() > Duration::from_secs(5) {
            last_ping = Instant::now();
            link.send(RECEIVER, HEARTBEAT, json!({"type": "PING"}))?;
        }
        let mut told = false;
        for (source, namespace, msg) in link.receive()? {
            let kind = msg["type"].as_str().unwrap_or_default();
            match (namespace.as_str(), kind) {
                (HEARTBEAT, "PING") => link.send(&source, HEARTBEAT, json!({"type": "PONG"}))?,
                (CONNECTION, "CLOSE") if app.as_ref().is_some_and(|(t, _)| *t == source) => {
                    return Err("the device closed the media app".into());
                }
                (RECEIVER_NS, "RECEIVER_STATUS") => {
                    let ours = msg["status"]["applications"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|a| a["appId"] == MEDIA_APP);
                    match (ours, &app) {
                        (Some(a), None) => {
                            let transport =
                                a["transportId"].as_str().unwrap_or_default().to_owned();
                            let session = a["sessionId"].as_str().unwrap_or_default().to_owned();
                            link.send(
                                &transport,
                                CONNECTION,
                                json!({"type": "CONNECT", "origin": {}}),
                            )?;
                            app = Some((transport, session));
                            let _ = reports.send(Report::Ready);
                            told = true;
                        }
                        // Another app took the device, or ours was stopped there.
                        (None, Some(_)) => {
                            return Err("the media app was stopped on the device".into());
                        }
                        _ => {}
                    }
                }
                (RECEIVER_NS, "LAUNCH_ERROR") => {
                    return Err(format!(
                        "the device refused: {}",
                        msg["reason"].as_str().unwrap_or("?")
                    ));
                }
                (MEDIA_NS, "MEDIA_STATUS") => {
                    if let Some(status) = msg["status"].as_array().and_then(|s| s.first()) {
                        if let Some(id) = status["mediaSessionId"].as_i64() {
                            media_session = Some(id);
                        }
                        let state = status["playerState"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned();
                        let idle_reason = status["idleReason"].as_str().map(str::to_owned);
                        let time = status["currentTime"].as_f64().unwrap_or(0.0);
                        let _ = reports.send(Report::Status {
                            state,
                            idle_reason,
                            time,
                        });
                        told = true;
                    }
                }
                (MEDIA_NS, "LOAD_FAILED" | "LOAD_CANCELLED" | "INVALID_REQUEST") => {
                    let _ = reports.send(Report::Status {
                        state: "IDLE".into(),
                        idle_reason: Some("ERROR".into()),
                        time: 0.0,
                    });
                    told = true;
                }
                _ => {}
            }
        }
        if told {
            waker.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_framed_and_read_back() {
        let frame = encode(SENDER, RECEIVER, HEARTBEAT, r#"{"type":"PING"}"#);
        let len = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
        assert_eq!(len, frame.len() - 4);
        let (source, namespace, payload) = decode(&frame[4..]).unwrap();
        assert_eq!(
            (source.as_str(), namespace.as_str(), payload.as_str()),
            (SENDER, HEARTBEAT, r#"{"type":"PING"}"#)
        );
    }

    #[test]
    fn a_long_payload_takes_a_longer_varint() {
        let long = "x".repeat(300);
        let frame = encode("a", "b", "c", &long);
        assert_eq!(decode(&frame[4..]).unwrap().2, long);
    }
}

#[cfg(test)]
mod live {
    /// On a network with a Cast device: `cargo test cast::live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn finds_the_devices() {
        let found = super::discover(std::time::Duration::from_secs(3));
        println!("{found:?}");
        assert!(!found.is_empty());
    }
}
