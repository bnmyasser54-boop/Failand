//! Command-palette search data and background providers.
//!
//! Web search intentionally opens real search URLs instead of inventing a
//! suggestion service. YouTube results come only from the official YouTube Data
//! API; the API is not YouTube Music and its channel name is labelled as such.

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const SEARCH_DEBOUNCE: Duration = Duration::from_millis(280);
pub const MAX_SEARCH_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_OFFLINE_INDEX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WebLink {
    pub title: String,
    pub url: String,
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MusicResult {
    pub id: String,
    pub title: String,
    /// YouTube Data API calls this `channelTitle`; it is not a verified artist.
    pub artist: String,
    pub artist_is_channel: bool,
    pub thumbnail_url: Option<String>,
    pub duration: Option<u32>,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OfflineResult {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub path: String,
    pub duration: Option<u32>,
    pub thumbnail_url: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PaletteResults {
    pub generation: u64,
    pub query: String,
    pub loading: bool,
    pub web: Vec<WebLink>,
    pub music: Vec<MusicResult>,
    pub offline: Vec<OfflineResult>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub seq: u64,
}

impl Default for PaletteResults {
    fn default() -> Self {
        Self {
            generation: 0,
            query: String::new(),
            loading: false,
            web: Vec::new(),
            music: Vec::new(),
            offline: Vec::new(),
            error: None,
            notice: None,
            seq: 0,
        }
    }
}

pub struct PaletteSearchManager {
    shared: Arc<Mutex<PaletteResults>>,
    generation: Arc<AtomicU64>,
}

impl PaletteSearchManager {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Mutex::new(PaletteResults::default())),
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn seq(&self) -> u64 {
        self.shared.lock().map(|r| r.seq).unwrap_or(0)
    }

    pub fn snapshot(&self) -> PaletteResults {
        self.shared
            .lock()
            .map(|r| r.clone())
            .unwrap_or_default()
    }

    pub fn cancel(&self) -> u64 {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut results) = self.shared.lock() {
            results.generation = generation;
            results.loading = false;
            results.seq = results.seq.wrapping_add(1);
        }
        generation
    }

    /// Starts a new generation. Older workers may finish their HTTP request,
    /// but their results are discarded before they can reach the UI.
    pub fn request(
        &self,
        query: String,
        youtube_api_key: Option<String>,
        offline_index: Option<PathBuf>,
        youtube_enabled: bool,
    ) -> u64 {
        let query = query.trim().to_string();
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut results) = self.shared.lock() {
            results.generation = generation;
            results.query = query.clone();
            results.loading = !query.is_empty();
            results.web.clear();
            results.music.clear();
            results.offline.clear();
            results.error = None;
            results.notice = None;
            results.seq = results.seq.wrapping_add(1);
        }
        if query.is_empty() {
            return generation;
        }

        let shared = Arc::clone(&self.shared);
        let current_generation = Arc::clone(&self.generation);
        thread::spawn(move || {
            let mut web = web_links_for_query(&query);
            let mut music = Vec::new();
            let mut offline = Vec::new();
            let mut error = None;
            let mut notice = None;

            // Local index reading is read-only and never modifies Aeri files.
            if let Some(path) = offline_index {
                match read_offline_index(&path, &query) {
                    Ok(items) => offline = items,
                    Err(message) => notice = Some(message),
                }
            } else {
                notice = Some(
                    "Offline: choose Aeri's downloads.json in Settings for read-only results."
                        .to_string(),
                );
            }

            match youtube_api_key {
                Some(key) if youtube_enabled && !key.trim().is_empty() => {
                    match search_youtube(&query, key.trim()) {
                        Ok(items) => music = items,
                        Err(message) => error = Some(message),
                    }
                }
                _ if !youtube_enabled => {
                    notice = Some(
                        "YouTube Data API search is disabled in Settings; web search is still available."
                            .to_string(),
                    );
                }
                _ => {
                    notice = Some(
                        "YouTube search is unavailable: set ARWILAND_YOUTUBE_API_KEY in the user environment. No results were fabricated."
                            .to_string(),
                    );
                }
            }

            // A URL typed by the user is a real destination, not a suggestion.
            if query.starts_with("https://") || query.starts_with("http://") {
                web.insert(
                    0,
                    WebLink {
                        title: "Open the entered web address".to_string(),
                        url: query.clone(),
                        source: "Web".to_string(),
                    },
                );
            }

            if current_generation.load(Ordering::Acquire) != generation {
                return;
            }
            if let Ok(mut results) = shared.lock() {
                if results.generation != generation
                    || current_generation.load(Ordering::Acquire) != generation
                {
                    return;
                }
                results.loading = false;
                results.web = std::mem::take(&mut web);
                results.music = music;
                results.offline = offline;
                results.error = error;
                results.notice = notice;
                results.seq = results.seq.wrapping_add(1);
            }
        });
        generation
    }
}

