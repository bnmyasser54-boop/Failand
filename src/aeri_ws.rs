//! Native Rust client for Aeri's loopback Stream Deck WebSocket.
//!
//! The wire format in this file was checked against Aeri 0.5.2, commit
//! `fefcf5bfb673fc21d9ac8fe77799a9d099ecaa76` (`src/remote.rs`).  In particular,
//! there is deliberately no `Origin` header: Aeri rejects browser origins and
//! this client must not try to circumvent that protection.  Only loopback
//! `ws://` URLs are accepted; there is no TLS or network listener in Arwiland.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_AERI_URL: &str = "ws://127.0.0.1:26540";
pub const AERI_PROTOCOL_REVISION: &str = "fefcf5bfb673fc21d9ac8fe77799a9d099ecaa76";
pub const MAX_AERI_MESSAGE: usize = 4096;
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AeriQueueItem {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub cover_url: Option<String>,
    pub duration: Option<u32>,
}

/// The JSON snapshot sent by Aeri on connect and whenever its state changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AeriSnapshot {
    pub id: Option<String>,
    pub index: Option<usize>,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover_url: Option<String>,
    pub playing: bool,
    pub liked: bool,
    pub disliked: bool,
    pub repeat: String,
    pub shuffle: bool,
    pub volume: f32,
    pub position: u64,
    pub duration: u64,
    pub up_next: Vec<AeriQueueItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AeriConnectionState {
    Disconnected,
    Connecting,
    Connected,
}

impl AeriConnectionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disconnected => "offline",
            Self::Connecting => "connecting",
            Self::Connected => "connected",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AeriStatus {
    pub state: AeriConnectionState,
    pub snapshot: Option<AeriSnapshot>,
    pub error: String,
    pub reply: Option<String>,
    pub seq: u64,
    pub url: String,
}

impl Default for AeriStatus {
    fn default() -> Self {
        Self {
            state: AeriConnectionState::Disconnected,
            snapshot: None,
            error: String::new(),
            reply: None,
            seq: 0,
            url: DEFAULT_AERI_URL.to_string(),
        }
    }
}

/// Capabilities are explicit rather than inferred from a successful command.
/// Aeri's remote protocol does not have a capabilities message, so the profile
/// must identify the source revision the user has verified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AeriCapabilities {
    pub seek: bool,
    pub volume: bool,
    pub queue: bool,
    pub play_next: bool,
    pub local_downloads: bool,
}

impl AeriCapabilities {
    pub fn for_profile(profile: &str) -> Self {
        if profile == "aeri-0.5.2" {
            Self {
                seek: true,
                volume: true,
                queue: true,
                play_next: true,
                // Aeri has no remote command for searching or playing its local
                // downloads. Arwiland can read a user-selected index read-only,
                // but must not claim that such a file can be played by video id.
                local_downloads: false,
            }
        } else {
            // Safe fallback for an unknown/older installation. Basic transport
            // commands remain available; advanced queue actions are disabled.
            Self {
                seek: false,
                volume: false,
                queue: false,
                play_next: false,
                local_downloads: false,
            }
        }
    }

    pub fn reason(self, action: &str) -> &'static str {
        match action {
            "seek" if !self.seek => "Seek requires the verified Aeri 0.5.2 protocol profile.",
            "volume" if !self.volume => "Volume control requires the verified Aeri 0.5.2 protocol profile.",
            "enqueue" if !self.play_next => "Playing or queueing a video requires the verified Aeri 0.5.2 protocol profile.",
            "queue" if !self.queue => "Queue editing is disabled for this Aeri protocol profile.",
            "play_next" if !self.play_next => "Play next requires enqueue support in Aeri 0.5.2.",
            "offline" => "Aeri exposes no remote local-download search/play command.",
            _ => "This action is not supported by the installed Aeri protocol.",
        }
    }
}

pub fn valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn command_value(value: Value) -> Result<String, String> {
    let text = serde_json::to_string(&value).map_err(|e| e.to_string())?;
    if text.len() > MAX_AERI_MESSAGE {
        return Err("Aeri command is too large".to_string());
    }
    Ok(text)
}

