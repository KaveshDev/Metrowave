use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("Settings error: {0}")]
    Settings(#[from] metrolist_settings::SettingsError),
    #[error("Database error: {0}")]
    Db(#[from] metrolist_db::DbError),
    #[error("InnerTube error: {0}")]
    InnerTube(#[from] metrolist_innertube::InnerTubeError),
    #[error("Lyrics error: {0}")]
    Lyrics(#[from] metrolist_lyrics::LyricsError),
    #[error("Media error: {0}")]
    Media(#[from] metrolist_media::MediaError),
    #[error("Integrations error: {0}")]
    Integrations(#[from] metrolist_integrations::IntegrationsError),
    #[error("Platform error: {0}")]
    Win(#[from] metrolist_win::WinError),
    #[error("HTTP error: {}", metrolist_innertube::format_reqwest_error(.0))]
    Http(#[from] reqwest::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Invalid input: {0}")]
    InvalidInput(String),
}
