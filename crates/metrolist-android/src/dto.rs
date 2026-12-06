use metrolist_core::{MaterialScheme, QueueEntry};
use metrolist_db::models::{
    Album, Artist, LyricsEntity, Playlist, Song, SpeedDialItem, StoredHistoryRow,
};
use metrolist_db::{
    HistoryAlbumStatistic, HistoryArtistStatistic, HistoryStatGroup, HistoryTotals,
};
use metrolist_innertube::models::{
    AccountInfo, AlbumTiny, ArtistTiny, BrowsePageData, SongItem, YTItem,
};
use metrolist_integrations::listen_together::{RoomState, TrackInfo, UserInfo};
use metrolist_lyrics::models::{LyricsEntry, LyricsTimingKind};
use metrolist_media::dsp::{AutoEqEntry, EqualizerProfile};
use metrolist_media::shazam::RecognitionResult;
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JniEnvelope<T: Serialize> {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl<T: Serialize> JniEnvelope<T> {
    pub fn ok(data: T) -> String {
        serde_json::to_string(&Self {
            ok: true,
            data: Some(data),
            error: None,
        })
        .unwrap_or_else(|e| Self::err(format!("JSON encode failed: {e}")))
    }

    pub fn err(msg: impl Into<String>) -> String {
        serde_json::to_string(&JniEnvelope::<()> {
            ok: false,
            data: None,
            error: Some(msg.into()),
        })
        .unwrap_or_else(|_| r#"{"ok":false,"error":"Serialization error"}"#.into())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemeDto {
    pub primary: u32,
    pub on_primary: u32,
    pub primary_container: u32,
    pub on_primary_container: u32,
    pub inverse_primary: u32,
    pub secondary: u32,
    pub on_secondary: u32,
    pub secondary_container: u32,
    pub on_secondary_container: u32,
    pub tertiary: u32,
    pub on_tertiary: u32,
    pub tertiary_container: u32,
    pub on_tertiary_container: u32,
    pub background: u32,
    pub on_background: u32,
    pub surface: u32,
    pub on_surface: u32,
    pub surface_variant: u32,
    pub on_surface_variant: u32,
    pub surface_container_lowest: u32,
    pub surface_container_low: u32,
    pub surface_container: u32,
    pub surface_container_high: u32,
    pub surface_container_highest: u32,
    pub outline: u32,
    pub outline_variant: u32,
    pub error: u32,
    pub on_error: u32,
    pub is_dark: bool,
    pub pure_black: bool,
    pub source_color: u32,
}

impl From<&MaterialScheme> for SchemeDto {
    fn from(s: &MaterialScheme) -> Self {
        Self {
            primary: s.primary,
            on_primary: s.on_primary,
            primary_container: s.primary_container,
            on_primary_container: s.on_primary_container,
            inverse_primary: s.inverse_primary,
            secondary: s.secondary,
            on_secondary: s.on_secondary,
            secondary_container: s.secondary_container,
            on_secondary_container: s.on_secondary_container,
            tertiary: s.tertiary,
            on_tertiary: s.on_tertiary,
            tertiary_container: s.tertiary_container,
            on_tertiary_container: s.on_tertiary_container,
            background: s.background,
            on_background: s.on_background,
            surface: s.surface,
            on_surface: s.on_surface,
            surface_variant: s.surface_variant,
            on_surface_variant: s.on_surface_variant,
            surface_container_lowest: s.surface_container_lowest,
            surface_container_low: s.surface_container_low,
            surface_container: s.surface_container,
            surface_container_high: s.surface_container_high,
            surface_container_highest: s.surface_container_highest,
            outline: s.outline,
            outline_variant: s.outline_variant,
            error: s.error,
            on_error: s.on_error,
            is_dark: s.is_dark,
            pure_black: s.pure_black,
            source_color: s.source_color,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamSourceDto {
    pub song_id: String,
    pub uri: String,
    pub headers: Vec<(String, String)>,
    pub is_local_file: bool,
    pub is_hls: bool,
    pub mime_type: Option<String>,
    pub video_url: Option<String>,
    pub loudness_db: Option<f64>,
    pub perceptual_loudness_db: Option<f64>,
    pub target_gain_linear: f32,
    pub duration_ms_hint: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSnapshotDto {
    pub entries: Vec<QueueEntry>,
    pub current_index: isize,
    pub repeat_mode: i32,
    pub is_shuffled: bool,
    pub locked: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub source_title: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSummaryDto {
    pub id: String,
    pub name: String,
    pub browse_id: Option<String>,
    pub song_count: i32,
    pub thumbnails: Vec<String>,
    pub is_editable: bool,
    pub is_local: bool,
}

impl From<&Playlist> for PlaylistSummaryDto {
    fn from(p: &Playlist) -> Self {
        Self {
            id: p.playlist.id.clone(),
            name: p.playlist.name.clone(),
            browse_id: p.playlist.browse_id.clone(),
            song_count: p.song_count,
            thumbnails: p.thumbnails.clone(),
            is_editable: p.playlist.is_editable,
            is_local: p.playlist.is_local,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistSummaryDto {
    pub id: String,
    pub name: String,
    pub thumbnail_url: Option<String>,
    pub song_count: i32,
}

impl From<&Artist> for ArtistSummaryDto {
    fn from(a: &Artist) -> Self {
        Self {
            id: a.artist.id.clone(),
            name: a.artist.name.clone(),
            thumbnail_url: a.artist.thumbnail_url.clone(),
            song_count: a.song_count,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSummaryDto {
    pub id: String,
    pub title: String,
    pub thumbnail_url: Option<String>,
    pub year: Option<i32>,
    pub artists: String,
    pub song_count: i32,
}

impl From<&Album> for AlbumSummaryDto {
    fn from(a: &Album) -> Self {
        let artists = a
            .artists
            .iter()
            .map(|ar| ar.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        Self {
            id: a.album.id.clone(),
            title: a.album.title.clone(),
            thumbnail_url: a.album.thumbnail_url.clone(),
            year: a.album.year,
            artists,
            song_count: a.song_count.unwrap_or(a.album.song_count),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItemDto {
    pub id: i64,
    pub song_id: String,
    pub title: String,
    pub artists: String,
    pub album: Option<String>,
    pub duration: Option<i64>,
    pub thumbnail_url: Option<String>,
    pub played_at: i64,
    pub song: SongItem,
}

impl From<&StoredHistoryRow> for HistoryItemDto {
    fn from(r: &StoredHistoryRow) -> Self {
        let artists_vec = if r.artists.trim().is_empty() {
            Vec::new()
        } else {
            vec![ArtistTiny {
                id: None,
                name: r.artists.clone(),
                thumbnail: None,
            }]
        };
        let song = SongItem {
            id: r.song_id.clone(),
            title: r.title.clone(),
            custom_title: None,
            custom_artist: None,
            thumbnail: r.thumbnail_url.clone(),
            artists: artists_vec,
            album: r.album.as_ref().map(|a| AlbumTiny {
                id: r.album_id.clone(),
                name: a.clone(),
            }),
            duration: r.duration,
            is_explicit: false,
            playlist_set_video_id: None,
            endpoint_params: None,
            library_add_token: None,
            library_remove_token: None,
            music_video_type: None,
            explicitness: None,
            is_unavailable: false,
            is_uploaded: false,
            is_local: false,
            year: None,
            upload_entity_id: None,
            play_count_text: None,
            is_new: false,
            podcast_id: None,
        };
        Self {
            id: r.id,
            song_id: r.song_id.clone(),
            title: r.title.clone(),
            artists: r.artists.clone(),
            album: r.album.clone(),
            duration: r.duration,
            thumbnail_url: r.thumbnail_url.clone(),
            played_at: r.played_at,
            song,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedDialDto {
    pub id: String,
    pub item_type: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub thumbnail_url: Option<String>,
    pub explicit: bool,
}

impl From<&SpeedDialItem> for SpeedDialDto {
    fn from(s: &SpeedDialItem) -> Self {
        Self {
            id: s.id.clone(),
            item_type: s.r#type.clone(),
            title: s.title.clone(),
            subtitle: s.subtitle.clone(),
            thumbnail_url: s.thumbnail_url.clone(),
            explicit: s.explicit,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatGroupDto {
    pub id: String,
    pub title: String,
    pub artists: String,
    pub thumbnail_url: Option<String>,
    pub play_count: i64,
    pub play_time_ms: i64,
}

impl From<&HistoryStatGroup> for StatGroupDto {
    fn from(g: &HistoryStatGroup) -> Self {
        Self {
            id: g.song_id.clone(),
            title: g.title.clone(),
            artists: g.artists.clone(),
            thumbnail_url: g.thumbnail_url.clone(),
            play_count: g.play_count,
            play_time_ms: g.play_time_ms,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsPeriodDto {
    pub play_count: i64,
    pub play_time_ms: i64,
    pub top_songs: Vec<StatGroupDto>,
    pub top_artists: Vec<StatGroupDto>,
    pub top_albums: Vec<StatGroupDto>,
}

impl StatsPeriodDto {
    pub fn from_totals(
        totals: HistoryTotals,
        songs: &[HistoryStatGroup],
        artists: &[HistoryArtistStatistic],
        albums: &[HistoryAlbumStatistic],
    ) -> Self {
        Self {
            play_count: totals.play_count,
            play_time_ms: totals.play_time_ms,
            top_songs: songs.iter().take(15).map(StatGroupDto::from).collect(),
            top_artists: artists
                .iter()
                .take(15)
                .map(|a| StatGroupDto {
                    id: a.id.clone().unwrap_or_else(|| a.name.clone()),
                    title: a.name.clone(),
                    artists: String::new(),
                    thumbnail_url: a.thumbnail_url.clone(),
                    play_count: a.play_count,
                    play_time_ms: a.play_time_ms,
                })
                .collect(),
            top_albums: albums
                .iter()
                .take(15)
                .map(|a| StatGroupDto {
                    id: a.id.clone().unwrap_or_else(|| a.name.clone()),
                    title: a.name.clone(),
                    artists: a.artists.clone(),
                    thumbnail_url: a.thumbnail_url.clone(),
                    play_count: a.play_count,
                    play_time_ms: a.play_time_ms,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbSongDto {
    pub item: SongItem,
    pub liked: bool,
    pub in_library: bool,
    pub downloaded: bool,
    pub cached: bool,
    pub total_play_time_ms: i64,
}

impl DbSongDto {
    pub fn from_db(s: &Song, item: SongItem) -> Self {
        Self {
            item,
            liked: s.song.liked,
            in_library: s.song.in_library.is_some(),
            downloaded: s.song.is_downloaded,
            cached: s.song.is_cached,
            total_play_time_ms: s.song.total_play_time,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryDataDto {
    pub library_songs: Vec<DbSongDto>,
    pub liked_songs: Vec<DbSongDto>,
    pub downloaded_songs: Vec<DbSongDto>,
    pub playlists: Vec<PlaylistSummaryDto>,
    pub artists: Vec<ArtistSummaryDto>,
    pub albums: Vec<AlbumSummaryDto>,
    pub history: Vec<HistoryItemDto>,
    pub speed_dial: Vec<SpeedDialDto>,
    pub stats_7d: StatsPeriodDto,
    pub stats_30d: StatsPeriodDto,
    pub stats_all: StatsPeriodDto,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsPayloadDto {
    pub song_id: String,
    pub provider: String,
    pub offset_ms: i32,
    pub timing_kind: String,
    pub lines: Vec<LyricsEntry>,
    pub translated_lines: Vec<String>,
}

impl LyricsPayloadDto {
    pub fn from_entity(
        entity: &LyricsEntity,
        lines: Vec<LyricsEntry>,
        kind: LyricsTimingKind,
    ) -> Self {
        let timing_kind = match kind {
            LyricsTimingKind::Plain => "Plain",
            LyricsTimingKind::LineSynced => "LineSynced",
            LyricsTimingKind::WordSynced => "WordSynced",
        }
        .to_string();
        let translated_lines = if entity.translated_lyrics.trim().is_empty() {
            Vec::new()
        } else {
            entity
                .translated_lyrics
                .lines()
                .map(|s| s.to_string())
                .collect()
        };
        Self {
            song_id: entity.id.clone(),
            provider: entity.provider.clone(),
            offset_ms: entity.offset_ms,
            timing_kind,
            lines,
            translated_lines,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionsDto {
    pub queries: Vec<String>,
    pub items: Vec<YTItem>,
    pub history: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistPageDto {
    pub subscriber_count: Option<String>,
    pub monthly_listeners: Option<String>,
    pub page: BrowsePageData,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EqCatalogDto {
    pub presets: Vec<EqualizerProfile>,
    pub active_enabled: bool,
    pub active_profile_json: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepTimerDto {
    pub active: bool,
    pub stop_on_song_end: bool,
    pub remaining_seconds: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSnapshotDto {
    pub theme_mode: i32,
    pub theme_palette_style: i32,
    pub pure_black: bool,
    pub dynamic_theme: bool,
    pub audio_quality: i32,
    pub audio_normalization: bool,
    pub loudness_level: i32,
    pub skip_silence: bool,
    pub crossfade_seconds: i32,
    pub equalizer_enabled: bool,
    pub equalizer_profile_json: String,
    pub audio_boost_db: f32,
    pub lyrics_romanize: bool,
    pub lyrics_translation_language: String,
    pub lyrics_ai_provider: String,
    pub prefer_word_synced_lyrics: bool,
    pub sponsor_block_enabled: bool,
    pub hide_recent_searches: bool,
    pub app_language: String,
    pub content_country: String,
    pub content_language: String,
    pub keep_screen_on: i32,
    pub audio_cache_max_mb: i32,
    pub song_cache_enabled: bool,
    pub signed_in: bool,
    pub account_name: Option<String>,
    pub account_email: Option<String>,
    pub account_channel_handle: Option<String>,
    pub last_fm_username: String,
    pub listenbrainz_token_configured: bool,
    pub listen_together_server: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitPayloadDto {
    pub scheme: SchemeDto,
    pub settings: SettingsSnapshotDto,
    pub queue: QueueSnapshotDto,
    pub account: Option<AccountInfo>,
    pub recognition_supported: bool,
    pub autoeq_cached_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LtUserDto {
    pub user_id: String,
    pub username: String,
    pub is_host: bool,
    pub is_connected: bool,
}

impl From<&UserInfo> for LtUserDto {
    fn from(u: &UserInfo) -> Self {
        Self {
            user_id: u.user_id.clone(),
            username: u.username.clone(),
            is_host: u.is_host,
            is_connected: u.is_connected,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LtTrackDto {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: i64,
    pub thumbnail: String,
}

impl From<&TrackInfo> for LtTrackDto {
    fn from(t: &TrackInfo) -> Self {
        Self {
            id: t.id.clone(),
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            duration: t.duration,
            thumbnail: t.thumbnail.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LtRoomDto {
    pub room_code: String,
    pub host_id: String,
    pub users: Vec<LtUserDto>,
    pub current_track: Option<LtTrackDto>,
    pub is_playing: bool,
    pub position: i64,
    pub queue: Vec<LtTrackDto>,
    pub queue_title: String,
}

impl From<&RoomState> for LtRoomDto {
    fn from(r: &RoomState) -> Self {
        Self {
            room_code: r.room_code.clone(),
            host_id: r.host_id.clone(),
            users: r.users.iter().map(LtUserDto::from).collect(),
            current_track: r.current_track.as_ref().map(LtTrackDto::from),
            is_playing: r.is_playing,
            position: r.position,
            queue: r.queue.iter().map(LtTrackDto::from).collect(),
            queue_title: r.queue_title.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenTogetherSnapshotDto {
    pub connected: bool,
    pub room: Option<LtRoomDto>,
    pub events: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoEqIndexDto {
    pub entries: Vec<AutoEqEntry>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecognitionMatchDto {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover_art_url: Option<String>,
    pub youtube_video_id: Option<String>,
}

impl From<RecognitionResult> for RecognitionMatchDto {
    fn from(r: RecognitionResult) -> Self {
        Self {
            track_id: r.track_id,
            title: r.title,
            artist: r.artist,
            album: r.album,
            cover_art_url: r.cover_art_hq_url.or(r.cover_art_url),
            youtube_video_id: r.youtube_video_id,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecognitionDto {
    pub match_found: Option<RecognitionMatchDto>,
}