pub fn command_toggle() -> String {
    json!({"cmd": "toggle"}).to_string()
}
pub fn command_next() -> String {
    json!({"cmd": "next"}).to_string()
}
pub fn command_prev() -> String {
    json!({"cmd": "prev"}).to_string()
}
pub fn command_volume_up() -> String {
    json!({"cmd": "volume_up"}).to_string()
}
pub fn command_volume_down() -> String {
    json!({"cmd": "volume_down"}).to_string()
}
pub fn command_shuffle() -> String {
    json!({"cmd": "shuffle"}).to_string()
}
pub fn command_like(value: Option<bool>) -> String {
    let mut v = json!({"cmd": "like"});
    if let Some(value) = value {
        v["value"] = Value::Bool(value);
    }
    v.to_string()
}
pub fn command_dislike(value: Option<bool>) -> String {
    let mut v = json!({"cmd": "dislike"});
    if let Some(value) = value {
        v["value"] = Value::Bool(value);
    }
    v.to_string()
}
pub fn command_repeat(value: Option<&str>) -> Result<String, String> {
    let mut v = json!({"cmd": "repeat"});
    if let Some(value) = value {
        if !matches!(value, "off" | "all" | "one") {
            return Err("repeat must be off, all, or one".to_string());
        }
        v["value"] = Value::String(value.to_string());
    }
    Ok(v.to_string())
}
pub fn command_set_volume(value: f32) -> Result<String, String> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err("Aeri volume must be between 0.0 and 1.0".to_string());
    }
    Ok(json!({"cmd": "set_volume", "value": value}).to_string())
}
pub fn command_seek(seconds: f64) -> Result<String, String> {
    if !seconds.is_finite() || seconds < 0.0 || seconds > 86_400.0 {
        return Err("invalid seek position".to_string());
    }
    Ok(json!({"cmd": "seek", "value": seconds}).to_string())
}
pub fn command_enqueue(id: &str, next: bool) -> Result<String, String> {
    if !valid_video_id(id) {
        return Err("Aeri expects an 11-character YouTube video id".to_string());
    }
    Ok(json!({"cmd": "enqueue", "value": id, "next": next}).to_string())
}
pub fn command_jump(index: usize, id: Option<&str>) -> String {
    let mut v = json!({"cmd": "jump", "value": index});
    if let Some(id) = id {
        v["id"] = Value::String(id.to_string());
    }
    v.to_string()
}
pub fn command_remove(index: usize, id: Option<&str>) -> String {
    let mut v = json!({"cmd": "remove", "value": index});
    if let Some(id) = id {
        v["id"] = Value::String(id.to_string());
    }
    v.to_string()
}
pub fn command_move(from: usize, to: usize, id: Option<&str>) -> String {
    let mut v = json!({"cmd": "move", "value": from, "to": to});
    if let Some(id) = id {
        v["id"] = Value::String(id.to_string());
    }
    v.to_string()
}

#[derive(Debug)]
enum Outbound {
    Raw(String),
    PlayNow(String),
}

struct PendingPlay {
    id: String,
    deadline: Instant,
}

/// Thread-safe handle used by the UI thread. Network and frame I/O never run on
/// that thread.
pub struct AeriClient {
    status: Arc<Mutex<AeriStatus>>,
    outbound: Sender<Outbound>,
    wake: Arc<(Mutex<u64>, Condvar)>,
    stop: Arc<AtomicBool>,
}

