use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Key, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShortcutAction {
    FocusSearch,
    OpenSettings,
    ToggleShortcutsHelp,
    ToggleLogsViewer,
    ToggleSidebar,
    TogglePlayPause,
    NextTrack,
    PreviousTrack,
    SeekRelativeSecs(i64),
    SeekTenth(u8),
    VolumeDelta(f32),
    ToggleMute,
    ToggleShuffle,
    CycleRepeat,
    ToggleLyricsDrawer,
    ToggleQueueDrawer,
    ToggleFullscreenPlayer,
    ToggleVideoViewer,
    ToggleCaptions,
    ToggleDeviceConnect,
    RefreshCurrentScreen,
    ToggleNativeFullscreen,
    DismissOrBack,
}

#[derive(Debug, Clone, Copy)]
pub struct ShortcutEntry {
    pub keys: &'static str,
    pub label: &'static str,
    pub category: &'static str,
}

pub const SHORTCUT_CATALOG: &[ShortcutEntry] = &[
    ShortcutEntry {
        keys: "Space",
        label: "Play / Pause",
        category: "Playback",
    },
    ShortcutEntry {
        keys: "Ctrl+Right / Ctrl+Left",
        label: "Next / Previous Track",
        category: "Playback",
    },
    ShortcutEntry {
        keys: "Left / Right",
        label: "Seek Backward / Forward",
        category: "Playback",
    },
    ShortcutEntry {
        keys: "0 - 9",
        label: "Jump to 0% - 90% of Track",
        category: "Playback",
    },
    ShortcutEntry {
        keys: "M",
        label: "Mute / Unmute",
        category: "Playback",
    },
    ShortcutEntry {
        keys: "+ / -",
        label: "Volume Up / Down",
        category: "Playback",
    },
    ShortcutEntry {
        keys: "S",
        label: "Toggle Shuffle",
        category: "Queue",
    },
    ShortcutEntry {
        keys: "R",
        label: "Cycle Repeat Mode",
        category: "Queue",
    },
    ShortcutEntry {
        keys: "Q",
        label: "Toggle Queue Drawer",
        category: "Queue",
    },
    ShortcutEntry {
        keys: "L",
        label: "Toggle Lyrics Drawer",
        category: "Player",
    },
    ShortcutEntry {
        keys: "C",
        label: "Toggle Lyrics Captions",
        category: "Player",
    },
    ShortcutEntry {
        keys: "V",
        label: "Toggle Music Video Viewer",
        category: "Player",
    },
    ShortcutEntry {
        keys: "T",
        label: "Toggle Fullscreen Player",
        category: "Player",
    },
    ShortcutEntry {
        keys: "F / F11",
        label: "Toggle Window Fullscreen",
        category: "Window",
    },
    ShortcutEntry {
        keys: "Ctrl+F / Ctrl+K / /",
        label: "Search",
        category: "Navigation",
    },
    ShortcutEntry {
        keys: "Ctrl+B",
        label: "Toggle Sidebar",
        category: "Navigation",
    },
    ShortcutEntry {
        keys: "Ctrl+,",
        label: "Open Settings",
        category: "Navigation",
    },
    ShortcutEntry {
        keys: "D",
        label: "Toggle Device Connect Panel",
        category: "Navigation",
    },
    ShortcutEntry {
        keys: "F5",
        label: "Refresh Current View",
        category: "Navigation",
    },
    ShortcutEntry {
        keys: "Ctrl+/ / Ctrl+`",
        label: "Keyboard Shortcuts Help",
        category: "Window",
    },
    ShortcutEntry {
        keys: "Ctrl+Shift+L",
        label: "Open Application Logs",
        category: "Window",
    },
    ShortcutEntry {
        keys: "Escape",
        label: "Dismiss Overlay / Navigate Back",
        category: "Navigation",
    },
];

pub fn resolve_shortcut(
    key: &Key,
    physical: Physical,
    mods: Modifiers,
    text_input_focused: bool,
    seek_secs: i64,
) -> Option<ShortcutAction> {
    let ctrl = mods.control() || mods.logo();
    let shift = mods.shift();
    let alt = mods.alt();

    if let Key::Named(named) = key {
        return match named {
            Named::Escape => Some(ShortcutAction::DismissOrBack),
            Named::F5 => (!ctrl && !alt).then_some(ShortcutAction::RefreshCurrentScreen),
            Named::F11 => (!ctrl && !alt).then_some(ShortcutAction::ToggleNativeFullscreen),
            Named::Space if !text_input_focused && !ctrl && !alt => {
                Some(ShortcutAction::TogglePlayPause)
            }
            Named::ArrowRight if !text_input_focused => {
                if ctrl && !shift && !alt {
                    Some(ShortcutAction::NextTrack)
                } else if !ctrl && !shift && !alt {
                    Some(ShortcutAction::SeekRelativeSecs(seek_secs.max(1)))
                } else {
                    None
                }
            }
            Named::ArrowLeft if !text_input_focused => {
                if ctrl && !shift && !alt {
                    Some(ShortcutAction::PreviousTrack)
                } else if !ctrl && !shift && !alt {
                    Some(ShortcutAction::SeekRelativeSecs(-seek_secs.max(1)))
                } else {
                    None
                }
            }
            Named::ArrowUp if !text_input_focused && !ctrl && !alt && !shift => {
                Some(ShortcutAction::VolumeDelta(0.05))
            }
            Named::ArrowDown if !text_input_focused && !ctrl && !alt && !shift => {
                Some(ShortcutAction::VolumeDelta(-0.05))
            }
            _ => None,
        };
    }

    let latin = key.to_latin(physical);
    if ctrl {
        match latin.map(|c| c.to_ascii_lowercase()) {
            Some('k') | Some('f') => return Some(ShortcutAction::FocusSearch),
            Some('b') => return Some(ShortcutAction::ToggleSidebar),
            Some(',') => return Some(ShortcutAction::OpenSettings),
            Some('/') | Some('`') => return Some(ShortcutAction::ToggleShortcutsHelp),
            Some('l') if shift => return Some(ShortcutAction::ToggleLogsViewer),
            _ => {}
        }
        if matches!(physical, Physical::Code(Code::Comma)) {
            return Some(ShortcutAction::OpenSettings);
        }
        return None;
    }

    if text_input_focused || alt {
        return None;
    }

    match latin.map(|c| c.to_ascii_lowercase()) {
        Some('/') => Some(ShortcutAction::FocusSearch),
        Some(' ') => Some(ShortcutAction::TogglePlayPause),
        Some('m') => Some(ShortcutAction::ToggleMute),
        Some('s') => Some(ShortcutAction::ToggleShuffle),
        Some('r') => Some(ShortcutAction::CycleRepeat),
        Some('c') => Some(ShortcutAction::ToggleCaptions),
        Some('v') => Some(ShortcutAction::ToggleVideoViewer),
        Some('t') => Some(ShortcutAction::ToggleFullscreenPlayer),
        Some('f') => Some(ShortcutAction::ToggleNativeFullscreen),
        Some('l') => Some(ShortcutAction::ToggleLyricsDrawer),
        Some('q') => Some(ShortcutAction::ToggleQueueDrawer),
        Some('d') => Some(ShortcutAction::ToggleDeviceConnect),
        Some('=') | Some('+') => Some(ShortcutAction::VolumeDelta(0.05)),
        Some('-') | Some('_') => Some(ShortcutAction::VolumeDelta(-0.05)),
        Some(d @ '0'..='9') => Some(ShortcutAction::SeekTenth((d as u8) - b'0')),
        _ => None,
    }
}
