//! Native platform integrations for Metrowave:
//! OS accent color & light/dark detection, Matugen file watcher, app identity + URI protocol registration,
//! single-instance lock, desktop window styling + taskbar/MPRIS2 media controls,
//! tray icon, native file/folder dialogs, and Edge WebView2 / WebKitGTK login & BotGuard hosts.

pub mod accent;
pub mod dialogs;
pub mod error;
pub mod hotkeys;
pub mod identity;
#[cfg(target_os = "linux")]
mod linux_gtk;
pub mod smtc;
pub mod tray;
pub mod webview;
pub mod window_frame;

#[cfg(target_os = "android")]
pub use accent::set_android_theme_hints;
pub use accent::{
    MatugenColorScheme, MatugenPalette, default_matugen_path, parse_matugen_palette,
    prefers_dark_mode, read_windows_accent_color, spawn_matugen_watcher,
};
pub use dialogs::{pick_folder, pick_open_file, pick_save_file};
pub use error::{Result, WinError};
pub use hotkeys::{
    GlobalHotkeyAction, GlobalHotkeyManager, ParsedHotkey, default_global_hotkeys,
    format_hotkey_combo, parse_hotkey_combo,
};
pub use identity::{
    DEFAULT_AUMID, SingleInstanceGuard, disable_background_throttling, register_uri_scheme,
    register_windows_identity, set_process_aumid,
};
pub use smtc::{SmtcButtonEvent, SmtcMetadataUpdate, SmtcPlaybackUpdate, WindowsSmtcController};
pub use tray::{AppTray, TrayCommand};
#[cfg(target_os = "android")]
pub use webview::register_android_botguard_evaluator;
pub use webview::{
    BotGuardWebViewHost, WebLoginResult, WebLoginTarget, open_login_dialog, webview2_available,
};
pub use window_frame::{
    TaskbarCommand, TaskbarIcons, TaskbarThumbState, WindowsTaskbarController,
    apply_dwm_frame_styling, set_window_click_through, set_window_ico, set_window_toolwindow,
    update_dwm_dark_mode,
};