impl AeriClient {
    pub fn new(url: String) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let status = Arc::new(Mutex::new(AeriStatus {
            url: if url.is_empty() { DEFAULT_AERI_URL.to_string() } else { url },
            ..AeriStatus::default()
        }));
        let wake = Arc::new((Mutex::new(0u64), Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_status = Arc::clone(&status);
        let thread_wake = Arc::clone(&wake);
        let thread_stop = Arc::clone(&stop);
        thread::spawn(move || client_loop(rx, thread_status, thread_wake, thread_stop));
        Self {
            status,
            outbound: tx,
            wake,
            stop,
        }
    }

    pub fn status(&self) -> AeriStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn seq(&self) -> u64 {
        self.status.lock().map(|s| s.seq).unwrap_or(0)
    }

    pub fn set_url(&self, url: String) {
        if let Ok(mut status) = self.status.lock() {
            status.url = if url.is_empty() {
                DEFAULT_AERI_URL.to_string()
            } else {
                url
            };
            status.error.clear();
            status.seq = status.seq.wrapping_add(1);
        }
        self.wake();
    }

    pub fn reconnect(&self) {
        self.wake();
    }

    fn wake(&self) {
        if let Ok(mut generation) = self.wake.0.lock() {
            *generation = generation.wrapping_add(1);
            self.wake.1.notify_all();
        }
    }

    fn send(&self, outbound: Outbound) -> Result<(), String> {
        let state = self.status().state;
        if state != AeriConnectionState::Connected {
            return Err(match state {
                AeriConnectionState::Connecting => {
                    "Aeri is connecting; try again in a moment.".to_string()
                }
                _ => "Aeri is offline. Start Aeri and enable Settings → Connections → Stream Deck."
                    .to_string(),
            });
        }
        self.outbound
            .send(outbound)
            .map_err(|_| "Aeri connection worker stopped".to_string())
    }

    pub fn send_raw(&self, text: String) -> Result<(), String> {
        self.send(Outbound::Raw(text))
    }

    pub fn play_now(&self, id: &str) -> Result<(), String> {
        if !valid_video_id(id) {
            return Err("Aeri expects an 11-character YouTube video id".to_string());
        }
        self.send(Outbound::PlayNow(id.to_string()))
    }

    pub fn play_next(&self, id: &str) -> Result<(), String> {
        self.send_raw(command_enqueue(id, true)?)
    }

    pub fn add_to_queue(&self, id: &str) -> Result<(), String> {
        self.send_raw(command_enqueue(id, false)?)
    }

    pub fn toggle(&self) -> Result<(), String> {
        self.send_raw(command_toggle())
    }

    pub fn next(&self) -> Result<(), String> {
        self.send_raw(command_next())
    }

    pub fn previous(&self) -> Result<(), String> {
        self.send_raw(command_prev())
    }

    pub fn seek(&self, seconds: f64) -> Result<(), String> {
        self.send_raw(command_seek(seconds)?)
    }

    pub fn set_volume(&self, volume: f32) -> Result<(), String> {
        self.send_raw(command_set_volume(volume)?)
    }

    pub fn jump(&self, index: usize, id: &str) -> Result<(), String> {
        self.send_raw(command_jump(index, Some(id)))
    }

    pub fn remove(&self, index: usize, id: &str) -> Result<(), String> {
        self.send_raw(command_remove(index, Some(id)))
    }

    pub fn move_queue_item(&self, from: usize, to: usize, id: &str) -> Result<(), String> {
        self.send_raw(command_move(from, to, Some(id)))
    }
}

impl Drop for AeriClient {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.wake();
        // Closing a clone of the socket is handled by the worker's read timeout;
        // no UI-thread blocking or join is needed during application shutdown.
    }
}

fn update_status(status: &Arc<Mutex<AeriStatus>>, f: impl FnOnce(&mut AeriStatus)) {
    if let Ok(mut status) = status.lock() {
        f(&mut status);
        status.seq = status.seq.wrapping_add(1);
    }
}

