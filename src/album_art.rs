use image::imageops::FilterType;
use serde::Deserialize;
use std::collections::HashMap;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

pub const ALBUM_ART_SIZE: u32 = 58;
const ALBUM_ART_RADIUS: f32 = 15.5;
const COVER_MAX_DIM: u32 = 384;
const MAX_RAW_BYTES: usize = 6 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct AlbumArt {
    pub size: u32,
    /// Premultiplied RGBA8 pixels with anti-aliased rounded-square (squircle) mask baked in.
    pub premul_rgba: Vec<u8>,
    /// High-resolution straight RGBA8 cover image (aspect-preserved) for full-bleed Pixel Media card.
    pub cover_w: u32,
    pub cover_h: u32,
    pub cover_rgba: Vec<u8>,
    /// Small, pre-blurred backdrop cached off the UI thread. Rendering never
    /// repeats a Gaussian/box blur for every frame.
    pub backdrop_w: u32,
    pub backdrop_h: u32,
    pub backdrop_rgba: Vec<u8>,
    /// Extracted vibrant Material 3 seed color from the album artwork (for Dynamic Color).
    pub seed_rgb: Option<(u8, u8, u8)>,
}

/// Extracts a vibrant Material You seed color from an RGBA image using 24-bucket hue scoring.
fn extract_seed_rgb(rgba: &image::RgbaImage) -> Option<(u8, u8, u8)> {
    const BUCKETS: usize = 24;
    let mut score = [0.0f32; BUCKETS];
    let mut sum_r = [0.0f32; BUCKETS];
    let mut sum_g = [0.0f32; BUCKETS];
    let mut sum_b = [0.0f32; BUCKETS];
    let mut sum_w = [0.0f32; BUCKETS];

    let mut fallback_r = 0.0f32;
    let mut fallback_g = 0.0f32;
    let mut fallback_b = 0.0f32;
    let mut fallback_w = 0.0f32;

    let (w, h) = rgba.dimensions();
    // Sample every 2nd pixel (29x29 = 841 pixels -> microseconds!)
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let p = rgba.get_pixel(x, y);
            if p[3] < 128 {
                continue;
            }
            let r: f32 = p[0] as f32 / 255.0;
            let g: f32 = p[1] as f32 / 255.0;
            let b: f32 = p[2] as f32 / 255.0;
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let delta = max - min;
            let l = (max + min) * 0.5;

            fallback_r += r;
            fallback_g += g;
            fallback_b += b;
            fallback_w += 1.0;

            if delta < 0.08 || l < 0.12 || l > 0.90 {
                continue;
            }
            let sat = if l < 0.5 {
                delta / (max + min).max(1e-4)
            } else {
                delta / (2.0 - max - min).max(1e-4)
            };
            if sat < 0.18 {
                continue;
            }

            let mut hue = if (max - r).abs() < 1e-5 {
                60.0 * (((g - b) / delta) % 6.0)
            } else if (max - g).abs() < 1e-5 {
                60.0 * (((b - r) / delta) + 2.0)
            } else {
                60.0 * (((r - g) / delta) + 4.0)
            };
            if hue < 0.0 {
                hue += 360.0;
            }
            let b_idx = ((hue / 15.0).floor() as usize) % BUCKETS;
            // Favor saturated mid-tone pixels (just like Material Color Utilities Score)
            let lum_pref = 1.0 - ((l - 0.52).abs() * 1.4).min(0.85);
            let weight = sat * sat * lum_pref;
            score[b_idx] += weight;
            sum_r[b_idx] += r * weight;
            sum_g[b_idx] += g * weight;
            sum_b[b_idx] += b * weight;
            sum_w[b_idx] += weight;
        }
    }

    let mut best_idx = None;
    let mut best_score = 0.0f32;
    for i in 0..BUCKETS {
        // Smooth score with neighboring hue buckets so dominant gradients win cleanly
        let prev = (i + BUCKETS - 1) % BUCKETS;
        let next = (i + 1) % BUCKETS;
        let smoothed = score[i] + 0.35 * (score[prev] + score[next]);
        if smoothed > best_score && sum_w[i] > 0.01 {
            best_score = smoothed;
            best_idx = Some(i);
        }
    }

    if let Some(i) = best_idx {
        let inv = 1.0 / sum_w[i];
        return Some((
            (sum_r[i] * inv * 255.0).clamp(0.0, 255.0) as u8,
            (sum_g[i] * inv * 255.0).clamp(0.0, 255.0) as u8,
            (sum_b[i] * inv * 255.0).clamp(0.0, 255.0) as u8,
        ));
    }

    if fallback_w > 0.5 {
        let inv = 1.0 / fallback_w;
        Some((
            (fallback_r * inv * 255.0).clamp(0.0, 255.0) as u8,
            (fallback_g * inv * 255.0).clamp(0.0, 255.0) as u8,
            (fallback_b * inv * 255.0).clamp(0.0, 255.0) as u8,
        ))
    } else {
        None
    }
}

