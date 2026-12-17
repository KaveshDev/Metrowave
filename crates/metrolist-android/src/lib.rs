pub mod bridge;
pub mod dto;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use jni::JNIEnv;
use jni::objects::{JClass, JObject, JShortArray, JString};
use jni::sys::{jboolean, jint, jlong};
use metrolist_core::{AppController, resolve_active_palette};
use metrolist_db::dao_cache::{all_cached_audio_by_kind, speed_dial_items};
use metrolist_db::dao_history::{
    clear_local_history, delete_search_history, history_album_statistics,
    history_artist_statistics, history_rows, history_song_statistics, history_totals,
    insert_search_history, search_history,
};
use metrolist_db::dao_playlist::{
    add_song_to_playlist, delete_playlist_by_id, playlist_songs, playlists, upsert_playlist,
};
use metrolist_db::dao_song::{
    downloaded_songs, library_albums, library_artists, library_songs, liked_songs,
};
use metrolist_db::models::{PlaylistEntity, now_epoch_ms};
use metrolist_innertube::models::{AccountInfo, SearchFilter, SongItem, YouTubeLocale};
use metrolist_integrations::listen_together::{
    CreateRoomPayload, JoinRoomPayload, ListenTogetherClient, ListenTogetherEvent,
    ListenTogetherMessage, PlaybackActionPayload,
};
use metrolist_media::dsp::{
    AutoEqEntry, EqualizerPreset, EqualizerProfile, fetch_autoeq_index, fetch_autoeq_profile,
    playback_normalization_gain,
};
use metrolist_media::player::MediaInput;
use metrolist_settings::keys::{
    AUDIO_BOOST_DB, AUTO_PURE_BLACK, EQUALIZER_CURRENT_PROFILE_JSON, EQUALIZER_ENABLED,
    HIDE_RECENT_SEARCHES, SPONSOR_BLOCK_ENABLED,
};
use metrolist_settings::{
    AlbumSortType, ArtistSortType, PlaylistSortType, RepeatMode, SongSortType,
};
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::bridge::{AndroidEngine, engine, get_string, init_engine, opt_string, return_jstring};
use crate::dto::{
    AlbumSummaryDto, ArtistPageDto, ArtistSummaryDto, AutoEqIndexDto, DbSongDto, EqCatalogDto,
    HistoryItemDto, InitPayloadDto, JniEnvelope, LibraryDataDto, ListenTogetherSnapshotDto,
    LtRoomDto, LyricsPayloadDto, PlaylistSummaryDto, QueueSnapshotDto, RecognitionDto,
    RecognitionMatchDto, SchemeDto, SettingsSnapshotDto, SleepTimerDto, SpeedDialDto,
    StatsPeriodDto, StreamSourceDto, SuggestionsDto,
};

fn build_settings_snapshot(ctrl: &AppController) -> SettingsSnapshotDto {
    let s = &ctrl.settings;
    let name = s.get_string_opt("accountName").filter(|v| !v.is_empty());
    let email = s.get_string_opt("accountEmail").filter(|v| !v.is_empty());
    let handle = s
        .get_string_opt("accountChannelHandle")
        .filter(|v| !v.is_empty());
    let signed_in = !s.inner_tube_cookie().trim().is_empty();
    let lb_token = s.get_string("listenBrainzToken", "");
    SettingsSnapshotDto {
        theme_mode: s.theme_mode().ordinal(),
        theme_palette_style: s.theme_palette_style().ordinal(),
        pure_black: s.auto_pure_black(),
        dynamic_theme: s.dynamic_theme(),
        audio_quality: s.get_i32("audioQuality", 0),
        audio_normalization: s.audio_normalization(),
        loudness_level: s.loudness_level().ordinal(),
        skip_silence: s.skip_silence(),
        crossfade_seconds: s.crossfade_duration() as i32,
        equalizer_enabled: s.equalizer_enabled(),
        equalizer_profile_json: s.get_string(EQUALIZER_CURRENT_PROFILE_JSON, ""),
        audio_boost_db: s.audio_boost_db(),
        lyrics_romanize: s.get_bool("lyricsRomanize", true),
        lyrics_translation_language: s.get_string("lyricsTranslationLanguage", "en"),
        lyrics_ai_provider: s.get_string("lyricsAiProvider", "Google Translate"),
        prefer_word_synced_lyrics: s.get_bool("preferWordSyncedLyrics", true),
        sponsor_block_enabled: s.sponsor_block_enabled(),
        hide_recent_searches: s.get_bool(HIDE_RECENT_SEARCHES, false),
        app_language: s.app_language(),
        content_country: s.content_country(),
        content_language: s.content_language(),
        keep_screen_on: s.get_i32("keepScreenOn", 0),
        audio_cache_max_mb: s.max_song_cache_mb(),
        song_cache_enabled: s.song_cache_enabled(),
        signed_in,
        account_name: name,
        account_email: email,
        account_channel_handle: handle,
        last_fm_username: s.get_string("lastFmUsername", ""),
        listenbrainz_token_configured: !lb_token.trim().is_empty(),
        listen_together_server: s.listen_together_server_url(),
    }
}

fn build_queue_snapshot(ctrl: &AppController) -> QueueSnapshotDto {
    let q = ctrl.queue.lock().expect("queue lock");
    QueueSnapshotDto {
        entries: q.items().to_vec(),
        current_index: q.current_index().map(|i| i as isize).unwrap_or(-1),
        repeat_mode: q.repeat_mode().ordinal(),
        is_shuffled: q.is_shuffled(),
        locked: q.is_locked(),
        can_next: q.can_next(),
        can_previous: q.can_previous(),
        source_title: q.source_title.clone(),
    }
}

fn resolve_scheme_dto(ctrl: &AppController, artwork_seed: Option<u32>) -> SchemeDto {
    let sys_accent = metrolist_win::accent::read_windows_accent_color();
    let sys_dark = metrolist_win::accent::prefers_dark_mode();
    let scheme = resolve_active_palette(&ctrl.settings, artwork_seed, None, sys_accent, sys_dark);
    SchemeDto::from(&scheme)
}

