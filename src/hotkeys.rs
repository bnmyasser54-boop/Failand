//! Windows global shortcuts for the command palette and supported media actions.
//!
//! The small FFI declarations avoid depending on a particular `windows`-crate
//! hotkey wrapper version. Registration is per-window and is undone on drop.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use windows::Win32::Foundation::HWND;

#[link(name = "user32")]
extern "system" {
    fn RegisterHotKey(hwnd: HWND, id: i32, modifiers: u32, virtual_key: u32) -> i32;
    fn UnregisterHotKey(hwnd: HWND, id: i32) -> i32;
}

const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_WIN: u32 = 0x0008;
const MOD_NOREPEAT: u32 = 0x4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    Palette,
    Google,
    YouTube,
    GitHub,
    PlayPause,
    Next,
    Previous,
    Aeri,
}

impl HotkeyAction {
    pub const ALL: [Self; 8] = [
        Self::Palette,
        Self::Google,
        Self::YouTube,
        Self::GitHub,
        Self::PlayPause,
        Self::Next,
        Self::Previous,
        Self::Aeri,
    ];

    pub fn id(self) -> u32 {
        match self {
            Self::Palette => 1,
            Self::Google => 2,
            Self::YouTube => 3,
            Self::GitHub => 4,
            Self::PlayPause => 5,
            Self::Next => 6,
            Self::Previous => 7,
            Self::Aeri => 8,
        }
    }