impl Default for PaletteSearchManager {
    fn default() -> Self {
        Self::new()
    }
}

pub fn web_links_for_query(query: &str) -> Vec<WebLink> {
    let encoded = percent_encode(query);
    vec![
        WebLink {
            title: format!("Search Google for “{query}”"),
            url: format!("https://www.google.com/search?q={encoded}"),
            source: "Web · Google".to_string(),
        },
        WebLink {
            title: format!("Search YouTube for “{query}”"),
            url: format!("https://www.youtube.com/results?search_query={encoded}"),
            source: "Web · YouTube".to_string(),
        },
        WebLink {
            title: format!("Search GitHub for “{query}”"),
            url: format!("https://github.com/search?q={encoded}&type=repositories"),
            source: "Web · GitHub".to_string(),
        },
    ]
}

pub fn youtube_api_key_from_env() -> Option<String> {
    std::env::var("ARWILAND_YOUTUBE_API_KEY")
        .ok()
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
}

fn search_youtube(query: &str, api_key: &str) -> Result<Vec<MusicResult>, String> {
    let search_url = format!(
        "https://www.googleapis.com/youtube/v3/search?part=snippet&type=video&maxResults=8&q={}&key={}",
        percent_encode(query),
        percent_encode(api_key)
    );
    let search_bytes = http_get(&search_url)?;
    let search: YouTubeSearchResponse = serde_json::from_slice(&search_bytes)
        .map_err(|e| format!("Could not read YouTube search response: {e}"))?;
    if let Some(error) = search.error {
        return Err(youtube_error(&error));
    }
    let items = search.items.unwrap_or_default();
    let ids: Vec<String> = items
        .iter()
        .filter_map(|item| item.id.as_ref()?.video_id.clone())
        .filter(|id| id.len() == 11)
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    // search.list does not include contentDetails.duration. Make the second,
    // official videos.list request instead of guessing a duration.
    let videos_url = format!(
        "https://www.googleapis.com/youtube/v3/videos?part=snippet,contentDetails&id={}&key={}",
        ids.iter()
            .map(|id| percent_encode(id))
            .collect::<Vec<_>>()
            .join(","),
        percent_encode(api_key)
    );
    let video_bytes = http_get(&videos_url)?;
    let videos: YouTubeVideoResponse = serde_json::from_slice(&video_bytes)
        .map_err(|e| format!("Could not read YouTube video response: {e}"))?;
    if let Some(error) = videos.error {
        return Err(youtube_error(&error));
    }
    let details: HashMap<String, YouTubeVideo> = videos
        .items
        .unwrap_or_default()
        .into_iter()
        .filter_map(|video| video.id.clone().map(|id| (id, video)))
        .collect();

    let mut results = Vec::new();
    for item in items {
        let Some(id) = item.id.and_then(|id| id.video_id) else {
            continue;
        };
        let snippet = item.snippet.or_else(|| details.get(&id).and_then(|v| v.snippet.clone()));
        let Some(snippet) = snippet else { continue };
        let detail = details.get(&id);
        let duration = detail
            .and_then(|v| v.content_details.as_ref())
            .and_then(|details| details.duration.as_deref())
            .and_then(parse_iso8601_duration);
        let thumbnail_url = snippet
            .thumbnails
            .as_ref()
            .and_then(best_thumbnail);
        results.push(MusicResult {
            url: format!("https://www.youtube.com/watch?v={id}"),
            id,
            title: snippet.title.unwrap_or_else(|| "Untitled video".to_string()),
            artist: snippet.channel_title.unwrap_or_default(),
            artist_is_channel: true,
            thumbnail_url,
            duration,
        });
    }
    Ok(results)
}

