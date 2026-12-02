use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordTimestamp {
    pub text: String,
    pub start_time: f64,
    pub end_time: f64,
    pub has_trailing_space: bool,
    pub is_background: bool,
    pub is_line_timed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsEntry {
    pub time: i64,
    pub text: String,
    #[serde(default)]
    pub words: Option<Vec<WordTimestamp>>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub end_time: Option<i64>,
    #[serde(default)]
    pub is_background: bool,
    #[serde(default)]
    pub translated_text: Option<String>,
    #[serde(default)]
    pub romanized_text: Option<String>,
    #[serde(default)]
    pub romanized_words: Option<Vec<WordTimestamp>>,
    #[serde(default)]
    pub song_part: Option<String>,
    #[serde(default)]
    pub background_text: Option<String>,
    #[serde(default)]
    pub background_translated_text: Option<String>,
    #[serde(default)]
    pub translation_language: Option<String>,
    #[serde(default = "default_translation_mode")]
    pub translation_mode: String,
}

fn default_translation_mode() -> String {
    "Literal".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentType {
    Person,
    Group,
    Other,
}

impl AgentType {
    pub fn from_str_name(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "group" => Self::Group,
            "other" => Self::Other,
            _ => Self::Person,
        }
    }

    pub fn as_lower(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Group => "group",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub id: String,
    pub r#type: AgentType,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MlxMeta {
    pub version: String,
    pub lyric_source: Option<String>,
    pub last_fetched: Option<String>,
    pub ignore_retiming: bool,
    pub provider: Option<String>,
    pub subprovider: Option<String>,
    pub source_format: Option<String>,
    pub sync_type: Option<String>,
    pub source_id: Option<String>,
    pub curator: Option<String>,
    pub lyrics_curator: Option<String>,
    pub lyrics_curator_id: Option<String>,
    pub copyright: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MlxSong {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub youtube_id: Option<String>,
    pub songwriters: Vec<String>,
    pub album: Option<String>,
    pub duration_ms: Option<i64>,
    pub isrc: Option<String>,
    pub platform_id: Option<String>,
    pub language: Option<String>,
    pub romanization_language: Option<String>,
    pub translation_language: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MlxColors {
    pub background: Option<String>,
    pub text: Option<String>,
    pub highlight: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MlxSongPart {
    pub name: String,
    pub start_ms: i64,
    pub end_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MlxDocument {
    pub meta: MlxMeta,
    pub song: MlxSong,
    pub agents: Vec<AgentInfo>,
    pub lines: Vec<LyricsEntry>,
    pub colors: Option<MlxColors>,
    pub song_parts: Vec<MlxSongPart>,
    pub is_synced: bool,
    pub has_word_sync: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LyricsTimingKind {
    Plain = 0,
    LineSynced = 1,
    WordSynced = 2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricsWithProvider {
    pub lyrics: String,
    pub provider: String,
    pub is_complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProtocol {
    OpenAi,
    Anthropic,
    Gemini,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProviderGroup {
    Gateway,
    Direct,
    Custom,
    Service,
}

#[derive(Debug, Clone)]
pub struct AiProviderPreset {
    pub id: &'static str,
    pub group: AiProviderGroup,
    pub protocol: AiProtocol,
    pub endpoint: &'static str,
    pub default_model: &'static str,
    pub supports_oauth: bool,
    pub keyless: bool,
    pub editable_endpoint: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LyricsAiResult {
    pub translated_lines: Option<Vec<String>>,
    pub romanized_lines: Option<Vec<String>>,
}