fn silent_cmd(prog: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(prog);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

fn blurred_backdrop(img: &image::DynamicImage) -> (u32, u32, Vec<u8>) {
    const SIDE: u32 = 48;
    let small = img.resize(SIDE, SIDE, FilterType::Triangle).to_rgba8();
    let (w, h) = small.dimensions();
    let src = small.into_raw();
    let mut tmp = vec![0u8; src.len()];
    let mut out = vec![0u8; src.len()];
    // Separable box blur, clamped at the edges. The tiny source makes this
    // inexpensive and keeps the processed result bounded in memory.
    for y in 0..h as usize {
        for x in 0..w as usize {
            for c in 0..4 {
                let mut sum = 0u32;
                let mut count = 0u32;
                for dx in -2i32..=2 {
                    let sx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    sum += src[(y * w as usize + sx) * 4 + c] as u32;
                    count += 1;
                }
                tmp[(y * w as usize + x) * 4 + c] = (sum / count) as u8;
            }
        }
    }
    for y in 0..h as usize {
        for x in 0..w as usize {
            for c in 0..4 {
                let mut sum = 0u32;
                let mut count = 0u32;
                for dy in -2i32..=2 {
                    let sy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                    sum += tmp[(sy * w as usize + x) * 4 + c] as u32;
                    count += 1;
                }
                out[(y * w as usize + x) * 4 + c] = (sum / count) as u8;
            }
        }
    }
    (w, h, out)
}

/// Decodes JPEG/PNG/WebP bytes, center-crops to square, downscales to 58x58,
/// and bakes an anti-aliased r=14 rounded-square alpha mask + subtle 1px inner border.
pub fn decode_to_squircle(raw_bytes: &[u8]) -> Option<Arc<AlbumArt>> {
    if raw_bytes.is_empty() || raw_bytes.len() > MAX_RAW_BYTES {
        return None;
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(raw_bytes))
        .with_guessed_format()
        .ok()?
        .limits(
            image::Limits::default()
                .max_image_width(4096)
                .max_image_height(4096)
                .max_total_pixels(16 * 1024 * 1024),
        );
    let img = reader.decode().ok()?;
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return None;
    }

    let side = w.min(h);
    let crop_x = (w - side) / 2;
    let crop_y = (h - side) / 2;
    let cropped = img.crop_imm(crop_x, crop_y, side, side);
    let resized = cropped.resize_exact(ALBUM_ART_SIZE, ALBUM_ART_SIZE, FilterType::Triangle);
    let rgba = resized.to_rgba8();

    let sz = ALBUM_ART_SIZE;
    let half = sz as f32 * 0.5;
    let r = ALBUM_ART_RADIUS;
    let mut premul = vec![0u8; (sz * sz * 4) as usize];

    for py in 0..sz {
        for px in 0..sz {
            let cx = px as f32 + 0.5 - half;
            let cy = py as f32 + 0.5 - half;
            let qx = cx.abs() - (half - r);
            let qy = cy.abs() - (half - r);
            let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
            let mask_a = (0.5 - dist).clamp(0.0, 1.0);
            if mask_a <= 0.001 {
                continue;
            }

            let p = rgba.get_pixel(px, py);
            let mut fr = p[0] as f32;
            let mut fg = p[1] as f32;
            let mut fb = p[2] as f32;
            let src_a = (p[3] as f32 / 255.0) * mask_a;

            // Subtle 1px inner glass rim so dark album covers stay cleanly framed on #111114
            if dist >= -1.25 && dist < 0.0 {
                let rim = 0.12;
                fr = fr * (1.0 - rim) + 255.0 * rim;
                fg = fg * (1.0 - rim) + 255.0 * rim;
                fb = fb * (1.0 - rim) + 255.0 * rim;
            }

            let idx = ((py * sz + px) * 4) as usize;
            premul[idx] = (fr * src_a + 0.5).clamp(0.0, 255.0) as u8;
            premul[idx + 1] = (fg * src_a + 0.5).clamp(0.0, 255.0) as u8;
            premul[idx + 2] = (fb * src_a + 0.5).clamp(0.0, 255.0) as u8;
            premul[idx + 3] = (src_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }

    let seed_rgb = extract_seed_rgb(&rgba);
    let (backdrop_w, backdrop_h, backdrop_rgba) = blurred_backdrop(&img);

    // High-res aspect-preserved cover for Pixel-style full-bleed media card backdrop
    let cover_img = if w > COVER_MAX_DIM || h > COVER_MAX_DIM {
        img.resize(COVER_MAX_DIM, COVER_MAX_DIM, FilterType::Triangle)
    } else {
        img
    };
    let cover_rgba_img = cover_img.to_rgba8();
    let (cover_w, cover_h) = cover_rgba_img.dimensions();
    let cover_rgba = cover_rgba_img.into_raw();

    Some(Arc::new(AlbumArt {
        size: sz,
        premul_rgba: premul,
        cover_w,
        cover_h,
        cover_rgba,
        backdrop_w,
        backdrop_h,
        backdrop_rgba,
        seed_rgb,
    }))
}

#[derive(Deserialize)]
struct ItunesResp {
    results: Option<Vec<ItunesItem>>,
}

#[derive(Deserialize)]
struct ItunesItem {
    #[serde(rename = "artworkUrl100")]
    artwork_url_100: Option<String>,
}

fn fetch_url_bytes(url: &str) -> Option<Vec<u8>> {
    let out = silent_cmd("curl")
        .args([
            "-4",
            "--connect-timeout",
            "2",
            "--max-time",
            "4",
            "-sL",
            "--max-filesize",
            "6291456",
            url,
        ])
        .output()
        .ok()?;
    if out.status.success() && !out.stdout.is_empty() && out.stdout.len() <= MAX_RAW_BYTES {
        Some(out.stdout)
    } else {
        None
    }
}

fn clean_query_title(raw: &str) -> String {
    let mut s = raw.to_string();
    for (open, close) in [('(', ')'), ('[', ']')] {
        while let (Some(a), Some(b)) = (s.find(open), s.find(close)) {
            if b > a {
                s.replace_range(a..=b, "");
            } else {
                break;
            }
        }
    }
    let t = s.trim().trim_matches('-').trim();
    if t.is_empty() {
        raw.trim().to_string()
    } else {
        t.to_string()
    }
}

fn fetch_itunes_fallback(title: &str, artist: &str) -> Option<Arc<AlbumArt>> {
    let ct = clean_query_title(title);
    if ct.is_empty()
        || ct.eq_ignore_ascii_case("Media Aktif")
        || ct.eq_ignore_ascii_case("Tidak ada media diputar")
    {
        return None;
    }
    let clean_artist = match artist.to_lowercase().as_str() {
        "google chrome" | "microsoft edge" | "firefox" | "brave" | "opera" | "spotify"
        | "vlc media" | "media player" | "media" => "",
        _ => artist.trim(),
    };
    let term = if clean_artist.is_empty() {
        ct
    } else {
        format!("{} {}", ct, clean_artist)
    };

    let out = silent_cmd("curl")
        .args([
            "-4",
            "--connect-timeout",
            "2",
            "--max-time",
            "3",
            "-sG",
            "https://itunes.apple.com/search",
            "--data-urlencode",
            &format!("term={}", term),
            "-d",
            "entity=song&limit=1",
        ])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let resp: ItunesResp = serde_json::from_slice(&out.stdout).ok()?;
    let art_url = resp
        .results?
        .into_iter()
        .find_map(|item| item.artwork_url_100)?;
    let hi_url = art_url.replace("100x100bb", "400x400bb");
    let bytes = fetch_url_bytes(&hi_url).or_else(|| fetch_url_bytes(&art_url))?;
    decode_to_squircle(&bytes)
}

fn load_art_blocking(source: Option<&str>, title: &str, artist: &str) -> Option<Arc<AlbumArt>> {
    if let Some(src) = source {
        let trimmed = src.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            if let Some(bytes) = fetch_url_bytes(trimmed) {
                if let Some(art) = decode_to_squircle(&bytes) {
                    return Some(art);
                }
            }
        } else if !trimmed.is_empty() {
            if let Ok(bytes) = std::fs::read(trimmed) {
                if let Some(art) = decode_to_squircle(&bytes) {
                    return Some(art);
                }
            }
        }
    }
    fetch_itunes_fallback(title, artist)
}

struct ArtSlot {
    key: String,
    art: Option<Arc<AlbumArt>>,
}

/// Ultra-lightweight single-track async album art loader (~13 KB RAM).
pub struct AlbumArtManager {
    slot: Arc<Mutex<ArtSlot>>,
    seq: Arc<AtomicU64>,
}

impl AlbumArtManager {
    pub fn new() -> Self {
        Self {
            slot: Arc::new(Mutex::new(ArtSlot {
                key: String::new(),
                art: None,
            })),
            seq: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn seq(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    /// Synchronizes current track album art without ever blocking the UI thread.
    pub fn resolve(
        &self,
        has_player: bool,
        title: &str,
        artist: &str,
        art_source: Option<&str>,
        predecoded: Option<&Arc<AlbumArt>>,
    ) -> Option<Arc<AlbumArt>> {
        if !has_player {
            if let Ok(mut g) = self.slot.lock() {
                if !g.key.is_empty() || g.art.is_some() {
                    g.key.clear();
                    g.art = None;
                }
            }
            return None;
        }

        if let Some(art) = predecoded {
            return Some(Arc::clone(art));
        }

        let key = format!(
            "{}||{}||{}",
            title.trim(),
            artist.trim(),
            art_source.unwrap_or("")
        );

        let mut guard = self.slot.lock().ok()?;
        if guard.key == key {
            return guard.art.clone();
        }

        guard.key = key.clone();
        guard.art = None;
        drop(guard);

        let slot_clone = Arc::clone(&self.slot);
        let seq_clone = Arc::clone(&self.seq);
        let src_owned = art_source.map(|s| s.to_string());
        let title_owned = title.to_string();
        let artist_owned = artist.to_string();

        thread::spawn(move || {
            let loaded = load_art_blocking(src_owned.as_deref(), &title_owned, &artist_owned);
            if let Ok(mut g) = slot_clone.lock() {
                if g.key == key {
                    g.art = loaded;
                    seq_clone.fetch_add(1, Ordering::Release);
                }
            }
        });

        None
    }
}


struct CoverEntry {
    art: Option<Arc<AlbumArt>>,
    loading: bool,
}

/// Bounded, asynchronous cover cache shared by palette rows and the player.
/// Failed/corrupt images are cached as a fallback rather than retried every frame.
pub struct CoverCache {
    entries: Arc<Mutex<HashMap<String, CoverEntry>>>,
    seq: Arc<AtomicU64>,
}

impl CoverCache {
    pub fn new() -> Self {
        Self {
            entries: Arc::new(Mutex::new(HashMap::new())),
            seq: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn seq(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    pub fn resolve(&self, key: &str, source: Option<&str>) -> Option<Arc<AlbumArt>> {
        let key = key.to_string();
        {
            let mut entries = self.entries.lock().ok()?;
            if let Some(entry) = entries.get(&key) {
                return entry.art.clone();
            }
            let source = source.map(str::to_string);
            let Some(source) = source.filter(|source| !source.trim().is_empty()) else {
                entries.insert(
                    key,
                    CoverEntry {
                        art: None,
                        loading: false,
                    },
                );
                self.seq.fetch_add(1, Ordering::Release);
                return None;
            };
            entries.insert(
                key.clone(),
                CoverEntry {
                    art: None,
                    loading: true,
                },
            );
            // Keep the cache bounded even when a palette returns many rows.
            if entries.len() > 64 {
                if let Some(old_key) = entries.keys().find(|candidate| **candidate != key).cloned() {
                    entries.remove(&old_key);
                }
            }
            let entries = Arc::clone(&self.entries);
            let seq = Arc::clone(&self.seq);
            std::thread::spawn(move || {
                let loaded = if source.starts_with("https://") || source.starts_with("http://") {
                    fetch_url_bytes(&source).and_then(|bytes| decode_to_squircle(&bytes))
                } else if let Ok(metadata) = std::fs::metadata(&source) {
                    if metadata.len() > 0 && metadata.len() <= MAX_RAW_BYTES as u64 {
                        std::fs::read(&source)
                            .ok()
                            .and_then(|bytes| decode_to_squircle(&bytes))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Ok(mut entries) = entries.lock() {
                    if let Some(entry) = entries.get_mut(&key) {
                        entry.art = loaded;
                        entry.loading = false;
                        seq.fetch_add(1, Ordering::Release);
                    }
                }
            });
        }
        None
    }

    pub fn clear(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
            self.seq.fetch_add(1, Ordering::Release);
        }
    }
}

impl Default for CoverCache {
    fn default() -> Self {
        Self::new()
    }
}