fn youtube_error(error: &YouTubeError) -> String {
    let reason = error
        .errors
        .as_ref()
        .and_then(|errors| errors.first())
        .and_then(|error| error.reason.as_deref())
        .unwrap_or("YouTube API error");
    format!("{reason}: {}", error.message.clone().unwrap_or_default())
}

fn best_thumbnail(thumbnails: &HashMap<String, YouTubeThumbnail>) -> Option<String> {
    ["high", "medium", "standard", "default"]
        .iter()
        .find_map(|name| thumbnails.get(*name).and_then(|thumb| thumb.url.clone()))
        .or_else(|| thumbnails.values().find_map(|thumb| thumb.url.clone()))
        .filter(|url| url.starts_with("https://"))
}

#[derive(Debug, Deserialize)]
struct YouTubeSearchResponse {
    items: Option<Vec<YouTubeSearchItem>>,
    error: Option<YouTubeError>,
}

#[derive(Debug, Deserialize)]
struct YouTubeSearchItem {
    id: Option<YouTubeId>,
    snippet: Option<YouTubeSnippet>,
}

#[derive(Debug, Deserialize)]
struct YouTubeId {
    #[serde(rename = "videoId")]
    video_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct YouTubeVideoResponse {
    items: Option<Vec<YouTubeVideo>>,
    error: Option<YouTubeError>,
}

#[derive(Debug, Deserialize, Clone)]
struct YouTubeVideo {
    id: Option<String>,
    snippet: Option<YouTubeSnippet>,
    #[serde(rename = "contentDetails")]
    content_details: Option<YouTubeContentDetails>,
}

#[derive(Debug, Deserialize, Clone)]
struct YouTubeSnippet {
    title: Option<String>,
    #[serde(rename = "channelTitle")]
    channel_title: Option<String>,
    thumbnails: Option<HashMap<String, YouTubeThumbnail>>,
}

#[derive(Debug, Deserialize, Clone)]
struct YouTubeThumbnail {
    url: Option<String>,
}

#[derive(Debug, Deserialize, Clone)]
struct YouTubeContentDetails {
    duration: Option<String>,
}

#[derive(Debug, Deserialize)]
struct YouTubeError {
    message: Option<String>,
    errors: Option<Vec<YouTubeErrorDetail>>,
}

#[derive(Debug, Deserialize)]
struct YouTubeErrorDetail {
    reason: Option<String>,
}

pub fn parse_iso8601_duration(value: &str) -> Option<u32> {
    let value = value.strip_prefix('P')?;
    let value = value.strip_prefix('T').unwrap_or(value);
    let mut seconds = 0u64;
    let mut number = String::new();
    let mut seen = false;
    for ch in value.chars() {
        if ch.is_ascii_digit() {
            number.push(ch);
            continue;
        }
        let n = number.parse::<u64>().ok()?;
        number.clear();
        match ch {
            'H' => seconds = seconds.checked_add(n.checked_mul(3600)?)?,
            'M' => seconds = seconds.checked_add(n.checked_mul(60)?)?,
            'S' => seconds = seconds.checked_add(n)?,
            'D' => seconds = seconds.checked_add(n.checked_mul(86400)?)?,
            _ => return None,
        }
        seen = true;
    }
    if !number.is_empty() || !seen {
        return None;
    }
    u32::try_from(seconds).ok()
}

/// Uses the same curl-based, off-UI-thread network approach as the existing
/// Arwiland weather/art code. Timeouts and response-size limits are mandatory.
fn http_get(url: &str) -> Result<Vec<u8>, String> {
    let mut command = Command::new("curl");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let output = command
        .args([
            "-4",
            "--connect-timeout",
            "4",
            "--max-time",
            "10",
            "--max-filesize",
            "2097152",
            "-sS",
            "-L",
            "-H",
            concat!("User-Agent: Arwiland/", env!("CARGO_PKG_VERSION"), " (Command Palette)"),
            url,
        ])
        .output()
        .map_err(|e| format!("Could not start the HTTPS client: {e}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Search request failed or timed out: {}",
            detail.trim()
        ));
    }
    if output.stdout.is_empty() || output.stdout.len() > MAX_SEARCH_BYTES {
        return Err("Search service returned an empty or oversized response".to_string());
    }
    Ok(output.stdout)
}

