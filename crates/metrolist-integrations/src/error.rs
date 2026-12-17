use thiserror::Error;

/// Classifies scrobble submission errors so the offline queue knows whether
/// to purge authentication, retry with backoff, or drop permanently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrobbleFailureDisposition {
    Authentication,
    Retry,
    Permanent,
}

/// Stable error categories for playlist URL/file imports matching Metrolist UI messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportErrorKey {
    Generic,
    UnsupportedUrl,
    IncompleteSource,
    UnsupportedPlaylistEntries,
    NoTracksRecognized,
    FileReadFailed,
    TooManyTracks,
    AuthRequired,
}

#[derive(Debug, Error)]
pub enum IntegrationsError {
    #[error("HTTP request error: {}", metrolist_innertube::format_reqwest_error(.0))]
    Http(#[from] reqwest::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("XML error: {0}")]
    Xml(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Protobuf codec error: {0}")]
    Protobuf(String),

    #[error("WebSocket error: {0}")]
    WebSocket(String),

    #[error("Cryptography error: {0}")]
    Crypto(String),

    #[error("Protocol error: {0}")]
    Protocol(String),

    #[error("Authentication error: {0}")]
    Auth(String),

    #[error("Cast device error: {0}")]
    Cast(String),

    #[error("InnerTube error: {0}")]
    InnerTube(#[from] metrolist_innertube::InnerTubeError),

    #[error("Database error: {0}")]
    Database(#[from] metrolist_db::DbError),

    #[error("Scrobble error ({disposition:?}): {message}")]
    Scrobble {
        disposition: ScrobbleFailureDisposition,
        status_code: Option<u16>,
        retry_after_ms: Option<u64>,
        api_error_code: Option<i64>,
        message: String,
    },

    #[error("Import error ({key:?}): {message}")]
    Import {
        key: ImportErrorKey,
        message: String,
    },
}

pub type Result<T> = std::result::Result<T, IntegrationsError>;

pub(crate) fn scrobble_status_disposition(status_code: u16) -> ScrobbleFailureDisposition {
    match status_code {
        401 | 403 => ScrobbleFailureDisposition::Authentication,
        408 | 429 | 500..=599 => ScrobbleFailureDisposition::Retry,
        _ => ScrobbleFailureDisposition::Permanent,
    }
}

pub(crate) fn parse_retry_after_ms(header: Option<&str>) -> Option<u64> {
    let raw = header?.trim();
    raw.parse::<u64>()
        .ok()
        .map(|secs| secs.saturating_mul(1000))
}