fn build_library_data(ctrl: &AppController) -> Result<LibraryDataDto, String> {
    let now = now_epoch_ms();
    let ms_7d = 7 * 24 * 3600 * 1000i64;
    let ms_30d = 30 * 24 * 3600 * 1000i64;
    ctrl.db
        .with_conn(|conn| {
            let lib = library_songs(conn, SongSortType::CREATE_DATE, true)?;
            let liked = liked_songs(conn, true)?;
            let dl = downloaded_songs(conn, SongSortType::CREATE_DATE, true)?;
            let pls = playlists(conn, PlaylistSortType::CREATE_DATE, true)?;
            let arts = library_artists(conn, ArtistSortType::NAME, false, true)?;
            let albs = library_albums(conn, AlbumSortType::CREATE_DATE, true, true)?;
            let hist = history_rows(conn, 150, 0)?;
            let dial = speed_dial_items(conn)?;

            let totals_7d = history_totals(conn, now - ms_7d, now)?;
            let songs_7d = history_song_statistics(conn, now - ms_7d, now)?;
            let arts_7d = history_artist_statistics(conn, now - ms_7d, now)?;
            let albs_7d = history_album_statistics(conn, now - ms_7d, now)?;

            let totals_30d = history_totals(conn, now - ms_30d, now)?;
            let songs_30d = history_song_statistics(conn, now - ms_30d, now)?;
            let arts_30d = history_artist_statistics(conn, now - ms_30d, now)?;
            let albs_30d = history_album_statistics(conn, now - ms_30d, now)?;

            let totals_all = history_totals(conn, 0, now)?;
            let songs_all = history_song_statistics(conn, 0, now)?;
            let arts_all = history_artist_statistics(conn, 0, now)?;
            let albs_all = history_album_statistics(conn, 0, now)?;

            let map_song = |s| DbSongDto::from_db(&s, AppController::song_item_from_db(&s));

            Ok(LibraryDataDto {
                library_songs: lib.into_iter().map(map_song).collect(),
                liked_songs: liked.into_iter().map(map_song).collect(),
                downloaded_songs: dl.into_iter().map(map_song).collect(),
                playlists: pls.iter().map(PlaylistSummaryDto::from).collect(),
                artists: arts.iter().map(ArtistSummaryDto::from).collect(),
                albums: albs.iter().map(AlbumSummaryDto::from).collect(),
                history: hist.iter().map(HistoryItemDto::from).collect(),
                speed_dial: dial.iter().map(SpeedDialDto::from).collect(),
                stats_7d: StatsPeriodDto::from_totals(totals_7d, &songs_7d, &arts_7d, &albs_7d),
                stats_30d: StatsPeriodDto::from_totals(
                    totals_30d, &songs_30d, &arts_30d, &albs_30d,
                ),
                stats_all: StatsPeriodDto::from_totals(
                    totals_all, &songs_all, &arts_all, &albs_all,
                ),
            })
        })
        .map_err(|e| e.to_string())
}

