use thiserror::Error;

#[derive(Debug, Error)]
pub enum WinError {
    #[cfg(windows)]
    #[error("Windows API error: {0}")]
    Windows(#[from] windows::core::Error),

    #[error("Platform error: {0}")]
    Platform(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("WebView error: {0}")]
    WebView(String),

    #[error("Tray error: {0}")]
    Tray(String),

    #[error("Palette parse error: {0}")]
    Palette(String),

    #[error("File watcher error: {0}")]
    Notify(#[from] notify::Error),
}

pub type Result<T> = std::result::Result<T, WinError>;
