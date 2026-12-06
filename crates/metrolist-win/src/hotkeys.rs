use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GlobalHotkeyAction {
    PlayPause,
    NextTrack,
    PreviousTrack,
    ToggleLyricsOverlay,
    ToggleMiniplayer,
    VolumeUp,
    VolumeDown,
    MuteToggle,
}

impl GlobalHotkeyAction {
    pub const ALL: &'static [Self] = &[
        Self::PlayPause,
        Self::NextTrack,
        Self::PreviousTrack,
        Self::ToggleLyricsOverlay,
        Self::ToggleMiniplayer,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::MuteToggle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PlayPause => "Play / Pause",
            Self::NextTrack => "Next Track",
            Self::PreviousTrack => "Previous Track",
            Self::ToggleLyricsOverlay => "Toggle Floating Lyrics",
            Self::ToggleMiniplayer => "Toggle Miniplayer",
            Self::VolumeUp => "Volume Up",
            Self::VolumeDown => "Volume Down",
            Self::MuteToggle => "Mute / Unmute",
        }
    }

    pub fn key_name(self) -> &'static str {
        match self {
            Self::PlayPause => "play_pause",
            Self::NextTrack => "next_track",
            Self::PreviousTrack => "prev_track",
            Self::ToggleLyricsOverlay => "toggle_lyrics",
            Self::ToggleMiniplayer => "toggle_miniplayer",
            Self::VolumeUp => "volume_up",
            Self::VolumeDown => "volume_down",
            Self::MuteToggle => "mute",
        }
    }

    pub fn default_shortcut(self) -> &'static str {
        match self {
            Self::PlayPause => "Ctrl+Alt+P",
            Self::NextTrack => "Ctrl+Alt+Right",
            Self::PreviousTrack => "Ctrl+Alt+Left",
            Self::ToggleLyricsOverlay => "Ctrl+Alt+L",
            Self::ToggleMiniplayer => "Ctrl+Alt+M",
            Self::VolumeUp => "Ctrl+Alt+Up",
            Self::VolumeDown => "Ctrl+Alt+Down",
            Self::MuteToggle => "Ctrl+Alt+X",
        }
    }
}

pub fn default_global_hotkeys() -> HashMap<GlobalHotkeyAction, String> {
    let mut map = HashMap::new();
    for &action in GlobalHotkeyAction::ALL {
        map.insert(action, action.default_shortcut().to_string());
    }
    map
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParsedHotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u32,
}

/// Parses a human-readable hotkey combo like `"Ctrl+Alt+P"` or `"Ctrl+Shift+Space"`
/// into Win32 modifiers and a virtual-key code (`VK_*`).
pub fn parse_hotkey_combo(combo: &str) -> Option<ParsedHotkey> {
    let trimmed = combo.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut win = false;
    let mut key_token: Option<&str> = None;

    for part in trimmed.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "win" | "super" | "meta" => win = true,
            _ => key_token = Some(part),
        }
    }

    let vk = parse_vk_token(key_token?)?;
    // Require at least one modifier unless using dedicated media/function keys.
    let is_media_or_fn = matches!(vk, 0x70..=0x7B | 0xB0..=0xB3);
    if !ctrl && !alt && !shift && !win && !is_media_or_fn {
        return None;
    }
    Some(ParsedHotkey {
        ctrl,
        alt,
        shift,
        win,
        vk,
    })
}

pub fn format_hotkey_combo(parsed: ParsedHotkey) -> String {
    let mut parts = Vec::new();
    if parsed.ctrl {
        parts.push("Ctrl".to_string());
    }
    if parsed.alt {
        parts.push("Alt".to_string());
    }
    if parsed.shift {
        parts.push("Shift".to_string());
    }
    if parsed.win {
        parts.push("Win".to_string());
    }
    parts.push(vk_to_label(parsed.vk));
    parts.join("+")
}