fn parse_search_filter(raw: &str) -> Option<SearchFilter> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "song" | "songs" => Some(SearchFilter::Song),
        "video" | "videos" => Some(SearchFilter::Video),
        "album" | "albums" => Some(SearchFilter::Album),
        "artist" | "artists" => Some(SearchFilter::Artist),
        "featuredplaylist" | "featured_playlist" | "featured playlists" => {
            Some(SearchFilter::FeaturedPlaylist)
        }
        "communityplaylist" | "playlist" | "playlists" | "community playlists" => {
            Some(SearchFilter::CommunityPlaylist)
        }
        "podcast" | "podcasts" => Some(SearchFilter::Podcast),
        "episode" | "episodes" => Some(SearchFilter::Episode),
        "profile" | "profiles" => Some(SearchFilter::Profile),
        _ => None,
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum QueueActionReq {
    PlayList {
        songs: Vec<SongItem>,
        #[serde(rename = "startIndex", alias = "start_index")]
        start_index: usize,
        #[serde(rename = "sourceTitle", alias = "source_title")]
        source_title: Option<String>,
        #[serde(rename = "playlistId", alias = "playlist_id")]
        playlist_id: Option<String>,
    },
    EnqueueNext {
        songs: Vec<SongItem>,
        #[serde(rename = "sourceTitle", alias = "source_title")]
        source_title: Option<String>,
    },
    EnqueueEnd {
        songs: Vec<SongItem>,
        #[serde(rename = "sourceTitle", alias = "source_title")]
        source_title: Option<String>,
    },
    JumpTo {
        index: usize,
    },
    StepNext,
    StepPrevious,
    ToggleShuffle,
    CycleRepeat,
    SetRepeatMode {
        ordinal: i32,
    },
    MoveItem {
        from: usize,
        to: usize,
    },
    RemoveAt {
        index: usize,
    },
    Clear,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum ListenTogetherReq {
    CreateRoom {
        username: String,
    },
    JoinRoom {
        #[serde(rename = "roomCode", alias = "room_code")]
        room_code: String,
        username: String,
    },
    LeaveRoom,
    SendPlay {
        #[serde(rename = "trackId", alias = "track_id")]
        track_id: String,
        #[serde(rename = "positionMs", alias = "position_ms")]
        position_ms: i64,
    },
    SendPause {
        #[serde(rename = "positionMs", alias = "position_ms")]
        position_ms: i64,
    },
    SendSeek {
        #[serde(rename = "positionMs", alias = "position_ms")]
        position_ms: i64,
    },
    Poll,
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeInit<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    context: JObject<'local>,
    files_dir: JString<'local>,
    cache_dir: JString<'local>,
    bridge_obj: JObject<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let fdir = get_string(&mut env, files_dir)?;
        let cdir = opt_string(&mut env, cache_dir).unwrap_or_default();
        let eng = init_engine(&mut env, context, &fdir, &cdir, bridge_obj)?;
        let ctrl = Arc::clone(&eng.ctrl);
        let account: Option<AccountInfo> = eng.rt.block_on(async {
            if !ctrl.settings.inner_tube_cookie().trim().is_empty() {
                ctrl.youtube.account_info().await.ok().flatten()
            } else {
                None
            }
        });
        if let Some(ref acc) = account {
            if !acc.name.is_empty() {
                ctrl.settings.set_string("accountName", &acc.name);
            }
            if let Some(ref email) = acc.email {
                ctrl.settings.set_string("accountEmail", email);
            }
            if let Some(ref h) = acc.channel_handle {
                ctrl.settings.set_string("accountChannelHandle", h);
            }
            let _ = ctrl.settings.flush();
        }
        let payload = InitPayloadDto {
            scheme: resolve_scheme_dto(&ctrl, None),
            settings: build_settings_snapshot(&ctrl),
            queue: build_queue_snapshot(&ctrl),
            account,
            recognition_supported: true,
            autoeq_cached_count: 0,
        };
        Ok(JniEnvelope::ok(payload))
    })();
    let json = match res {
        Ok(s) => s,
        Err(e) => JniEnvelope::<()>::err(e),
    };
    return_jstring(&mut env, json)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeSetThemeHints<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    accent_argb: jlong,
    dark_mode: jboolean,
    artwork_seed: jlong,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let accent = (accent_argb > 0).then_some(accent_argb as u32);
        #[cfg(target_os = "android")]
        metrolist_win::set_android_theme_hints(accent, dark_mode != 0);
        #[cfg(not(target_os = "android"))]
        let _ = (accent, dark_mode);
        let art = (artwork_seed > 0).then_some(artwork_seed as u32);
        Ok(JniEnvelope::ok(resolve_scheme_dto(&eng.ctrl, art)))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeLoadHome<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    continuation: JString<'local>,
    params: JString<'local>,
) -> JString<'local> {
    let cont = opt_string(&mut env, continuation);
    let parms = opt_string(&mut env, params);
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let page = eng
            .rt
            .block_on(eng.ctrl.load_home(cont.as_deref(), parms.as_deref()))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(page))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeLoadExplore<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let page = eng
            .rt
            .block_on(eng.ctrl.youtube.explore())
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(page))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeLoadCharts<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let page = eng
            .rt
            .block_on(eng.ctrl.youtube.charts())
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(page))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeBrowse<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    browse_id: JString<'local>,
    params: JString<'local>,
    continuation: JString<'local>,
) -> JString<'local> {
    let bid = opt_string(&mut env, browse_id);
    let parms = opt_string(&mut env, params);
    let cont = opt_string(&mut env, continuation);
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let page = if let Some(tok) = cont {
            eng.rt
                .block_on(eng.ctrl.youtube.browse_continuation(&tok))
                .map_err(|e| e.to_string())?
        } else {
            let id = bid.ok_or_else(|| "browseId required".to_string())?;
            eng.rt
                .block_on(eng.ctrl.youtube.browse(&id, parms.as_deref()))
                .map_err(|e| e.to_string())?
        };
        Ok(JniEnvelope::ok(page))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeLoadAlbum<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    album_id: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let id = get_string(&mut env, album_id)?;
        let eng = engine()?;
        let (album, songs) = eng
            .rt
            .block_on(eng.ctrl.youtube.album(&id))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(serde_json::json!({
            "album": album,
            "songs": songs,
        })))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeLoadArtist<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    artist_id: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let id = get_string(&mut env, artist_id)?;
        let eng = engine()?;
        let (subscriber_count, monthly_listeners, page) = eng
            .rt
            .block_on(eng.ctrl.youtube.artist(&id))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(ArtistPageDto {
            subscriber_count,
            monthly_listeners,
            page,
        }))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeLoadPlaylist<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    playlist_id: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let id = get_string(&mut env, playlist_id)?;
        let eng = engine()?;
        let (playlist, page) = eng
            .rt
            .block_on(eng.ctrl.youtube.playlist(&id))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(serde_json::json!({
            "playlist": playlist,
            "page": page,
        })))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeSearchSummary<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    query: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let q = get_string(&mut env, query)?;
        let eng = engine()?;
        if !q.trim().is_empty() && !eng.ctrl.settings.get_bool(HIDE_RECENT_SEARCHES, false) {
            let _ = eng
                .ctrl
                .db
                .with_conn(|c| insert_search_history(c, q.trim()));
        }
        let summary = eng
            .rt
            .block_on(eng.ctrl.youtube.search_summary(&q))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(summary))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeSearchFiltered<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    query: JString<'local>,
    filter: JString<'local>,
    continuation: JString<'local>,
) -> JString<'local> {
    let q = opt_string(&mut env, query);
    let flt = opt_string(&mut env, filter);
    let cont = opt_string(&mut env, continuation);
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let page = if let Some(tok) = cont {
            eng.rt
                .block_on(eng.ctrl.youtube.search_continuation(&tok))
                .map_err(|e| e.to_string())?
        } else {
            let query_str = q.ok_or_else(|| "query required".to_string())?;
            let parsed = flt
                .as_deref()
                .and_then(parse_search_filter)
                .unwrap_or(SearchFilter::Song);
            eng.rt
                .block_on(eng.ctrl.youtube.search_filtered(&query_str, parsed))
                .map_err(|e| e.to_string())?
        };
        Ok(JniEnvelope::ok(page))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeSearchSuggestions<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    query: JString<'local>,
) -> JString<'local> {
    let q = opt_string(&mut env, query).unwrap_or_default();
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let history = eng
            .ctrl
            .db
            .with_conn(|c| search_history(c, &q, 12))
            .unwrap_or_default()
            .into_iter()
            .map(|h| h.query)
            .collect();
        let (queries, items) = if q.trim().is_empty() {
            (Vec::new(), Vec::new())
        } else {
            eng.rt
                .block_on(eng.ctrl.youtube.search_suggestions(&q))
                .unwrap_or_default()
        };
        Ok(JniEnvelope::ok(SuggestionsDto {
            queries,
            items,
            history,
        }))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeDeleteSearchHistory<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    query: JString<'local>,
) -> JString<'local> {
    let q = opt_string(&mut env, query).unwrap_or_default();
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        eng.ctrl
            .db
            .with_conn(|c| delete_search_history(c, &q))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(true))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeResolveStream<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    song_json: JString<'local>,
    want_video: jboolean,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let raw = get_string(&mut env, song_json)?;
        let song: SongItem = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;
        let ctrl = Arc::clone(&eng.ctrl);
        let resolved = eng
            .rt
            .block_on(ctrl.resolve_playback_source(&song, want_video != 0))
            .map_err(|e| e.to_string())?;

        if let Some((url, headers, ext)) = resolved.cache_download_url.clone() {
            let bg_ctrl = Arc::clone(&ctrl);
            let bg_song = song.clone();
            let bg_mime = resolved.mime_type.clone();
            eng.rt.spawn(async move {
                let _ = bg_ctrl
                    .fetch_and_cache_stream(&bg_song, &url, &headers, &ext, bg_mime.as_deref())
                    .await;
            });
        }

        let target_gain_linear = playback_normalization_gain(
            resolved.spec.loudness_db,
            ctrl.settings.audio_normalization(),
            ctrl.settings.loudness_level(),
            resolved.spec.perceptual_loudness_db,
        );

        let dto = match resolved.spec.input {
            MediaInput::File(path) => StreamSourceDto {
                song_id: resolved.spec.id,
                uri: format!("file://{}", path.to_string_lossy()),
                headers: Vec::new(),
                is_local_file: true,
                is_hls: false,
                mime_type: resolved.mime_type,
                video_url: resolved.video_url,
                loudness_db: resolved.spec.loudness_db,
                perceptual_loudness_db: resolved.spec.perceptual_loudness_db,
                target_gain_linear,
                duration_ms_hint: resolved.spec.duration_ms_hint,
            },
            MediaInput::HttpRange { url, headers, .. } => StreamSourceDto {
                song_id: resolved.spec.id,
                uri: url,
                headers,
                is_local_file: false,
                is_hls: false,
                mime_type: resolved.mime_type,
                video_url: resolved.video_url,
                loudness_db: resolved.spec.loudness_db,
                perceptual_loudness_db: resolved.spec.perceptual_loudness_db,
                target_gain_linear,
                duration_ms_hint: resolved.spec.duration_ms_hint,
            },
            MediaInput::Hls {
                url_or_path,
                headers,
            } => StreamSourceDto {
                song_id: resolved.spec.id,
                uri: url_or_path,
                headers,
                is_local_file: false,
                is_hls: true,
                mime_type: resolved.mime_type,
                video_url: resolved.video_url,
                loudness_db: resolved.spec.loudness_db,
                perceptual_loudness_db: resolved.spec.perceptual_loudness_db,
                target_gain_linear,
                duration_ms_hint: resolved.spec.duration_ms_hint,
            },
            MediaInput::Sabr {
                bootstrap,
                prefetched,
                ext_hint,
            } => {
                // Materialize SABR into cache directory when a track exclusively serves SABR.
                let mut src = metrolist_media::stream_source::SabrMediaSource::new(
                    *bootstrap,
                    prefetched.map(|b| *b),
                )
                .map_err(|e| e.to_string())?;
                use std::io::Read;
                let mut buf = Vec::new();
                src.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                let ext = ext_hint.unwrap_or_else(|| "webm".to_string());
                let cached = ctrl
                    .song_cache
                    .store_bytes(
                        &song,
                        &buf,
                        &ext,
                        resolved.mime_type.as_deref(),
                        ctrl.settings.max_song_cache_mb(),
                    )
                    .map_err(|e| e.to_string())?;
                StreamSourceDto {
                    song_id: resolved.spec.id,
                    uri: format!("file://{}", cached.to_string_lossy()),
                    headers: Vec::new(),
                    is_local_file: true,
                    is_hls: false,
                    mime_type: resolved.mime_type,
                    video_url: resolved.video_url,
                    loudness_db: resolved.spec.loudness_db,
                    perceptual_loudness_db: resolved.spec.perceptual_loudness_db,
                    target_gain_linear,
                    duration_ms_hint: resolved.spec.duration_ms_hint,
                }
            }
            MediaInput::Bytes { data, ext_hint } => {
                let ext = ext_hint.unwrap_or_else(|| "m4a".to_string());
                let cached = ctrl
                    .song_cache
                    .store_bytes(
                        &song,
                        &data,
                        &ext,
                        resolved.mime_type.as_deref(),
                        ctrl.settings.max_song_cache_mb(),
                    )
                    .map_err(|e| e.to_string())?;
                StreamSourceDto {
                    song_id: resolved.spec.id,
                    uri: format!("file://{}", cached.to_string_lossy()),
                    headers: Vec::new(),
                    is_local_file: true,
                    is_hls: false,
                    mime_type: resolved.mime_type,
                    video_url: resolved.video_url,
                    loudness_db: resolved.spec.loudness_db,
                    perceptual_loudness_db: resolved.spec.perceptual_loudness_db,
                    target_gain_linear,
                    duration_ms_hint: resolved.spec.duration_ms_hint,
                }
            }
        };
        Ok(JniEnvelope::ok(dto))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeFetchLyrics<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    song_json: JString<'local>,
    force_refresh: jboolean,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let raw = get_string(&mut env, song_json)?;
        let song: SongItem = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;
        let found = eng
            .rt
            .block_on(eng.ctrl.fetch_or_load_lyrics(&song, force_refresh != 0))
            .map_err(|e| e.to_string())?;
        let dto = found.map(|entity| {
            let (lines, kind) = eng.ctrl.parse_and_romanize_lyrics(&entity);
            LyricsPayloadDto::from_entity(&entity, lines, kind)
        });
        Ok(JniEnvelope::ok(dto))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeTranslateLyrics<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    song_id: JString<'local>,
    lines_json: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let id = get_string(&mut env, song_id)?;
        let raw = get_string(&mut env, lines_json)?;
        let lines: Vec<String> = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;
        let translated = eng
            .rt
            .block_on(eng.ctrl.translate_lyrics_for_song(&id, &lines))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(translated))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeGetLibraryData<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        Ok(JniEnvelope::ok(build_library_data(&eng.ctrl)?))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeToggleLike<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    song_json: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let raw = get_string(&mut env, song_json)?;
        let song: SongItem = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;
        let liked = eng
            .rt
            .block_on(eng.ctrl.toggle_song_like(&song))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(serde_json::json!({ "liked": liked })))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeToggleLibrary<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    song_json: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let raw = get_string(&mut env, song_json)?;
        let song: SongItem = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;
        let in_lib = eng
            .ctrl
            .toggle_song_library(&song)
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(serde_json::json!({ "inLibrary": in_lib })))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativePlaylistAction<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    action: JString<'local>,
    playlist_id: JString<'local>,
    name_or_song_json: JString<'local>,
) -> JString<'local> {
    let act = opt_string(&mut env, action).unwrap_or_default();
    let pid = opt_string(&mut env, playlist_id).unwrap_or_default();
    let arg = opt_string(&mut env, name_or_song_json).unwrap_or_default();
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        match act.as_str() {
            "create" => {
                let id = format!("LP{}", now_epoch_ms());
                let mut pl = PlaylistEntity::new(&id, arg.trim());
                pl.is_local = true;
                pl.is_editable = true;
                pl.bookmarked_at = Some(now_epoch_ms());
                eng.ctrl
                    .db
                    .with_conn(|c| upsert_playlist(c, &pl))
                    .map_err(|e| e.to_string())?;
                let list = eng
                    .ctrl
                    .db
                    .with_conn(|c| playlists(c, PlaylistSortType::CREATE_DATE, true))
                    .map_err(|e| e.to_string())?;
                let out: Vec<_> = list.iter().map(PlaylistSummaryDto::from).collect();
                Ok(JniEnvelope::ok(out))
            }
            "delete" => {
                eng.ctrl
                    .db
                    .with_conn(|c| delete_playlist_by_id(c, &pid))
                    .map_err(|e| e.to_string())?;
                Ok(JniEnvelope::ok(true))
            }
            "addSong" => {
                let song: SongItem = serde_json::from_str(&arg).map_err(|e| e.to_string())?;
                eng.ctrl
                    .upsert_song_item(&song)
                    .map_err(|e| e.to_string())?;
                eng.ctrl
                    .db
                    .with_conn(|c| add_song_to_playlist(c, &pid, &song.id, None))
                    .map_err(|e| e.to_string())?;
                Ok(JniEnvelope::ok(true))
            }
            "songs" => {
                let rows = eng
                    .ctrl
                    .db
                    .with_conn(|c| playlist_songs(c, &pid))
                    .map_err(|e| e.to_string())?;
                let items: Vec<DbSongDto> = rows
                    .into_iter()
                    .map(|ps| {
                        DbSongDto::from_db(&ps.song, AppController::song_item_from_db(&ps.song))
                    })
                    .collect();
                Ok(JniEnvelope::ok(items))
            }
            other => Err(format!("Unknown playlist action: {other}")),
        }
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeDownloadSong<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    song_json: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let raw = get_string(&mut env, song_json)?;
        let song: SongItem = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;
        eng.ctrl
            .upsert_song_item(&song)
            .map_err(|e| e.to_string())?;
        let path = eng
            .rt
            .block_on(eng.ctrl.download_song(&song))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(serde_json::json!({
            "songId": song.id,
            "path": path.to_string_lossy(),
        })))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeDeleteDownload<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    song_id: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let id = get_string(&mut env, song_id)?;
        let eng = engine()?;
        eng.ctrl
            .downloads
            .remove_download(&id)
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(true))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeRecordPlay<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    song_json: JString<'local>,
    played_ms: jlong,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let raw = get_string(&mut env, song_json)?;
        let song: SongItem = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;
        eng.rt
            .block_on(eng.ctrl.record_play_and_scrobble(&song, played_ms.max(0)));
        Ok(JniEnvelope::ok(true))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeQueueAction<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    action_json: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let raw = get_string(&mut env, action_json)?;
        let req: QueueActionReq = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;
        let legacy_shuffle = eng.ctrl.settings.use_legacy_shuffle();
        {
            let mut q = eng.ctrl.queue.lock().expect("queue lock");
            match req {
                QueueActionReq::PlayList {
                    songs,
                    start_index,
                    source_title,
                    playlist_id,
                } => q.play_list(songs, start_index, source_title, playlist_id),
                QueueActionReq::EnqueueNext {
                    songs,
                    source_title,
                } => q.enqueue_next(songs, source_title),
                QueueActionReq::EnqueueEnd {
                    songs,
                    source_title,
                } => q.enqueue_end(songs, source_title),
                QueueActionReq::JumpTo { index } => {
                    q.jump_to(index);
                }
                QueueActionReq::StepNext => {
                    q.step_next();
                }
                QueueActionReq::StepPrevious => {
                    q.step_previous();
                }
                QueueActionReq::ToggleShuffle => q.toggle_shuffle(legacy_shuffle),
                QueueActionReq::CycleRepeat => {
                    q.cycle_repeat();
                }
                QueueActionReq::SetRepeatMode { ordinal } => {
                    if let Some(m) = RepeatMode::from_ordinal(ordinal) {
                        q.set_repeat_mode(m);
                    }
                }
                QueueActionReq::MoveItem { from, to } => q.move_item(from, to),
                QueueActionReq::RemoveAt { index } => {
                    q.remove_at(index);
                }
                QueueActionReq::Clear => q.clear(),
            }
        }
        let _ = eng.ctrl.save_queue();
        Ok(JniEnvelope::ok(build_queue_snapshot(&eng.ctrl)))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeSleepTimer<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    action: JString<'local>,
    minutes: jlong,
) -> JString<'local> {
    let act = opt_string(&mut env, action).unwrap_or_else(|| "status".into());
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let mut t = eng.ctrl.sleep_timer.lock().expect("sleep timer");
        match act.as_str() {
            "start" => t.start_minutes(minutes.max(1) as u64),
            "endOfSong" => t.start_end_of_song(),
            "cancel" => t.cancel(),
            _ => {}
        }
        Ok(JniEnvelope::ok(SleepTimerDto {
            active: t.is_active(),
            stop_on_song_end: t.stop_on_song_end(),
            remaining_seconds: t.remaining().map(|d| d.as_secs()),
        }))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeGetPalette<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    artwork_url: JString<'local>,
) -> JString<'local> {
    let url = opt_string(&mut env, artwork_url);
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let seed = if let Some(u) = url {
            let stub_song = SongItem {
                id: String::new(),
                title: String::new(),
                custom_title: None,
                custom_artist: None,
                thumbnail: Some(u),
                artists: Vec::new(),
                album: None,
                duration: None,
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
            eng.rt.block_on(eng.ctrl.extract_seed_for_song(&stub_song))
        } else {
            None
        };
        Ok(JniEnvelope::ok(resolve_scheme_dto(&eng.ctrl, seed)))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeGetEqCatalog<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let presets: Vec<EqualizerProfile> = EqualizerPreset::ALL
            .iter()
            .map(|p| p.to_profile())
            .collect();
        Ok(JniEnvelope::ok(EqCatalogDto {
            presets,
            active_enabled: eng.ctrl.settings.equalizer_enabled(),
            active_profile_json: eng
                .ctrl
                .settings
                .get_string(EQUALIZER_CURRENT_PROFILE_JSON, ""),
        }))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeFetchAutoEqIndex<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let entries = eng
            .rt
            .block_on(fetch_autoeq_index(&eng.ctrl.http))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(AutoEqIndexDto { entries }))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeFetchAutoEqProfile<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    entry_json: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let raw = get_string(&mut env, entry_json)?;
        let entry: AutoEqEntry = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;
        let profile = eng
            .rt
            .block_on(fetch_autoeq_profile(&eng.ctrl.http, &entry))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(profile))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeRecognizePcm16<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    samples: JShortArray<'local>,
    sample_rate: jint,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let len = env.get_array_length(&samples).map_err(|e| e.to_string())? as usize;
        let mut buf = vec![0i16; len];
        env.get_short_array_region(&samples, 0, &mut buf)
            .map_err(|e| e.to_string())?;
        let mono_16k = metrolist_media::shazam::resample_pcm16_to_16khz(
            &buf,
            1,
            sample_rate.max(8_000) as u32,
        );
        let sig = metrolist_media::shazam::shazam_signature_from_slice(&mono_16k);
        let dur_ms = (mono_16k.len() as i64 * 1000) / 16_000;
        let locale = YouTubeLocale::resolve(
            &eng.ctrl.settings.content_country(),
            &eng.ctrl.settings.content_language(),
        );
        let found = eng
            .rt
            .block_on(eng.ctrl.shazam.recognize(&sig, dur_ms, &locale))
            .map_err(|e| e.to_string())?;
        Ok(JniEnvelope::ok(RecognitionDto {
            match_found: Some(RecognitionMatchDto::from(found)),
        }))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeGetSponsorBlock<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    song_json: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let raw = get_string(&mut env, song_json)?;
        let song: SongItem = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;
        let enabled = eng.ctrl.settings.sponsor_block_enabled();
        let segs = eng
            .rt
            .block_on(eng.ctrl.sponsorblock.segments(Some(&song), enabled));
        let pairs: Vec<(i64, i64)> = segs.into_iter().map(|s| (s.start_ms, s.end_ms)).collect();
        Ok(JniEnvelope::ok(pairs))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeUpdateSetting<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    key: JString<'local>,
    kind: JString<'local>,
    value: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let k = get_string(&mut env, key)?;
        let kd = get_string(&mut env, kind)?;
        let v = get_string(&mut env, value)?;
        let eng = engine()?;
        let s = &eng.ctrl.settings;
        match kd.as_str() {
            "bool" => s.set_bool(&k, v == "true" || v == "1"),
            "i32" => s.set_i32(&k, v.parse::<i32>().map_err(|e| e.to_string())?),
            "f32" => s.set_f32(&k, v.parse::<f32>().map_err(|e| e.to_string())?),
            _ => s.set_string(&k, v),
        }
        let _ = s.flush();
        eng.ctrl.sync_settings_to_innertube_and_player();
        if k == HIDE_RECENT_SEARCHES && s.get_bool(HIDE_RECENT_SEARCHES, false) {
            // Leave existing entries intact unless cleared explicitly.
        } else if k == EQUALIZER_ENABLED
            || k == EQUALIZER_CURRENT_PROFILE_JSON
            || k == AUDIO_BOOST_DB
            || k == SPONSOR_BLOCK_ENABLED
            || k == AUTO_PURE_BLACK
        {
            // Synced cleanly into controller settings snapshot.
        }
        Ok(JniEnvelope::ok(build_settings_snapshot(&eng.ctrl)))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeSyncCookies<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    cookie_header: JString<'local>,
    visitor_data: JString<'local>,
    data_sync_id: JString<'local>,
    auth_user: JString<'local>,
) -> JString<'local> {
    let cookie = opt_string(&mut env, cookie_header).unwrap_or_default();
    let vis = opt_string(&mut env, visitor_data).unwrap_or_default();
    let dsid = opt_string(&mut env, data_sync_id).unwrap_or_default();
    let au = opt_string(&mut env, auth_user).unwrap_or_else(|| "0".into());
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        let s = &eng.ctrl.settings;
        s.set_string("innerTubeCookie", &cookie);
        if !vis.is_empty() {
            s.set_string("visitorData", &vis);
        }
        if !dsid.is_empty() {
            s.set_string("dataSyncId", &dsid);
        }
        s.set_string("innerTubeAuthUser", &au);
        if cookie.is_empty() {
            s.remove("accountName");
            s.remove("accountEmail");
            s.remove("accountChannelHandle");
        }
        let _ = s.flush();
        eng.ctrl.sync_settings_to_innertube_and_player();
        let account: Option<AccountInfo> = if cookie.is_empty() {
            None
        } else {
            eng.rt
                .block_on(eng.ctrl.youtube.account_info())
                .ok()
                .flatten()
        };
        if let Some(ref acc) = account {
            if !acc.name.is_empty() {
                s.set_string("accountName", &acc.name);
            }
            if let Some(ref e) = acc.email {
                s.set_string("accountEmail", e);
            }
            if let Some(ref h) = acc.channel_handle {
                s.set_string("accountChannelHandle", h);
            }
            let _ = s.flush();
        }
        Ok(JniEnvelope::ok(serde_json::json!({
            "settings": build_settings_snapshot(&eng.ctrl),
            "account": account,
        })))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeMaintenance<'local>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    action: JString<'local>,
    path_arg: JString<'local>,
) -> JString<'local> {
    let act = opt_string(&mut env, action).unwrap_or_default();
    let path_str = opt_string(&mut env, path_arg).unwrap_or_default();
    let res = (|| -> Result<String, String> {
        let eng = engine()?;
        match act.as_str() {
            "clearHistory" => {
                eng.ctrl
                    .db
                    .with_conn(clear_local_history)
                    .map_err(|e| e.to_string())?;
                Ok(JniEnvelope::ok(true))
            }
            "clearSongCache" => {
                let entries = eng
                    .ctrl
                    .db
                    .with_conn(|c| all_cached_audio_by_kind(c, "cache"))
                    .unwrap_or_default();
                for e in entries {
                    let _ = fs::remove_file(&e.file_path);
                    let _ = eng
                        .ctrl
                        .db
                        .with_conn(|c| metrolist_db::dao_cache::delete_cached_audio(c, &e.song_id));
                }
                Ok(JniEnvelope::ok(true))
            }
            "exportBackup" => {
                eng.ctrl
                    .export_backup_to(Path::new(&path_str))
                    .map_err(|e| e.to_string())?;
                Ok(JniEnvelope::ok(true))
            }
            "importBackup" => {
                eng.ctrl
                    .stage_backup_restore(Path::new(&path_str))
                    .map_err(|e| e.to_string())?;
                Ok(JniEnvelope::ok(true))
            }
            other => Err(format!("Unknown maintenance action: {other}")),
        }
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeListenTogether<
    'local,
>(
    mut env: JNIEnv<'local>,
    _cls: JClass<'local>,
    req_json: JString<'local>,
) -> JString<'local> {
    let res = (|| -> Result<String, String> {
        let raw = get_string(&mut env, req_json)?;
        let req: ListenTogetherReq = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let eng = engine()?;

        let ensure_connected = || -> Result<Arc<ListenTogetherClient>, String> {
            let mut guard = eng.lt_client.lock().expect("lt client");
            if let Some(c) = guard.as_ref() {
                return Ok(Arc::clone(c));
            }
            let url = eng.ctrl.settings.listen_together_server_url();
            let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<ListenTogetherEvent>();
            let client = eng
                .rt
                .block_on(ListenTogetherClient::connect(&url, "0.1.0", ev_tx))
                .map_err(|e| e.to_string())?;
            let arc = Arc::new(client);
            *guard = Some(Arc::clone(&arc));

            let ev_buf = Arc::clone(&eng.lt_events);
            eng.rt.spawn(async move {
                while let Some(ev) = ev_rx.recv().await {
                    let msg_txt = match ev {
                        ListenTogetherEvent::Connected => "Connected".to_string(),
                        ListenTogetherEvent::Disconnected(reason) => {
                            format!("Disconnected: {reason}")
                        }
                        ListenTogetherEvent::Message { message, .. } => match *message {
                            ListenTogetherMessage::RoomCreated(p) => {
                                if let Some(eng_ref) = ENGINE_OPT() {
                                    *eng_ref.lt_room.lock().expect("lt_room") =
                                        Some(metrolist_integrations::listen_together::RoomState {
                                            room_code: p.room_code.clone(),
                                            host_id: p.user_id,
                                            users: Vec::new(),
                                            current_track: None,
                                            is_playing: false,
                                            position: 0,
                                            last_update: 0,
                                            volume: 1.0,
                                            queue: Vec::new(),
                                            revision: 0,
                                            queue_title: String::new(),
                                        });
                                }
                                format!("Room {} created", p.room_code)
                            }
                            ListenTogetherMessage::JoinApproved(p) => {
                                if let Some(eng_ref) = ENGINE_OPT() {
                                    *eng_ref.lt_room.lock().expect("lt_room") = p.state;
                                }
                                format!("Joined room {}", p.room_code)
                            }
                            ListenTogetherMessage::UserJoined(u) => {
                                format!("{} joined", u.username)
                            }
                            ListenTogetherMessage::UserLeft(u) => format!("{} left", u.username),
                            ListenTogetherMessage::Error(e) => format!("Error: {}", e.message),
                            _ => "Event received".to_string(),
                        },
                    };
                    let mut q = ev_buf.lock().expect("lt_events");
                    if q.len() >= 24 {
                        q.pop_front();
                    }
                    q.push_back(msg_txt);
                }
            });
            Ok(arc)
        };

        match req {
            ListenTogetherReq::CreateRoom { username } => {
                let c = ensure_connected()?;
                eng.rt
                    .block_on(c.send(
                        &ListenTogetherMessage::CreateRoom(CreateRoomPayload { username }),
                        1,
                    ))
                    .map_err(|e| e.to_string())?;
            }
            ListenTogetherReq::JoinRoom {
                room_code,
                username,
            } => {
                let c = ensure_connected()?;
                eng.rt
                    .block_on(c.send(
                        &ListenTogetherMessage::JoinRoom(JoinRoomPayload {
                            room_code,
                            username,
                        }),
                        2,
                    ))
                    .map_err(|e| e.to_string())?;
            }
            ListenTogetherReq::LeaveRoom => {
                let c_opt = eng.lt_client.lock().expect("lt client").take();
                if let Some(c) = c_opt {
                    let _ = eng
                        .rt
                        .block_on(c.send(&ListenTogetherMessage::LeaveRoom, 3));
                    c.close();
                }
                *eng.lt_room.lock().expect("lt_room") = None;
            }
            ListenTogetherReq::SendPlay {
                track_id,
                position_ms,
            } => {
                if let Some(c) = eng.lt_client.lock().expect("lt client").as_ref().cloned() {
                    eng.rt
                        .block_on(c.send(
                            &ListenTogetherMessage::PlaybackAction(PlaybackActionPayload {
                                action: "play".into(),
                                track_id,
                                position: position_ms,
                                track_info: None,
                                insert_next: false,
                                queue: Vec::new(),
                                queue_title: String::new(),
                                volume: 1.0,
                                server_time: 0,
                                revision: 0,
                                captured_at_server_time: 0,
                                replace_queue: false,
                                origin_user_id: String::new(),
                                host_sequence: 0,
                            }),
                            4,
                        ))
                        .map_err(|e| e.to_string())?;
                }
            }
            ListenTogetherReq::SendPause { position_ms } => {
                if let Some(c) = eng.lt_client.lock().expect("lt client").as_ref().cloned() {
                    eng.rt
                        .block_on(c.send(
                            &ListenTogetherMessage::PlaybackAction(PlaybackActionPayload {
                                action: "pause".into(),
                                track_id: String::new(),
                                position: position_ms,
                                track_info: None,
                                insert_next: false,
                                queue: Vec::new(),
                                queue_title: String::new(),
                                volume: 1.0,
                                server_time: 0,
                                revision: 0,
                                captured_at_server_time: 0,
                                replace_queue: false,
                                origin_user_id: String::new(),
                                host_sequence: 0,
                            }),
                            5,
                        ))
                        .map_err(|e| e.to_string())?;
                }
            }
            ListenTogetherReq::SendSeek { position_ms } => {
                if let Some(c) = eng.lt_client.lock().expect("lt client").as_ref().cloned() {
                    eng.rt
                        .block_on(c.send(
                            &ListenTogetherMessage::PlaybackAction(PlaybackActionPayload {
                                action: "seek".into(),
                                track_id: String::new(),
                                position: position_ms,
                                track_info: None,
                                insert_next: false,
                                queue: Vec::new(),
                                queue_title: String::new(),
                                volume: 1.0,
                                server_time: 0,
                                revision: 0,
                                captured_at_server_time: 0,
                                replace_queue: false,
                                origin_user_id: String::new(),
                                host_sequence: 0,
                            }),
                            6,
                        ))
                        .map_err(|e| e.to_string())?;
                }
            }
            ListenTogetherReq::Poll => {}
        }

        let connected = eng.lt_client.lock().expect("lt client").is_some();
        let room = eng
            .lt_room
            .lock()
            .expect("lt_room")
            .as_ref()
            .map(LtRoomDto::from);
        let events: Vec<String> = eng
            .lt_events
            .lock()
            .expect("lt_events")
            .iter()
            .cloned()
            .collect();
        Ok(JniEnvelope::ok(ListenTogetherSnapshotDto {
            connected,
            room,
            events,
        }))
    })();
    return_jstring(&mut env, res.unwrap_or_else(JniEnvelope::<()>::err))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_kavesh_metrowave_bridge_NativeEngine_nativeShutdown(
    _env: JNIEnv<'_>,
    _cls: JClass<'_>,
) {
    if let Ok(eng) = engine() {
        eng.ctrl.clean_shutdown();
    }
}

#[allow(non_snake_case)]
fn ENGINE_OPT() -> Option<&'static AndroidEngine> {
    engine().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_formats_ok_and_error_cleanly() {
        let ok_json = JniEnvelope::ok(serde_json::json!({"liked": true}));
        assert!(ok_json.contains("\"ok\":true"));
        assert!(ok_json.contains("\"liked\":true"));

        let err_json = JniEnvelope::<()>::err("boom");
        assert!(err_json.contains("\"ok\":false"));
        assert!(err_json.contains("\"error\":\"boom\""));
    }

    #[test]
    fn parse_search_filter_maps_expected_tabs() {
        assert_eq!(parse_search_filter("songs"), Some(SearchFilter::Song));
        assert_eq!(parse_search_filter("videos"), Some(SearchFilter::Video));
        assert_eq!(
            parse_search_filter("featured_playlist"),
            Some(SearchFilter::FeaturedPlaylist)
        );
        assert_eq!(parse_search_filter("unknown"), None);
    }

    #[test]
    fn queue_and_listen_together_reqs_accept_kotlin_camel_case() {
        let play_json = r#"{"action":"playList","songs":[],"startIndex":0,"sourceTitle":"Search"}"#;
        let parsed: QueueActionReq =
            serde_json::from_str(play_json).expect("camelCase playList must deserialize");
        match parsed {
            QueueActionReq::PlayList {
                start_index,
                source_title,
                ..
            } => {
                assert_eq!(start_index, 0);
                assert_eq!(source_title.as_deref(), Some("Search"));
            }
            _ => panic!("expected PlayList"),
        }

        let enq_json = r#"{"action":"enqueueNext","songs":[],"sourceTitle":"Home"}"#;
        assert!(serde_json::from_str::<QueueActionReq>(enq_json).is_ok());

        let join_json = r#"{"action":"joinRoom","roomCode":"ABCD","username":"raj"}"#;
        assert!(serde_json::from_str::<ListenTogetherReq>(join_json).is_ok());

        let play_lt_json = r#"{"action":"sendPlay","trackId":"abc123","positionMs":1200}"#;
        assert!(serde_json::from_str::<ListenTogetherReq>(play_lt_json).is_ok());
    }
}
