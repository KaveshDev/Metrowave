use thiserror::Error;

pub type Result<T> = std::result::Result<T, LyricsError>;

#[derive(Debug, Error)]
pub enum LyricsError {
    #[error("HTTP error: {}", metrolist_innertube::format_reqwest_error(.0))]
    Http(#[from] reqwest::Error),

    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("XML parse error: {0}")]
    Xml(#[from] quick_xml::Error),

    #[error("InnerTube error: {0}")]
    InnerTube(#[from] metrolist_innertube::InnerTubeError),

    #[error("Lyrics parse/validation error: {0}")]
    Invalid(String),
}