pub fn percent_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(*byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// Read Aeri's documented on-disk index without changing it. This is the closest
/// practical offline alternative; it is not represented as an Aeri playback
/// command and files are opened with the user's default player only on request.
pub fn read_offline_index(path: &Path, query: &str) -> Result<Vec<OfflineResult>, String> {
    let metadata = std::fs::metadata(path)
        .map_err(|e| format!("Cannot access Aeri downloads index {}: {e}", path.display()))?;
    if metadata.len() == 0 || metadata.len() > MAX_OFFLINE_INDEX_BYTES as u64 {
        return Err("Aeri downloads index is empty or too large".to_string());
    }
    let bytes = std::fs::read(path)
        .map_err(|e| format!("Cannot read Aeri downloads index: {e}"))?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Aeri downloads index is not valid JSON: {e}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| "Aeri downloads index has an unexpected shape".to_string())?;
    let needle = query.trim().to_lowercase();
    let mut results = Vec::new();
    for (key, entry) in object {
        let track = entry.get("track").or_else(|| entry.get("song"));
        let title = track
            .and_then(|track| track.get("title"))
            .and_then(Value::as_str)
            .or_else(|| entry.get("title").and_then(Value::as_str))
            .unwrap_or(key)
            .to_string();
        let artist = track
            .and_then(|track| track.get("artists"))
            .and_then(Value::as_array)
            .map(|artists| {
                artists
                    .iter()
                    .filter_map(|artist| artist.get("name").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let file_path = entry
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if file_path.is_empty() || !Path::new(file_path).is_file() {
            continue; // A moved/deleted download is not offered as available.
        }
        let haystack = format!("{title} {artist} {key}").to_lowercase();
        if !needle.is_empty() && !haystack.contains(&needle) {
            continue;
        }
        let duration = track
            .and_then(|track| track.get("duration"))
            .and_then(Value::as_u64)
            .or_else(|| {
                entry
                    .get("duration_ms")
                    .and_then(Value::as_u64)
                    .map(|ms| ms / 1000)
            })
            .and_then(|seconds| u32::try_from(seconds).ok());
        let thumbnail_url = track
            .and_then(|track| track.get("thumbs"))
            .and_then(Value::as_array)
            .and_then(|thumbs| {
                thumbs
                    .iter()
                    .filter_map(|thumb| thumb.get("url").and_then(Value::as_str))
                    .find(|url| url.starts_with("https://"))
                    .map(str::to_string)
            });
        results.push(OfflineResult {
            id: track
                .and_then(|track| track.get("id"))
                .and_then(Value::as_str)
                .unwrap_or(key)
                .to_string(),
            title,
            artist,
            path: file_path.to_string(),
            duration,
            thumbnail_url,
        });
        if results.len() >= 12 {
            break;
        }
    }
    Ok(results)
}

pub fn default_offline_index_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(data) = std::env::var_os("YTM_DATA_DIR") {
        candidates.push(PathBuf::from(data).join("downloads.json"));
    }
    #[cfg(target_os = "windows")]
    {
        for variable in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(variable) {
                let base = PathBuf::from(base);
                candidates.push(base.join("ytm-rs").join("downloads.json"));
                candidates.push(base.join("Aeri").join("downloads.json"));
            }
        }
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_parser_handles_youtube_iso8601() {
        assert_eq!(parse_iso8601_duration("PT4M13S"), Some(253));
        assert_eq!(parse_iso8601_duration("PT1H2M3S"), Some(3723));
        assert_eq!(parse_iso8601_duration("PT45S"), Some(45));
        assert_eq!(parse_iso8601_duration("not-a-duration"), None);
    }

    #[test]
    fn web_links_are_real_browser_destinations() {
        let links = web_links_for_query("Cairo music");
        assert_eq!(links.len(), 3);
        assert!(links[0].url.contains("q=Cairo%20music"));
        assert!(links.iter().all(|link| link.url.starts_with("https://")));
    }

    #[test]
    fn percent_encoding_does_not_leave_spaces_or_unicode() {
        assert_eq!(percent_encode("a b/ص"), "a%20b%2F%D8%B5");
    }
}