fn client_loop(
    rx: Receiver<Outbound>,
    status: Arc<Mutex<AeriStatus>>,
    wake: Arc<(Mutex<u64>, Condvar)>,
    stop: Arc<AtomicBool>,
) {
    let mut backoff = Duration::from_secs(1);
    let mut last_generation = 0u64;
    while !stop.load(Ordering::Acquire) {
        let url = status
            .lock()
            .map(|s| s.url.clone())
            .unwrap_or_else(|_| DEFAULT_AERI_URL.to_string());
        update_status(&status, |s| {
            s.state = AeriConnectionState::Connecting;
            s.error.clear();
        });

        match WsConnection::connect(&url) {
            Ok(mut connection) => {
                update_status(&status, |s| {
                    s.state = AeriConnectionState::Connected;
                    s.error.clear();
                });
                backoff = Duration::from_secs(1);
                let mut pending_play: Option<PendingPlay> = None;
                if let Err(error) = connection_loop(
                    &mut connection,
                    &rx,
                    &status,
                    &stop,
                    &mut pending_play,
                ) {
                    update_status(&status, |s| {
                        s.state = AeriConnectionState::Disconnected;
                        s.error = error;
                    });
                } else {
                    update_status(&status, |s| {
                        s.state = AeriConnectionState::Disconnected;
                    });
                }
            }
            Err(error) => {
                update_status(&status, |s| {
                    s.state = AeriConnectionState::Disconnected;
                    s.error = error;
                });
            }
        }

        if stop.load(Ordering::Acquire) {
            break;
        }
        let generation = {
            let (lock, _) = &*wake;
            lock.lock().map(|g| *g).unwrap_or(0)
        };
        if generation == last_generation {
            let (lock, cvar) = &*wake;
            if let Ok(guard) = lock.lock() {
                let _ = cvar
                    .wait_timeout(guard, backoff)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
        last_generation = generation;
        backoff = (backoff * 2).min(Duration::from_secs(30));
    }
}

fn connection_loop(
    connection: &mut WsConnection,
    rx: &Receiver<Outbound>,
    status: &Arc<Mutex<AeriStatus>>,
    stop: &AtomicBool,
    pending_play: &mut Option<PendingPlay>,
) -> Result<(), String> {
    loop {
        if stop.load(Ordering::Acquire) {
            let _ = connection.stream.shutdown(Shutdown::Both);
            return Ok(());
        }
        loop {
            match rx.try_recv() {
                Ok(Outbound::Raw(text)) => connection.send_text(&text)?,
                Ok(Outbound::PlayNow(id)) => {
                    connection.send_text(&command_enqueue(&id, true)?)?;
                    *pending_play = Some(PendingPlay {
                        id,
                        deadline: Instant::now() + Duration::from_secs(6),
                    });
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }

        if let Some(pending) = pending_play.as_ref() {
            if Instant::now() >= pending.deadline {
                update_status(status, |s| {
                    s.error = "Aeri did not confirm the song in its queue; use Play next or try again."
                        .to_string();
                });
                *pending_play = None;
            }
        }

        match connection.read_text() {
            Ok(Some(text)) => handle_message(&text, connection, status, pending_play)?,
            Ok(None) => {}
            Err(error) => return Err(error),
        }
    }
}

fn handle_message(
    text: &str,
    connection: &mut WsConnection,
    status: &Arc<Mutex<AeriStatus>>,
    pending_play: &mut Option<PendingPlay>,
) -> Result<(), String> {
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(_) => return Ok(()), // Aeri may add non-JSON diagnostics in the future.
    };
    if value.get("event").is_some() {
        update_status(status, |s| s.reply = Some(text.to_string()));
        return Ok(());
    }
    // Do not mistake an arbitrary JSON object for a player snapshot.
    if value.get("title").is_none() || value.get("up_next").is_none() {
        return Ok(());
    }
    let snapshot: AeriSnapshot = match serde_json::from_value(value) {
        Ok(snapshot) => snapshot,
        Err(error) => {
            update_status(status, |s| s.error = format!("Invalid Aeri snapshot: {error}"));
            return Ok(());
        }
    };
    update_status(status, |s| {
        s.snapshot = Some(snapshot.clone());
        s.state = AeriConnectionState::Connected;
    });

    if let Some(pending) = pending_play.take() {
        if snapshot.id.as_deref() == Some(pending.id.as_str()) {
            return Ok(());
        }
        if let Some(item) = snapshot
            .up_next
            .iter()
            .find(|item| item.id == pending.id)
        {
            // `jump` is guarded by both index and id, so a queue change cannot
            // accidentally start a different song.
            connection.send_text(&command_jump(item.index, Some(&item.id)))?;
        } else {
            // Keep waiting for the enqueue snapshot; the deadline in the
            // connection loop prevents an indefinite wait.
            *pending_play = Some(pending);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Minimal RFC 6455 client. Aeri only needs text, ping/pong and close frames.
// ---------------------------------------------------------------------------

struct WsConnection {
    stream: TcpStream,
    buffer: Vec<u8>,
    fragmented: bool,
    fragments: Vec<u8>,
}

struct ParsedFrame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
    total: usize,
}

impl WsConnection {
    fn connect(url: &str) -> Result<Self, String> {
        let (host, port, path) = parse_loopback_ws_url(url)?;
        let connect_host = if host == "localhost" { "127.0.0.1" } else { host };
        let address = format!("{connect_host}:{port}");
        let mut addresses = address
            .to_socket_addrs()
            .map_err(|e| format!("Cannot resolve Aeri loopback address: {e}"))?;
        let socket_addr = addresses
            .next()
            .ok_or_else(|| "Aeri loopback address did not resolve".to_string())?;
        let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_secs(3))
            .map_err(|e| format!("Cannot connect to Aeri at {DEFAULT_AERI_URL}: {e}"))?;
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;

        let mut nonce = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut nonce);
        let key = BASE64.encode(nonce);
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {connect_host}:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        // No Origin header is intentional. Do not add one to work around Aeri.
        stream
            .write_all(request.as_bytes())
            .map_err(|e| format!("Aeri WebSocket handshake failed: {e}"))?;
        stream
            .flush()
            .map_err(|e| format!("Aeri WebSocket handshake failed: {e}"))?;

        let mut response = Vec::with_capacity(1024);
        let header_end = loop {
            if let Some(pos) = find_bytes(&response, b"\r\n\r\n") {
                break pos + 4;
            }
            if response.len() > 8192 {
                return Err("Aeri returned an oversized WebSocket handshake".to_string());
            }
            let mut chunk = [0u8; 1024];
            let n = stream
                .read(&mut chunk)
                .map_err(|e| format!("Aeri WebSocket handshake failed: {e}"))?;
            if n == 0 {
                return Err("Aeri closed the WebSocket handshake".to_string());
            }
            response.extend_from_slice(&chunk[..n]);
        };
        let header = String::from_utf8_lossy(&response[..header_end]);
        let status_line = header.lines().next().unwrap_or("");
        if !status_line.contains(" 101 ") && !status_line.ends_with(" 101") {
            return Err(format!("Aeri refused the WebSocket connection: {status_line}"));
        }
        let expected = websocket_accept(&key);
        let actual = header_value(&header, "sec-websocket-accept").unwrap_or("");
        if !actual.eq_ignore_ascii_case(&expected) {
            return Err("Aeri returned an invalid WebSocket accept key".to_string());
        }
        stream
            .set_read_timeout(Some(Duration::from_millis(200)))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stream,
            buffer: response[header_end..].to_vec(),
            fragmented: false,
            fragments: Vec::new(),
        })
    }

    fn send_text(&mut self, text: &str) -> Result<(), String> {
        if text.len() > MAX_AERI_MESSAGE {
            return Err("Aeri message exceeds 4096 bytes".to_string());
        }
        self.send_frame(0x1, text.as_bytes())
    }

    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), String> {
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(0x80 | opcode);
        let mask_bit = 0x80u8;
        match payload.len() {
            len @ 0..=125 => frame.push(mask_bit | len as u8),
            len @ 126..=65535 => {
                frame.push(mask_bit | 126);
                frame.extend_from_slice(&(len as u16).to_be_bytes());
            }
            len => {
                frame.push(mask_bit | 127);
                frame.extend_from_slice(&(len as u64).to_be_bytes());
            }
        }
        let mut mask = [0u8; 4];
        rand::thread_rng().fill_bytes(&mut mask);
        frame.extend_from_slice(&mask);
        frame.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream
            .write_all(&frame)
            .map_err(|e| format!("Could not send Aeri command: {e}"))
    }

    fn fill(&mut self) -> Result<bool, String> {
        let mut chunk = [0u8; 4096];
        match self.stream.read(&mut chunk) {
            Ok(0) => Err("Aeri closed the WebSocket connection".to_string()),
            Ok(n) => {
                self.buffer.extend_from_slice(&chunk[..n]);
                if self.buffer.len() > MAX_AERI_MESSAGE * 4 + 1024 {
                    return Err("Aeri sent an oversized WebSocket buffer".to_string());
                }
                Ok(true)
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                Ok(false)
            }
            Err(error) => Err(format!("Aeri WebSocket read failed: {error}")),
        }
    }

    fn read_frame(&mut self) -> Result<Option<ParsedFrame>, String> {
        loop {
            if let Some(frame) = parse_frame(&self.buffer)? {
                self.buffer.drain(..frame.total);
                return Ok(Some(frame));
            }
            if !self.fill()? {
                return Ok(None);
            }
        }
    }

    fn read_text(&mut self) -> Result<Option<String>, String> {
        loop {
            let frame = match self.read_frame()? {
                Some(frame) => frame,
                None => return Ok(None),
            };
            match frame.opcode {
                0x8 => return Err("Aeri closed the WebSocket connection".to_string()),
                0x9 => self.send_frame(0xA, &frame.payload)?,
                0xA => {}
                0x1 => {
                    if frame.fin {
                        return String::from_utf8(frame.payload)
                            .map(Some)
                            .map_err(|_| "Aeri sent non-UTF-8 text".to_string());
                    }
                    self.fragmented = true;
                    self.fragments = frame.payload;
                }
                0x0 if self.fragmented => {
                    self.fragments.extend_from_slice(&frame.payload);
                    if self.fragments.len() > MAX_AERI_MESSAGE {
                        return Err("Aeri fragmented message exceeds 4096 bytes".to_string());
                    }
                    if frame.fin {
                        self.fragmented = false;
                        let bytes = std::mem::take(&mut self.fragments);
                        return String::from_utf8(bytes)
                            .map(Some)
                            .map_err(|_| "Aeri sent non-UTF-8 text".to_string());
                    }
                }
                0x0 => return Err("Aeri sent an unexpected continuation frame".to_string()),
                _ => {
                    // Binary messages are not part of Aeri's protocol. Ignore
                    // them rather than interpreting them as player state.
                }
            }
        }
    }
}

