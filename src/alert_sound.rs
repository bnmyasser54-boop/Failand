//! Local alert-sound selection, validation, preview and playback.
//!
//! Windows MCI is used directly so no audio file is uploaded and no external
//! player process is required. WAV and MP3 are the most reliable MCI formats;
//! other extensions are codec-dependent and are reported if Windows cannot
//! open them. The file remains entirely on the user's computer.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

pub const MAX_ALERT_FILE_BYTES: u64 = 32 * 1024 * 1024;
pub const SUPPORTED_AUDIO_EXTENSIONS: &[&str] = &[
    "wav", "mp3", "m4a", "aac", "ogg", "opus", "flac",
];

#[link(name = "winmm")]
extern "system" {
    fn mciSendStringW(
        command: *const u16,
        return_string: *mut u16,
        return_length: u16,
        callback: isize,
    ) -> u32;
}

static MCI_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static NEXT_ALIAS: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioFileInfo {
    pub path: PathBuf,
    pub bytes: u64,
    pub extension: String,
}

pub fn validate_audio_file(path: &Path) -> Result<AudioFileInfo, String> {
    if path.as_os_str().is_empty() {
        return Err("Choose a local audio file first.".to_string());
    }
    let metadata = std::fs::metadata(path)
        .map_err(|e| format!("Audio file is missing or inaccessible: {e}"))?;
    if !metadata.is_file() {
        return Err("The selected alert sound is not a file.".to_string());
    }
    if metadata.len() == 0 || metadata.len() > MAX_ALERT_FILE_BYTES {
        return Err("Alert sound must be between 1 byte and 32 MB.".to_string());
    }
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !SUPPORTED_AUDIO_EXTENSIONS.contains(&extension.as_str()) {
        return Err(format!(
            "Unsupported alert format .{extension}. Choose WAV or MP3 for the most reliable Windows playback."
        ));
    }
    Ok(AudioFileInfo {
        path: path.to_path_buf(),
        bytes: metadata.len(),
        extension,
    })
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn mci(command: &str) -> Result<(), String> {
    let command = wide(command);
    let mut returned = [0u16; 256];
    let result = unsafe {
        mciSendStringW(
            command.as_ptr(),
            returned.as_mut_ptr(),
            returned.len() as u16,
            0,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(format!("Windows MCI rejected the audio command (error {result})."))
    }
}

fn mci_lock() -> std::sync::MutexGuard<'static, ()> {
    MCI_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn fallback_beep() {
    crate::win32_window::play_alert_beep();
}

/// Starts playback on a worker thread. Validation errors are returned to the
/// caller; an MCI codec failure falls back to the Windows beep.
pub fn play_file(path: &Path, volume_percent: u32, preview: bool) -> Result<(), String> {
    let info = validate_audio_file(path)?;
    let volume = volume_percent.min(100) * 10; // MCI volume is 0–1000.
    let alias = format!("arwiland_alert_{}", NEXT_ALIAS.fetch_add(1, Ordering::Relaxed));
    let path_text = info.path.to_string_lossy().to_string();
    thread::spawn(move || {
        let _guard = mci_lock();
        let opened = mci(&format!("open \"{path_text}\" alias {alias}"));
        if let Err(error) = opened {
            fallback_beep();
            eprintln!("[Arwiland] {error}; using the default alert sound");
            return;
        }
        // A codec may not expose per-file volume. Playback still works, while
        // the settings page documents this platform limitation.
        let _ = mci(&format!("setaudio {alias} volume to {volume}"));
        if let Err(error) = mci(&format!("play {alias} from 0")) {
            let _ = mci(&format!("close {alias}"));
            fallback_beep();
            eprintln!("[Arwiland] {error}; using the default alert sound");
            return;
        }
        thread::sleep(if preview {
            Duration::from_secs(4)
        } else {
            Duration::from_secs(8)
        });
        let _ = mci(&format!("stop {alias}"));
        let _ = mci(&format!("close {alias}"));
    });
    Ok(())
}

/// `default` uses the existing Windows beep, `silent` produces no sound, and
/// `file` uses the selected local file with a beep fallback on failure.
pub fn play_alert(mode: &str, path: Option<&Path>, volume_percent: u32) -> Result<(), String> {
    match mode {
        "silent" => Ok(()),
        "default" => {
            thread::spawn(fallback_beep);
            Ok(())
        }
        "file" => {
            let Some(path) = path.filter(|path| !path.as_os_str().is_empty()) else {
                thread::spawn(fallback_beep);
                return Err("No alert file is selected; using the default sound.".to_string());
            };
            play_file(path, volume_percent, false).map_err(|error| {
                thread::spawn(fallback_beep);
                error
            })
        }
        _ => {
            thread::spawn(fallback_beep);
            Err("Unknown alert sound mode; using the default sound.".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_unsupported_files_are_rejected() {
        assert!(validate_audio_file(Path::new("definitely-not-here.wav")).is_err());
        let path = std::env::temp_dir().join("arwiland-alert-test.exe");
        let _ = std::fs::write(&path, b"not audio");
        assert!(validate_audio_file(&path).is_err());
        let _ = std::fs::remove_file(path);
    }
}