fn parse_vk_token(tok: &str) -> Option<u32> {
    let up = tok.trim().to_ascii_uppercase();
    if up.len() == 1 {
        let ch = up.chars().next()?;
        if ch.is_ascii_alphanumeric() {
            return Some(ch as u32);
        }
    }
    match up.as_str() {
        "SPACE" => Some(0x20),
        "LEFT" | "ARROWLEFT" => Some(0x25),
        "UP" | "ARROWUP" => Some(0x26),
        "RIGHT" | "ARROWRIGHT" => Some(0x27),
        "DOWN" | "ARROWDOWN" => Some(0x28),
        "ENTER" | "RETURN" => Some(0x0D),
        "TAB" => Some(0x09),
        "BACKSPACE" => Some(0x08),
        "DELETE" | "DEL" => Some(0x2E),
        "HOME" => Some(0x24),
        "END" => Some(0x23),
        "PAGEUP" => Some(0x21),
        "PAGEDOWN" => Some(0x22),
        "MEDIAPLAYPAUSE" => Some(0xB3),
        "MEDIANEXT" | "MEDIANEXTTRACK" => Some(0xB0),
        "MEDIAPREV" | "MEDIAPREVIOUSTRACK" => Some(0xB1),
        "MEDIASTOP" => Some(0xB2),
        "PLUS" | "=" => Some(0xBB),
        "MINUS" | "-" => Some(0xBD),
        _ => {
            if let Some(rest) = up.strip_prefix('F')
                && let Ok(n) = rest.parse::<u32>()
                && (1..=12).contains(&n)
            {
                return Some(0x6F + n);
            }
            None
        }
    }
}

