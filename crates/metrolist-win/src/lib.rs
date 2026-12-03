//! Native Windows platform integrations for Metrolist:
//! DWM accent color & light/dark detection, Matugen file watcher, AUMID + URI protocol registration,
//! single-instance lock, Win32 borderless styling + ITaskbarList3 thumbnail buttons,
//! WinRT SMTC media controls, tray icon, native file/folder dialogs, and Edge WebView2 login dialogs.

pub mod accent;
pub mod dialogs;
pub mod error;
pub mod identity;
pub mod smtc;
pub mod tray;
pub mod webview;
pub mod window_frame;

pub use accent::{
    MatugenColorScheme, MatugenPalette, default_matugen_path, parse_matugen_palette,
    prefers_dark_mode, read_windows_accent_color, spawn_matugen_watcher,
};
pub use dialogs::{pick_folder, pick_open_file, pick_save_file};
pub use error::{Result, WinError};
pub use identity::{
    DEFAULT_AUMID, SingleInstanceGuard, disable_background_throttling, register_uri_scheme,
    register_windows_identity, set_process_aumid,
};
pub use smtc::{SmtcButtonEvent, SmtcMetadataUpdate, SmtcPlaybackUpdate, WindowsSmtcController};
pub use tray::{AppTray, TrayCommand};
pub use webview::{
    BotGuardWebViewHost, WebLoginResult, WebLoginTarget, open_login_dialog, webview2_available,
};
pub use window_frame::{
    TaskbarCommand, TaskbarIcons, TaskbarThumbState, WindowsTaskbarController,
    apply_dwm_frame_styling, set_window_ico, update_dwm_dark_mode,
};
