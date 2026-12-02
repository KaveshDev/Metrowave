use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

/// Current UTC timestamp in milliseconds since Unix epoch.
pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Converts Unix epoch milliseconds to `(year, month_1_12, day_1_31)` in UTC.
pub fn utc_ymd_from_ms(ms: i64) -> (i32, u32, u32) {
    let days = ms.div_euclid(86_400_000);
    // Howard Hinnant civil_from_days algorithm (exact proleptic Gregorian).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
    (year, m as u32, d as u32)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongEntity {
    pub id: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub custom_artist: Option<String>,
    pub duration: i32,
    pub thumbnail_url: Option<String>,
    pub album_id: Option<String>,
    pub album_name: Option<String>,
    pub explicit: bool,
    pub year: Option<i32>,
    pub date: Option<i64>,
    pub date_modified: Option<i64>,
    pub liked: bool,
    pub liked_date: Option<i64>,
    pub total_play_time: i64,
    pub in_library: Option<i64>,
    pub date_download: Option<i64>,
    pub is_local: bool,
    pub library_add_token: Option<String>,
    pub library_remove_token: Option<String>,
    pub lyrics_offset: i32,
    pub romanize_lyrics: bool,
    pub is_downloaded: bool,
    pub is_uploaded: bool,
    pub is_video: bool,
    pub is_episode: bool,
    pub playback_position: Option<i64>,
    pub upload_entity_id: Option<String>,
    pub is_cached: bool,
    pub explicitness: Option<bool>,
    pub is_unavailable: bool,
}

impl SongEntity {
    /// Creates a new `SongEntity` with schema-matching defaults.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            custom_title: None,
            custom_artist: None,
            duration: -1,
            thumbnail_url: None,
            album_id: None,
            album_name: None,
            explicit: false,
            year: None,
            date: None,
            date_modified: None,
            liked: false,
            liked_date: None,
            total_play_time: 0,
            in_library: None,
            date_download: None,
            is_local: false,
            library_add_token: None,
            library_remove_token: None,
            lyrics_offset: 0,
            romanize_lyrics: true,
            is_downloaded: false,
            is_uploaded: false,
            is_video: false,
            is_episode: false,
            playback_position: None,
            upload_entity_id: None,
            is_cached: false,
            explicitness: None,
            is_unavailable: false,
        }
    }

    /// Display title respecting user's custom title override.
    pub fn display_title(&self) -> &str {
        self.custom_title
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.title)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistEntity {
    pub id: String,
    pub name: String,
    pub thumbnail_url: Option<String>,
    pub channel_id: Option<String>,
    pub last_update_time: i64,
    pub bookmarked_at: Option<i64>,
    pub is_local: bool,
    pub is_podcast_channel: bool,
}

