use thiserror::Error;

pub type Result<T> = std::result::Result<T, InnerTubeError>;

pub fn format_reqwest_error(err: &reqwest::Error) -> String {
    use std::error::Error;
    let mut out = err.to_string();
    let mut src = err.source();
    while let Some(cause) = src {
        out.push_str(": ");
        out.push_str(&cause.to_string());
        src = cause.source();
    }
    out
}

#[derive(Debug, Error)]
pub enum InnerTubeError {
    #[error("HTTP error: {}", format_reqwest_error(.0))]
    Http(#[from] reqwest::Error),

    #[error("HTTP status {status}: {message}")]
    HttpStatus { status: u16, message: String },

    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Response exceeded maximum allowed byte limit ({limit} bytes)")]
    ResponseTooLarge { limit: usize },

    #[error("Playability error ({status}): {reason}")]
    Playability { status: String, reason: String },

    #[error("Cipher / JS deobfuscation failed: {0}")]
    Cipher(String),

    #[error("SABR protocol error: {0}")]
    Sabr(String),

    #[error("Database error: {0}")]
    Database(#[from] metrolist_db::DbError),

    #[error("Invalid input or state: {0}")]
    Invalid(String),

    #[error("No playable stream found for `{video_id}`: {detail}")]
    NoPlayableStream { video_id: String, detail: String },
}