    pub fn from_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Palette => "palette",
            Self::Google => "google",
            Self::YouTube => "youtube",
            Self::GitHub => "github",
            Self::PlayPause => "play_pause",
            Self::Next => "next",
            Self::Previous => "previous",
            Self::Aeri => "aeri",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Palette => "Command Palette",
            Self::Google => "Open Google search",
            Self::YouTube => "Open YouTube search",
            Self::GitHub => "Open GitHub search",
            Self::PlayPause => "Aeri play/pause",
            Self::Next => "Aeri next",
            Self::Previous => "Aeri previous",
            Self::Aeri => "Aeri connection panel",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutBinding {
    pub action: String,
    pub combo: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_enabled() -> bool {
    true
}

impl ShortcutBinding {
    pub fn new(action: HotkeyAction, combo: &str) -> Self {
        Self {
            action: action.name().to_string(),
            combo: combo.to_string(),
            enabled: true,
        }
    }

    pub fn action_enum(&self) -> Option<HotkeyAction> {
        HotkeyAction::ALL
            .into_iter()
            .find(|action| action.name() == self.action)
    }
}

pub fn default_shortcuts() -> Vec<ShortcutBinding> {
    vec![
        ShortcutBinding::new(HotkeyAction::Palette, "Ctrl+Shift+Space"),
        ShortcutBinding::new(HotkeyAction::Google, "Ctrl+Shift+G"),
        ShortcutBinding::new(HotkeyAction::YouTube, "Ctrl+Shift+Y"),
        ShortcutBinding::new(HotkeyAction::GitHub, "Ctrl+Shift+H"),
        ShortcutBinding::new(HotkeyAction::PlayPause, "Ctrl+Shift+P"),
        ShortcutBinding::new(HotkeyAction::Next, "Ctrl+Shift+N"),
        ShortcutBinding::new(HotkeyAction::Previous, "Ctrl+Shift+B"),
        ShortcutBinding::new(HotkeyAction::Aeri, "Ctrl+Shift+A"),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ParsedCombo {
    modifiers: u32,
    key: u32,
}

pub fn normalize_combo(combo: &str) -> Result<String, String> {
    let parsed = parse_combo(combo)?;
    let mut parts: Vec<String> = Vec::new();
    if parsed.modifiers & MOD_CONTROL != 0 {
        parts.push("Ctrl".to_string());
    }
    if parsed.modifiers & MOD_ALT != 0 {
        parts.push("Alt".to_string());
    }
    if parsed.modifiers & MOD_SHIFT != 0 {
        parts.push("Shift".to_string());
    }
    if parsed.modifiers & MOD_WIN != 0 {
        parts.push("Win".to_string());
    }
    parts.push(key_label(parsed.key));
    Ok(parts.join("+"))
}

fn parse_combo(combo: &str) -> Result<ParsedCombo, String> {
    let mut modifiers = 0u32;
    let mut key = None;
    for raw_part in combo.split('+') {
        let part = raw_part.trim();
        if part.is_empty() {
            return Err("Shortcut contains an empty key".to_string());
        }
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => modifiers |= MOD_CONTROL,
            "alt" | "option" => modifiers |= MOD_ALT,
            "shift" => modifiers |= MOD_SHIFT,
            "win" | "meta" | "super" => modifiers |= MOD_WIN,
            _ => {
                if key.is_some() {
                    return Err(format!("Shortcut has more than one key: {combo}"));
                }
                key = Some(parse_key(&lower)?);
            }
        }
    }
    let key = key.ok_or_else(|| "Shortcut needs a key".to_string())?;
    let alone_allowed = (0x7c..=0x87).contains(&key); // F13–F24 type nothing.
    if modifiers == 0 && !alone_allowed {
        return Err("Use Ctrl, Alt, Shift, or Win with the key; plain keys would affect every app".to_string());
    }
    if (modifiers & (MOD_CONTROL | MOD_ALT)) == (MOD_CONTROL | MOD_ALT) && key == 0x2e {
        return Err("Ctrl+Alt+Delete is reserved by Windows".to_string());
    }
    if modifiers & MOD_WIN != 0 && key == b'L' as u32 {
        return Err("Win+L is reserved by Windows".to_string());
    }
    Ok(ParsedCombo {
        modifiers: modifiers | MOD_NOREPEAT,
        key,
    })
}

fn parse_key(lower: &str) -> Result<u32, String> {
    if lower.len() == 1 {
        let byte = lower.as_bytes()[0];
        if byte.is_ascii_alphanumeric() {
            let upper = if byte.is_ascii_lowercase() {
                byte - b'a' + b'A'
            } else {
                byte
            };
            return Ok(upper as u32);
        }
    }
    if let Some(number) = lower.strip_prefix("f") {
        if let Ok(number) = number.parse::<u32>() {
            if (1..=24).contains(&number) {
                return Ok(0x70 + number - 1);
            }
        }
    }
    Ok(match lower {
        "space" | "spacebar" => 0x20,
        "enter" | "return" => 0x0d,
        "escape" | "esc" => 0x1b,
        "tab" => 0x09,
        "backspace" => 0x08,
        "delete" | "del" => 0x2e,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "up" | "arrowup" => 0x26,
        "down" | "arrowdown" => 0x28,
        "left" | "arrowleft" => 0x25,
        "right" | "arrowright" => 0x27,
        "insert" | "ins" => 0x2d,
        "plus" | "equal" | "=" => 0xbb,
        "minus" | "-" => 0xbd,
        "comma" | "," => 0xbc,
        "period" | "." => 0xbe,
        _ => return Err(format!("Unsupported shortcut key: {lower}")),
    })
}

fn key_label(key: u32) -> String {
    if (0x41..=0x5a).contains(&key) || (0x30..=0x39).contains(&key) {
        return char::from_u32(key).unwrap_or('?').to_string();
    }
    if (0x70..=0x87).contains(&key) {
        return format!("F{}", key - 0x70 + 1);
    }
    match key {
        0x20 => "Space".to_string(),
        0x0d => "Enter".to_string(),
        0x1b => "Esc".to_string(),
        0x09 => "Tab".to_string(),
        0x08 => "Backspace".to_string(),
        0x2e => "Delete".to_string(),
        0x24 => "Home".to_string(),
        0x23 => "End".to_string(),
        0x21 => "Page Up".to_string(),
        0x22 => "Page Down".to_string(),
        0x26 => "Up".to_string(),
        0x28 => "Down".to_string(),
        0x25 => "Left".to_string(),
        0x27 => "Right".to_string(),
        0x2d => "Insert".to_string(),
        0xbb => "=".to_string(),
        0xbd => "-".to_string(),
        0xbc => ",".to_string(),
        0xbe => ".".to_string(),
        _ => format!("0x{key:02X}"),
    }
}

pub fn find_conflicts(bindings: &[ShortcutBinding]) -> Vec<String> {
    let mut seen: HashMap<(u32, u32), String> = HashMap::new();
    let mut conflicts = Vec::new();
    for binding in bindings.iter().filter(|binding| binding.enabled) {
        let Some(action) = binding.action_enum() else {
            conflicts.push(format!("Unknown shortcut action: {}", binding.action));
            continue;
        };
        match parse_combo(&binding.combo) {
            Ok(parsed) => {
                let key = (parsed.modifiers & !MOD_NOREPEAT, parsed.key);
                if let Some(previous) = seen.insert(key, action.label().to_string()) {
                    conflicts.push(format!(
                        "{} and {} use the same shortcut ({})",
                        previous,
                        action.label(),
                        binding.combo
                    ));
                }
            }
            Err(error) => conflicts.push(format!("{}: {error}", action.label())),
        }
    }
    conflicts
}

pub struct HotkeyRegistration {
    hwnd: HWND,
    registered: Vec<u32>,
}

impl HotkeyRegistration {
    /// Returns the registration and non-fatal errors. A failed registration is
    /// reported to the user and is never silently treated as active.
    pub fn new(hwnd: HWND, bindings: &[ShortcutBinding]) -> (Self, Vec<String>) {
        let mut registration = Self {
            hwnd,
            registered: Vec::new(),
        };
        let mut errors = find_conflicts(bindings);
        let mut seen = HashMap::new();
        for binding in bindings.iter().filter(|binding| binding.enabled) {
            let Some(action) = binding.action_enum() else { continue };
            let Ok(parsed) = parse_combo(&binding.combo) else { continue };
            let key = (parsed.modifiers & !MOD_NOREPEAT, parsed.key);
            if seen.insert(key, ()).is_some() {
                continue;
            }
            let id = action.id() as i32;
            let ok = unsafe { RegisterHotKey(hwnd, id, parsed.modifiers, parsed.key) };
            if ok == 0 {
                errors.push(format!(
                    "Windows could not register {} ({}). It may already be used by another app.",
                    action.label(), binding.combo
                ));
            } else {
                registration.registered.push(action.id());
            }
        }
        (registration, errors)
    }
}

impl Drop for HotkeyRegistration {
    fn drop(&mut self) {
        for id in self.registered.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(self.hwnd, id as i32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_unique_and_normalized() {
        let bindings = default_shortcuts();
        assert!(find_conflicts(&bindings).is_empty());
        assert_eq!(normalize_combo("ctrl+shift+space").unwrap(), "Ctrl+Shift+Space");
    }

    #[test]
    fn conflicts_and_unsafe_plain_keys_are_reported() {
        let mut bindings = default_shortcuts();
        bindings[1].combo = "Ctrl+Shift+Space".to_string();
        assert!(!find_conflicts(&bindings).is_empty());
        bindings[1].combo = "G".to_string();
        assert!(find_conflicts(&bindings).iter().any(|e| e.contains("plain keys")));
    }

    #[test]
    fn action_ids_roundtrip() {
        for action in HotkeyAction::ALL {
            assert_eq!(HotkeyAction::from_id(action.id()), Some(action));
        }
    }
}