fn vk_to_label(vk: u32) -> String {
    match vk {
        0x20 => "Space".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x0D => "Enter".into(),
        0x09 => "Tab".into(),
        0x08 => "Backspace".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0xB0 => "MediaNext".into(),
        0xB1 => "MediaPrev".into(),
        0xB2 => "MediaStop".into(),
        0xB3 => "MediaPlayPause".into(),
        0xBB => "Plus".into(),
        0xBD => "Minus".into(),
        0x70..=0x7B => format!("F{}", vk - 0x6F),
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        _ => format!("Key({vk:#x})"),
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    };
    use std::thread::{self, JoinHandle};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
        UnregisterHotKey,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_QUIT,
    };

    const WM_RELOAD_HOTKEYS: u32 = WM_APP + 42;

    struct SharedConfig {
        enabled: bool,
        bindings: HashMap<GlobalHotkeyAction, String>,
        failed: Vec<String>,
    }

    /// OS-level Win32 global hotkey listener sleeping with 0% CPU inside `GetMessageW`.
    pub struct GlobalHotkeyManager {
        thread_id: Arc<AtomicU32>,
        shared: Arc<Mutex<SharedConfig>>,
        thread: Option<JoinHandle<()>>,
    }

    impl GlobalHotkeyManager {
        pub fn new(cmd_tx: mpsc::UnboundedSender<GlobalHotkeyAction>) -> Self {
            let thread_id = Arc::new(AtomicU32::new(0));
            let shared = Arc::new(Mutex::new(SharedConfig {
                enabled: false,
                bindings: HashMap::new(),
                failed: Vec::new(),
            }));
            let tid_clone = Arc::clone(&thread_id);
            let shared_clone = Arc::clone(&shared);
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();

            let handle = thread::Builder::new()
                .name("metrowave-global-hotkeys".into())
                .spawn(move || unsafe {
                    // Force Windows to create a message queue on this thread before publishing tid.
                    let mut dummy = MSG::default();
                    let _ = PeekMessageW(&mut dummy, None, 0, 0, PM_NOREMOVE);
                    let tid = GetCurrentThreadId();
                    tid_clone.store(tid, Ordering::Release);
                    let _ = ready_tx.send(());

                    let mut registered: HashMap<i32, GlobalHotkeyAction> = HashMap::new();
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        match msg.message {
                            WM_HOTKEY => {
                                let id = msg.wParam.0 as i32;
                                if let Some(&action) = registered.get(&id) {
                                    let _ = cmd_tx.send(action);
                                }
                            }
                            WM_RELOAD_HOTKEYS => {
                                for &id in registered.keys() {
                                    let _ = UnregisterHotKey(None, id);
                                }
                                registered.clear();
                                let mut guard = shared_clone.lock().expect("hotkey cfg");
                                guard.failed.clear();
                                if guard.enabled {
                                    let entries: Vec<(GlobalHotkeyAction, String)> = guard
                                        .bindings
                                        .iter()
                                        .map(|(&a, s)| (a, s.clone()))
                                        .collect();
                                    for (idx, (action, combo)) in entries.into_iter().enumerate() {
                                        if let Some(parsed) = parse_hotkey_combo(&combo) {
                                            let mut mods = MOD_NOREPEAT;
                                            if parsed.ctrl {
                                                mods |= MOD_CONTROL;
                                            }
                                            if parsed.alt {
                                                mods |= MOD_ALT;
                                            }
                                            if parsed.shift {
                                                mods |= MOD_SHIFT;
                                            }
                                            if parsed.win {
                                                mods |= MOD_WIN;
                                            }
                                            let id = (idx as i32) + 1;
                                            if RegisterHotKey(
                                                None,
                                                id,
                                                HOT_KEY_MODIFIERS(mods.0),
                                                parsed.vk,
                                            )
                                            .is_ok()
                                            {
                                                registered.insert(id, action);
                                            } else {
                                                guard
                                                    .failed
                                                    .push(format!("{} ({combo})", action.label()));
                                            }
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }

                    for &id in registered.keys() {
                        let _ = UnregisterHotKey(None, id);
                    }
                })
                .ok();

            let _ = ready_rx.recv();
            Self {
                thread_id,
                shared,
                thread: handle,
            }
        }

        pub fn apply(
            &self,
            enabled: bool,
            bindings: &HashMap<GlobalHotkeyAction, String>,
        ) -> Vec<String> {
            {
                let mut g = self.shared.lock().expect("hotkey cfg");
                g.enabled = enabled;
                g.bindings = bindings.clone();
            }
            let tid = self.thread_id.load(Ordering::Acquire);
            if tid != 0 {
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_RELOAD_HOTKEYS, WPARAM(0), LPARAM(0));
                }
                // Give the message thread a brief moment to register and populate any conflicts.
                std::thread::sleep(std::time::Duration::from_millis(12));
            }
            self.shared.lock().expect("hotkey cfg").failed.clone()
        }
    }

    impl Drop for GlobalHotkeyManager {
        fn drop(&mut self) {
            let tid = self.thread_id.load(Ordering::Acquire);
            if tid != 0 {
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
                }
            }
            if let Some(h) = self.thread.take() {
                let _ = h.join();
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub struct GlobalHotkeyManager;

    impl GlobalHotkeyManager {
        pub fn new(_cmd_tx: mpsc::UnboundedSender<GlobalHotkeyAction>) -> Self {
            Self
        }

        pub fn apply(
            &self,
            _enabled: bool,
            _bindings: &HashMap<GlobalHotkeyAction, String>,
        ) -> Vec<String> {
            Vec::new()
        }
    }
}

pub use imp::GlobalHotkeyManager;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_standard_hotkeys() {
        let p = parse_hotkey_combo("Ctrl+Shift+Space").expect("valid hotkey");
        assert!(p.ctrl && p.shift && !p.alt);
        assert_eq!(p.vk, 0x20);
        assert_eq!(format_hotkey_combo(p), "Ctrl+Shift+Space");

        let media = parse_hotkey_combo("MediaPlayPause").expect("media key");
        assert_eq!(media.vk, 0xB3);
        assert!(parse_hotkey_combo("P").is_none());
    }
}
