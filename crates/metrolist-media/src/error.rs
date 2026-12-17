use thiserror::Error;

#[derive(Debug, Error)]
pub enum MediaError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("HTTP error: {}", metrolist_innertube::format_reqwest_error(.0))]
    Http(#[from] reqwest::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Decode error: {0}")]
    Decode(String),
    #[error("Stream error: {0}")]
    Stream(String),
    #[error("Audio output device error: {0}")]
    Device(String),
    #[error("Invalid WebM/Opus container: {0}")]
    WebmOpus(String),
    #[error("FFmpeg error: {0}")]
    Ffmpeg(String),
    #[error("Recognition error: {0}")]
    Recognition(String),
    #[error("Resampling error: {0}")]
    Resample(String),
}

pub type Result<T> = std::result::Result<T, MediaError>;
