use thiserror::Error;

pub type Result<T> = std::result::Result<T, DbError>;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("Settings error: {0}")]
    Settings(#[from] metrolist_settings::SettingsError),

    #[error("Database version {found} is newer than supported version {supported}")]
    DatabaseDowngrade { found: i32, supported: i32 },

    #[error("Invalid backup or database state: {0}")]
    InvalidData(String),

    #[error("Unsupported foreign library backup")]
    UnsupportedForeignLibrary,
}
