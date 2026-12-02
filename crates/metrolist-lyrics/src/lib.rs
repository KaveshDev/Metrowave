pub mod error;
pub mod models;
pub mod parser;
pub mod providers;
pub mod romanizer;
pub mod translator;

pub use error::{LyricsError, Result};
pub use models::*;
pub use parser::{
    MlxBuilder, MlxParser, MlxWordInput, format_mlx_time, lrc_offset_ms, lrc_to_mlx,
    lyrics_timing_kind, parse_time_str_ms, parse_ttml_to_mlx, to_plain_text,
};
pub use providers::{LyricsClient, LyricsRequest};
pub use romanizer::{DetectedScript, LyricsRomanizer};
pub use translator::{AI_PROVIDER_PRESETS, LyricsTranslationClient, find_provider_preset};