fn parse_loopback_ws_url(url: &str) -> Result<(&str, u16, &str), String> {
    let rest = url
        .strip_prefix("ws://")
        .ok_or_else(|| "Aeri URL must use ws:// (TLS is not used locally)".to_string())?;
    let (authority, path) = rest.split_once('/').map_or((rest, "/"), |(a, p)| (a, p));
    let path = if path.is_empty() { "/" } else { path };
    if authority.is_empty() || authority.contains('@') || path.contains("..") {
        return Err("Invalid Aeri WebSocket URL".to_string());
    }
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, rest) = bracketed
            .split_once(']')
            .ok_or_else(|| "Invalid IPv6 Aeri URL".to_string())?;
        let port = rest
            .strip_prefix(':')
            .unwrap_or("26540")
            .parse::<u16>()
            .map_err(|_| "Invalid Aeri port".to_string())?;
        (host, port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        (
            host,
            port.parse::<u16>()
                .map_err(|_| "Invalid Aeri port".to_string())?,
        )
    } else {
        (authority, 26540)
    };
    if !matches!(host, "127.0.0.1" | "localhost" | "::1") {
        return Err("Aeri connections are restricted to the local computer".to_string());
    }
    Ok((host, port, path))
}

fn websocket_accept(key: &str) -> String {
    let mut hash = Sha1::new();
    hash.update(key.as_bytes());
    hash.update(WS_GUID.as_bytes());
    BASE64.encode(hash.finalize())
}