impl ArtistEntity {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            thumbnail_url: None,
            channel_id: None,
            last_update_time: now_epoch_ms(),
            bookmarked_at: None,
            is_local: false,
            is_podcast_channel: false,
        }
    }

    pub fn is_youtube_artist(&self) -> bool {
        self.id.starts_with("UC")
            || self
                .id
                .starts_with("FEmusic_library_privately_owned_artist")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumEntity {
    pub id: String,
    pub playlist_id: Option<String>,
    pub title: String,
    pub year: Option<i32>,
    pub thumbnail_url: Option<String>,
    pub theme_color: Option<i32>,
    pub song_count: i32,
    pub duration: i32,
    pub explicit: bool,
    pub last_update_time: i64,
    pub bookmarked_at: Option<i64>,
    pub liked_date: Option<i64>,
    pub in_library: Option<i64>,
    pub is_local: bool,
    pub is_uploaded: bool,
    pub description: Option<String>,
    pub other_versions: Option<String>,
    pub tracks_complete: Option<bool>,
}

impl AlbumEntity {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            playlist_id: None,
            title: title.into(),
            year: None,
            thumbnail_url: None,
            theme_color: None,
            song_count: 0,
            duration: 0,
            explicit: false,
            last_update_time: now_epoch_ms(),
            bookmarked_at: None,
            liked_date: None,
            in_library: None,
            is_local: false,
            is_uploaded: false,
            description: None,
            other_versions: None,
            tracks_complete: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEntity {
    pub id: String,
    pub name: String,
    pub browse_id: Option<String>,
    pub created_at: Option<i64>,
    pub last_update_time: Option<i64>,
    pub is_editable: bool,
    pub bookmarked_at: Option<i64>,
    pub remote_song_count: Option<i32>,
    pub play_endpoint_params: Option<String>,
    pub thumbnail_url: Option<String>,
    pub shuffle_endpoint_params: Option<String>,
    pub radio_endpoint_params: Option<String>,
    pub is_local: bool,
    pub is_auto_sync: bool,
    pub description: Option<String>,
    pub custom_thumbnail_url: Option<String>,
    pub remote_header: Option<String>,
}

impl PlaylistEntity {
    pub const LIKED_PLAYLIST_ID: &str = "LP_LIKED";
    pub const DOWNLOADED_PLAYLIST_ID: &str = "LP_DOWNLOADED";
    pub const WEEKLY_MOST_PLAYLIST_ID: &str = "LP_WEEKLY_MOST";
    pub const MONTHLY_MOST_PLAYLIST_ID: &str = "LP_MONTHLY_MOST";

    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        let now = now_epoch_ms();
        Self {
            id: id.into(),
            name: name.into(),
            browse_id: None,
            created_at: Some(now),
            last_update_time: Some(now),
            is_editable: true,
            bookmarked_at: Some(now),
            remote_song_count: None,
            play_endpoint_params: None,
            thumbnail_url: None,
            shuffle_endpoint_params: None,
            radio_endpoint_params: None,
            is_local: false,
            is_auto_sync: false,
            description: None,
            custom_thumbnail_url: None,
            remote_header: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongArtistMap {
    pub song_id: String,
    pub artist_id: String,
    pub position: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongAlbumMap {
    pub song_id: String,
    pub album_id: String,
    pub index: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumArtistMap {
    pub album_id: String,
    pub artist_id: String,
    pub order: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSongMap {
    pub id: i64,
    pub playlist_id: String,
    pub song_id: String,
    pub position: i32,
    pub set_video_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportTrackMatch {
    pub playlist_id: String,
    pub provider: String,
    pub track_key: String,
    pub song_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHistory {
    pub id: i64,
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormatEntity {
    pub id: String,
    pub itag: i32,
    pub mime_type: String,
    pub codecs: String,
    pub bitrate: i32,
    pub sample_rate: Option<i32>,
    pub content_length: i64,
    pub loudness_db: Option<f64>,
    pub perceptual_loudness_db: Option<f64>,
    pub playback_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsEntity {
    pub id: String,
    pub lyrics: String,
    pub provider: String,
    pub translated_lyrics: String,
    pub translation_language: String,
    pub translation_mode: String,
    pub translation_source_hash: String,
    pub translation_config_key: String,
    pub translation_not_needed: bool,
    pub offset_ms: i32,
    pub is_user_selected: bool,
    pub is_legacy_protected: bool,
    pub user_lyrics: Option<String>,
    pub user_lyrics_draft: Option<String>,
    pub stashed_user_lyrics: Option<String>,
    pub stashed_user_lyrics_draft: Option<String>,
    pub miss_lookup_key: Option<String>,
    pub miss_expires_at: Option<i64>,
}

impl LyricsEntity {
    pub const LYRICS_NOT_FOUND: &str = "LYRICS_NOT_FOUND_V2";

    pub fn new(
        id: impl Into<String>,
        lyrics: impl Into<String>,
        provider: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            lyrics: lyrics.into(),
            provider: provider.into(),
            translated_lyrics: String::new(),
            translation_language: String::new(),
            translation_mode: String::new(),
            translation_source_hash: String::new(),
            translation_config_key: String::new(),
            translation_not_needed: false,
            offset_ms: 0,
            is_user_selected: false,
            is_legacy_protected: false,
            user_lyrics: None,
            user_lyrics_draft: None,
            stashed_user_lyrics: None,
            stashed_user_lyrics_draft: None,
            miss_lookup_key: None,
            miss_expires_at: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: i64,
    pub song_id: String,
    pub timestamp: i64,
    pub play_time: i64,
    pub play_time_known: bool,
    pub source: String,
    pub remote_feedback_token: Option<String>,
    pub remote_synced: bool,
    pub remote_date_label: Option<String>,
    pub remote_account_key: Option<String>,
    pub remote_order: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistorySnapshot {
    pub event_id: i64,
    pub title: String,
    pub artists: String,
    pub album: Option<String>,
    pub duration: Option<i64>,
    pub thumbnail_url: Option<String>,
    pub remote_feedback_token: Option<String>,
    pub artist_names_json: Option<String>,
    pub album_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryStatExclusion {
    pub kind: String,
    pub value: String,
    pub encoded_value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryProvenance {
    pub source: String,
    pub legacy_id: i64,
    pub song_id: String,
    pub played_at: i64,
    pub remote_feedback_token: Option<String>,
    pub event_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedSongMap {
    pub id: i64,
    pub song_id: String,
    pub related_song_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetVideoIdEntity {
    pub video_id: String,
    pub set_video_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayCountEntity {
    pub song: String,
    pub year: i32,
    pub month: i32,
    pub count: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecognitionHistory {
    pub id: i64,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover_art_url: Option<String>,
    pub cover_art_hq_url: Option<String>,
    pub genre: Option<String>,
    pub release_date: Option<String>,
    pub label: Option<String>,
    pub shazam_url: Option<String>,
    pub apple_music_url: Option<String>,
    pub spotify_url: Option<String>,
    pub isrc: Option<String>,
    pub youtube_video_id: Option<String>,
    pub recognized_at: i64,
    pub liked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedDialItem {
    pub id: String,
    pub secondary_id: Option<String>,
    pub title: String,
    pub subtitle: Option<String>,
    pub subtitle_ids: Option<String>,
    pub thumbnail_url: Option<String>,
    pub r#type: String,
    pub explicit: bool,
    pub index: i32,
    pub create_date: i64,
    pub album_id: Option<String>,
    pub album_name: Option<String>,
    pub music_video_type: Option<String>,
    pub explicitness: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PodcastEntity {
    pub id: String,
    pub title: String,
    pub author: Option<String>,
    pub thumbnail_url: Option<String>,
    pub channel_id: Option<String>,
    pub bookmarked_at: Option<i64>,
    pub last_update_time: i64,
    pub library_add_token: Option<String>,
    pub library_remove_token: Option<String>,
}

pub const KIND_CACHE: &str = "CACHE";
pub const KIND_DOWNLOAD: &str = "DOWNLOAD";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedAudioEntity {
    pub song_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub thumbnail_url: Option<String>,
    pub file_path: String,
    pub mime_type: Option<String>,
    pub file_size: i64,
    pub cached_at: i64,
    pub last_accessed_at: i64,
    pub cache_location: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingScrobble {
    pub id: String,
    pub provider: String,
    pub account: String,
    pub track: String,
    pub artist: String,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub duration: Option<i32>,
    pub timestamp: i64,
    pub attempt_count: i32,
    pub next_attempt_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub song: SongEntity,
    pub artists: Vec<ArtistEntity>,
    pub album: Option<AlbumEntity>,
    pub format: Option<FormatEntity>,
}

impl Song {
    /// Returns the preferred thumbnail URL, falling back to the linked album artwork.
    pub fn thumbnail_url(&self) -> Option<&str> {
        self.song
            .thumbnail_url
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.album
                    .as_ref()
                    .and_then(|a| a.thumbnail_url.as_deref())
                    .filter(|s| !s.is_empty())
            })
    }

    /// Display artist string respecting custom artist override.
    pub fn display_artists(&self) -> String {
        if let Some(custom) = self.song.custom_artist.as_deref().filter(|s| !s.is_empty()) {
            return custom.to_string();
        }
        self.artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    pub album: AlbumEntity,
    pub artists: Vec<ArtistEntity>,
    pub song_count: Option<i32>,
    pub time_listened: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Artist {
    pub artist: ArtistEntity,
    pub song_count: i32,
    pub time_listened: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Playlist {
    pub playlist: PlaylistEntity,
    pub song_count: i32,
    pub thumbnails: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistSong {
    pub map: PlaylistSongMap,
    pub song: Song,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredHistoryPlay {
    pub legacy_id: i64,
    pub song_id: String,
    pub title: String,
    pub artists: String,
    pub album: Option<String>,
    pub duration: Option<i64>,
    pub thumbnail_url: Option<String>,
    pub played_at: i64,
    pub source: String,
    pub remote_feedback_token: Option<String>,
    pub remote_synced: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredHistoryRow {
    pub id: i64,
    pub song_id: String,
    pub title: String,
    pub artists: String,
    pub album: Option<String>,
    pub duration: Option<i64>,
    pub thumbnail_url: Option<String>,
    pub played_at: i64,
    pub source: String,
    pub remote_feedback_token: Option<String>,
    pub play_time_ms: Option<i64>,
    pub artist_names: Option<Vec<String>>,
    pub album_id: Option<String>,
    pub remote_date_label: Option<String>,
    pub remote_order: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryTotals {
    pub play_count: i64,
    pub play_time_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryStatGroup {
    pub song_id: String,
    pub title: String,
    pub artists: String,
    pub artist_names_json: Option<String>,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub thumbnail_url: Option<String>,
    pub has_snapshot: bool,
    pub play_count: i64,
    pub play_time_ms: i64,
    pub last_played_at: i64,
    pub last_event_id: i64,
    pub duration: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryArtistStatistic {
    pub name: String,
    pub play_count: i64,
    pub play_time_ms: i64,
    pub thumbnail_url: Option<String>,
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryAlbumStatistic {
    pub name: String,
    pub artists: String,
    pub thumbnail_url: Option<String>,
    pub play_count: i64,
    pub play_time_ms: i64,
    pub id: Option<String>,
}