fn header_value<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim().eq_ignore_ascii_case(name) {
            Some(value.trim())
        } else {
            None
        }
    })
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn parse_frame(buffer: &[u8]) -> Result<Option<ParsedFrame>, String> {
    if buffer.len() < 2 {
        return Ok(None);
    }
    let fin = buffer[0] & 0x80 != 0;
    let opcode = buffer[0] & 0x0f;
    let masked = buffer[1] & 0x80 != 0;
    let mut cursor = 2usize;
    let mut length = (buffer[1] & 0x7f) as u64;
    if length == 126 {
        if buffer.len() < 4 {
            return Ok(None);
        }
        length = u16::from_be_bytes([buffer[2], buffer[3]]) as u64;
        cursor = 4;
    } else if length == 127 {
        if buffer.len() < 10 {
            return Ok(None);
        }
        length = u64::from_be_bytes([
            buffer[2], buffer[3], buffer[4], buffer[5], buffer[6], buffer[7], buffer[8],
            buffer[9],
        ]);
        cursor = 10;
    }
    if opcode >= 0x8 && (length > 125 || !fin) {
        return Err("Aeri sent an invalid control frame".to_string());
    }
    if opcode < 0x8 && length > MAX_AERI_MESSAGE as u64 {
        return Err("Aeri frame exceeds 4096 bytes".to_string());
    }
    let mask = if masked {
        if buffer.len() < cursor + 4 {
            return Ok(None);
        }
        let mask = [buffer[cursor], buffer[cursor + 1], buffer[cursor + 2], buffer[cursor + 3]];
        cursor += 4;
        Some(mask)
    } else {
        None
    };
    let payload_len = usize::try_from(length).map_err(|_| "Aeri frame is too large".to_string())?;
    let total = cursor
        .checked_add(payload_len)
        .ok_or_else(|| "Aeri frame length overflow".to_string())?;
    if buffer.len() < total {
        return Ok(None);
    }
    let mut payload = buffer[cursor..total].to_vec();
    if let Some(mask) = mask {
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[i % 4];
        }
    }
    Ok(Some(ParsedFrame {
        fin,
        opcode,
        payload,
        total,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_profiles_disable_advanced_commands() {
        let unknown = AeriCapabilities::for_profile("aeri-unverified");
        assert!(!unknown.seek);
        assert!(!unknown.volume);
        assert!(!unknown.queue);
        assert!(!unknown.play_next);
        let verified = AeriCapabilities::for_profile("aeri-0.5.2");
        assert!(verified.seek && verified.volume && verified.queue && verified.play_next);
    }

    #[test]
    fn protocol_commands_match_aeri_wire_names() {
        fn assert_json(actual: String, expected: Value) {
            let actual: Value = serde_json::from_str(&actual).unwrap();
            assert_eq!(actual, expected);
        }

        assert_json(command_toggle(), json!({"cmd": "toggle"}));
        assert_json(
            command_enqueue("dQw4w9WgXcQ", true).unwrap(),
            json!({"cmd": "enqueue", "value": "dQw4w9WgXcQ", "next": true}),
        );
        assert!(command_enqueue("bad", false).is_err());
        assert_json(
            command_move(4, 2, Some("dQw4w9WgXcQ")),
            json!({"cmd": "move", "value": 4, "to": 2, "id": "dQw4w9WgXcQ"}),
        );
        assert!(command_repeat(Some("two")).is_err());
        assert!(command_set_volume(-0.1).is_err());
    }

    #[test]
    fn snapshot_uses_actual_aeri_fields() {
        let json = r#"{
            "id":"dQw4w9WgXcQ","index":2,"title":"Song","artist":"Artist",
            "album":null,"cover_url":null,"playing":true,"liked":false,
            "disliked":false,"repeat":"off","shuffle":false,"volume":0.5,
            "position":12,"duration":213,
            "up_next":[{"index":3,"id":"abcdefghijk","title":"Next","artist":"B","cover_url":null,"duration":null}]
        }"#;
        let snapshot: AeriSnapshot = serde_json::from_str(json).unwrap();
        assert_eq!(snapshot.position, 12);
        assert_eq!(snapshot.up_next[0].index, 3);
        assert_eq!(snapshot.repeat, "off");
    }

    #[test]
    fn websocket_accept_is_rfc6455_example() {
        assert_eq!(
            websocket_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn parses_masked_and_extended_frames() {
        let payload = b"hello";
        let mask = [1u8, 2, 3, 4];
        let mut bytes = vec![0x81, 0x80 | payload.len() as u8];
        bytes.extend_from_slice(&mask);
        bytes.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        let frame = parse_frame(&bytes).unwrap().unwrap();
        assert_eq!(frame.payload, payload);
        assert_eq!(frame.total, bytes.len());

        let mut extended = vec![0x81, 126, 0, 126];
        extended.extend_from_slice(&vec![b'x'; 126]);
        assert!(parse_frame(&extended).unwrap().is_some());
    }

    #[test]
    fn only_loopback_plain_websocket_is_accepted() {
        assert!(parse_loopback_ws_url(DEFAULT_AERI_URL).is_ok());
        assert!(parse_loopback_ws_url("ws://192.168.1.2:26540").is_err());
        assert!(parse_loopback_ws_url("wss://127.0.0.1:26540").is_err());
    }
}
