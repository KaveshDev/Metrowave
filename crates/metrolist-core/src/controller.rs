use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use metrolist_db::MusicDatabase;
use metrolist_db::backup::{apply_pending_restore, export_backup, stage_restore_archive};
use metrolist_db::dao_cache::{
    due_pending_scrobbles, insert_recognition_history, upsert_pending_scrobble,
};
use metrolist_db::dao_history::record_history_play;
use metrolist_db::dao_playlist::playlists;
use metrolist_db::dao_song::{
    lyrics_by_id, upsert_album, upsert_artist, upsert_format, upsert_lyrics, upsert_song,
    upsert_song_artist_map,
};
use metrolist_db::models::{
    AlbumEntity, ArtistEntity, FormatEntity, LyricsEntity, PendingScrobble, RecognitionHistory,
    Song, SongArtistMap, SongEntity, now_epoch_ms,
};
use metrolist_innertube::extractor::StreamResolver;
use metrolist_innertube::models::{
    AudioQuality, ContentHints, HomePageData, SongItem, StreamTransport, YouTubeLocale,
};
use metrolist_innertube::{
    BotGuardJsRuntime, InnerTubeClient, PAGE_BOUND_TOKEN_ORIGIN_URL, PAGE_BOUND_TOKEN_SCRIPT,
    PAGE_BOUND_USER_AGENT, PageBoundPoTokenProvider, PoTokenProvider, YouTubeRepository,
};
use metrolist_integrations::logging::{
    AppLogWriter, FileCrashStore, LatestRelease, SessionSentinel, UpdateChecker,
};
use metrolist_integrations::scrobble::{
    DrainSummary, LastFmClient, ListenBrainzClient, ScrobbleTrackParams, flush_pending_scrobbles,
};
use metrolist_lyrics::models::LyricsTimingKind;
use metrolist_lyrics::parser::{MlxParser, lrc_offset_ms, lyrics_timing_kind};
use metrolist_lyrics::providers::{LyricsClient, LyricsRequest};
use metrolist_lyrics::romanizer::LyricsRomanizer;
use metrolist_lyrics::translator::LyricsTranslationClient;
use metrolist_media::dsp::{EqualizerConfiguration, EqualizerPreset, EqualizerProfile};
use metrolist_media::player::{MediaInput, MusicPlayer, TrackLoadSpec, capture_pcm16_16khz};
use metrolist_media::shazam::{RecognitionResult, ShazamRecognitionClient};
use metrolist_media::sponsorblock::SponsorBlockClient;
use metrolist_settings::keys::{
    APP_LANGUAGE, AUDIO_BOOST_DB, DEVTOOLS_PLAYBACK_CLIENT, EQUALIZER_CURRENT_PROFILE_JSON,
    EQUALIZER_ENABLED, LISTEN_BRAINZ_API_URL, PREFER_WORD_SYNCED_LYRICS,
};
use metrolist_settings::{
    AppPaths, Localizer, LyricsProvider, MusicVideoQuality, PlaylistSortType, SettingsStore,
};
use metrolist_win::smtc::{SmtcMetadataUpdate, SmtcPlaybackUpdate};

use crate::cache::{DownloadManager, DownloadStatus, ImageCacheManager, SongCacheManager};
use crate::error::Result;
use crate::filter::{ContentFilterConfig, filter_home_sections};
use crate::palette::extract_seed_color_from_image_bytes;
use crate::queue::{MusicQueue, SleepTimer};

pub type CacheDownloadSpec = (String, Vec<(String, String)>, String);

#[derive(Debug, Clone)]
pub struct ResolvedStreamSource {
    pub spec: TrackLoadSpec,
    pub video_url: Option<String>,
    pub mime_type: Option<String>,
    pub cache_download_url: Option<CacheDownloadSpec>,
}

/// Core shared application engine orchestrating DB, YouTube Music, pure-Rust audio, lyrics, caching, and sync.
pub struct AppController {
    pub paths: AppPaths,
    pub settings: SettingsStore,
    pub localizer: Arc<Mutex<Localizer>>,
    pub db: Arc<MusicDatabase>,
    pub http: reqwest::Client,
    pub youtube: Arc<YouTubeRepository>,
    pub lyrics_client: LyricsClient,
    pub translator: LyricsTranslationClient,
    pub player: Arc<MusicPlayer>,
    pub song_cache: SongCacheManager,
    pub image_cache: ImageCacheManager,
    pub downloads: DownloadManager,
    pub queue: Arc<Mutex<MusicQueue>>,
    pub sleep_timer: Arc<Mutex<SleepTimer>>,
    pub sponsorblock: SponsorBlockClient,
    pub shazam: ShazamRecognitionClient,
    pub log_writer: Arc<AppLogWriter>,
    pub crash_store: Arc<FileCrashStore>,
    pub sentinel: SessionSentinel,
    pub was_unclean_shutdown: bool,
}

impl AppController {
    pub fn initialize(paths: AppPaths) -> Result<Self> {
        paths.ensure_dirs()?;
        let mut settings = SettingsStore::open(paths.clone())?;
        let db_path = paths.database_file();
        let pending_dir = paths.pending_restore_dir();
        if let Err(err) = apply_pending_restore(&pending_dir, &db_path, &mut settings) {
            tracing::warn!("Pending backup restore rolled back: {err}");
        }

        let db = Arc::new(MusicDatabase::open(&db_path)?);
        let mut localizer = Localizer::discover_default();
        let configured_lang = settings.get_string(APP_LANGUAGE, "SYSTEM");
        localizer.set_configured_language(&configured_lang);

        let locale =
            YouTubeLocale::resolve(&settings.content_country(), &settings.content_language());
        let innertube = InnerTubeClient::new(locale)?;
        let http = innertube.http().clone();
        let po_tokens: Option<Arc<dyn PoTokenProvider>> = if metrolist_win::webview2_available() {
            let host = Arc::new(metrolist_win::BotGuardWebViewHost::new(
                paths.cache_dir.join("botguard-webview"),
                PAGE_BOUND_TOKEN_ORIGIN_URL,
                PAGE_BOUND_USER_AGENT,
                PAGE_BOUND_TOKEN_SCRIPT,
            ));
            let runtime: Arc<dyn BotGuardJsRuntime> = Arc::new(WinBotGuardRuntime(host));
            match PageBoundPoTokenProvider::new(runtime) {
                Ok(provider) => Some(Arc::new(provider)),
                Err(err) => {
                    tracing::warn!("Failed to initialize BotGuard WebPO provider: {err}");
                    None
                }
            }
        } else {
            None
        };
        let resolver = StreamResolver::new(innertube.clone(), po_tokens);
        let youtube = Arc::new(YouTubeRepository::new(
            innertube.clone(),
            resolver,
            Some(Arc::clone(&db)),
        ));
        let lyrics_client = LyricsClient::new(http.clone(), Some(innertube));
        let translator = LyricsTranslationClient::new(http.clone());
        let player = Arc::new(MusicPlayer::new());

        let song_cache = SongCacheManager::new(Arc::clone(&db), paths.audio_cache_dir())?;
        let image_cache = ImageCacheManager::new(paths.image_cache_dir(), http.clone(), 48)?;
        let downloads = DownloadManager::new(Arc::clone(&db), paths.downloads_dir(), 3)?;

        let queue_file = paths.state_dir.join("persisted_queue.json");
        let restored_queue = MusicQueue::load_from_file(&queue_file)
            .map(|(q, _pos)| q)
            .unwrap_or_default();

        let log_writer = Arc::new(AppLogWriter::new(
            paths.logs_dir().join("app.log"),
            2 * 1024 * 1024,
            3,
        ));
        let crash_store = Arc::new(FileCrashStore::new(paths.state_dir.join("crashes")));
        let sentinel = SessionSentinel::new(paths.logs_dir());
        let was_unclean_shutdown = sentinel.mark_started().unwrap_or(false);

        let controller = Self {
            paths,
            settings,
            localizer: Arc::new(Mutex::new(localizer)),
            db,
            http,
            youtube,
            lyrics_client,
            translator,
            player,
            song_cache,
            image_cache,
            downloads,
            queue: Arc::new(Mutex::new(restored_queue)),
            sleep_timer: Arc::new(Mutex::new(SleepTimer::default())),
            sponsorblock: SponsorBlockClient::new(),
            shazam: ShazamRecognitionClient::new(),
            log_writer,
            crash_store,
            sentinel,
            was_unclean_shutdown,
        };

        controller.sync_settings_to_innertube_and_player();
        Ok(controller)
    }

    pub fn sync_settings_to_innertube_and_player(&self) {
        let cookie = self.settings.inner_tube_cookie();
        let visitor = self.settings.visitor_data();
        let data_sync = self.settings.data_sync_id();
        let auth_user = self.settings.inner_tube_auth_user();
        let use_login = self.settings.get_bool("useLoginForBrowse", true);

        let locale = YouTubeLocale::resolve(
            &self.settings.content_country(),
            &self.settings.content_language(),
        );
        let client = self.youtube.inner_tube();
        client.set_locale(locale);
        let _ = client.replace_session(
            (!cookie.is_empty()).then_some(cookie.as_str()),
            (!visitor.is_empty()).then_some(visitor.as_str()),
            (!data_sync.is_empty()).then_some(data_sync.as_str()),
            &auth_user,
            use_login,
            None,
        );

        let app_lang = self.settings.app_language();
        if let Ok(mut loc) = self.localizer.lock() {
            loc.set_configured_language(&app_lang);
        }

        self.player.set_volume(self.settings.volume());
        self.player.set_tempo(
            self.settings.playback_speed(),
            self.settings.playback_pitch(),
        );
        self.player.set_loudness_normalization(
            self.settings.audio_normalization(),
            self.settings.loudness_level(),
        );
        self.player.set_skip_silence(
            self.settings.skip_silence(),
            self.settings.skip_silence_instant(),
        );

        let eq_enabled = self.settings.get_bool(EQUALIZER_ENABLED, false);
        let preamp_db = f64::from(self.settings.get_f32(AUDIO_BOOST_DB, 0.0));
        let profile = if eq_enabled {
            let prof_json = self.settings.get_string(EQUALIZER_CURRENT_PROFILE_JSON, "");
            Some(
                serde_json::from_str::<EqualizerProfile>(&prof_json)
                    .unwrap_or_else(|_| EqualizerPreset::Flat.to_profile()),
            )
        } else {
            None
        };
        self.player
            .set_equalizer(EqualizerConfiguration { profile, preamp_db });
        let out_dev = self
            .settings
            .get_string(metrolist_settings::keys::AUDIO_OUTPUT_DEVICE, "");
        if !out_dev.trim().is_empty() {
            self.player.set_output_device(Some(out_dev));
        }
    }

    pub fn content_filter_config(&self) -> ContentFilterConfig {
        ContentFilterConfig::from_settings(&self.settings)
    }

    pub fn user_playlist_ids(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        if let Ok(list) = self
            .db
            .with_conn(|c| playlists(c, PlaylistSortType::CREATE_DATE, false))
        {
            for p in list {
                let raw = p.playlist.browse_id.as_deref().unwrap_or(&p.playlist.id);
                let norm = raw.strip_prefix("VL").unwrap_or(raw).to_string();
                if !norm.is_empty() {
                    ids.insert(norm);
                }
            }
        }
        ids
    }

    /// Loads Desktop Home discovery feed, excluding `FEmusic_library*` / `MPLA*` / blocked items,
    /// persisting offline snapshot, and returning cached data when offline.
    pub async fn load_home(
        &self,
        continuation: Option<&str>,
        params: Option<&str>,
    ) -> Result<HomePageData> {
        let cfg = self.content_filter_config();
        let user_pls = self.user_playlist_ids();
        let signed_in = !self.settings.inner_tube_cookie().trim().is_empty();

        match self.youtube.home(continuation, params).await {
            Ok(mut page) => {
                page.sections = filter_home_sections(page.sections, &cfg, &user_pls, signed_in);
                if continuation.is_none()
                    && params.is_none()
                    && let Ok(serialized) = serde_json::to_string(&page)
                {
                    self.settings.set_string("lastHomePageJson", serialized);
                    let _ = self.settings.flush();
                }
                Ok(page)
            }
            Err(err) => {
                if continuation.is_none() && params.is_none() {
                    let cached = self.settings.get_string("lastHomePageJson", "");
                    if !cached.is_empty()
                        && let Ok(mut page) = serde_json::from_str::<HomePageData>(&cached)
                    {
                        page.sections =
                            filter_home_sections(page.sections, &cfg, &user_pls, signed_in);
                        return Ok(page);
                    }
                }
                Err(err.into())
            }
        }
    }

    pub async fn resolve_playback_source(
        &self,
        song: &SongItem,
        want_video: bool,
    ) -> Result<ResolvedStreamSource> {
        if (song.is_local || song.id.starts_with("local_"))
            && let Some(path) = song
                .endpoint_params
                .as_deref()
                .filter(|p| Path::new(p).is_file())
        {
            return Ok(ResolvedStreamSource {
                spec: TrackLoadSpec {
                    id: song.id.clone(),
                    input: MediaInput::File(PathBuf::from(path)),
                    loudness_db: None,
                    perceptual_loudness_db: None,
                    duration_ms_hint: song.duration.map(|s| s * 1000),
                    start_position_ms: 0,
                },
                video_url: None,
                mime_type: None,
                cache_download_url: None,
            });
        }

        if !want_video && let Some(dl_path) = self.downloads.downloaded_file(&song.id)? {
            return Ok(ResolvedStreamSource {
                spec: TrackLoadSpec {
                    id: song.id.clone(),
                    input: MediaInput::File(dl_path),
                    loudness_db: None,
                    perceptual_loudness_db: None,
                    duration_ms_hint: song.duration.map(|s| s * 1000),
                    start_position_ms: 0,
                },
                video_url: None,
                mime_type: None,
                cache_download_url: None,
            });
        }

        if !want_video && let Some(cached) = self.song_cache.lookup(&song.id)? {
            return Ok(ResolvedStreamSource {
                spec: TrackLoadSpec {
                    id: song.id.clone(),
                    input: MediaInput::File(PathBuf::from(&cached.file_path)),
                    loudness_db: None,
                    perceptual_loudness_db: None,
                    duration_ms_hint: song.duration.map(|s| s * 1000),
                    start_position_ms: 0,
                },
                video_url: None,
                mime_type: cached.mime_type,
                cache_download_url: None,
            });
        }

        let quality = match self.settings.get_i32("audioQuality", 0) {
            1 => AudioQuality::Low,
            2 => AudioQuality::High,
            _ => AudioQuality::Auto,
        };

        let hints = ContentHints {
            explicit: song.is_explicit,
            kids: false,
            age_restricted: false,
            live: false,
            uploaded: song.is_uploaded,
            want_video,
        };

        let override_client = self.settings.get_string(DEVTOOLS_PLAYBACK_CLIENT, "");
        let extracted = self
            .youtube
            .resolve_stream(
                &song.id,
                hints,
                quality,
                (!override_client.is_empty()).then_some(override_client.as_str()),
            )
            .await?;

        let fmt_entity = FormatEntity {
            id: song.id.clone(),
            itag: extracted.format.itag,
            mime_type: extracted.format.mime_type.clone(),
            codecs: extracted.format.codecs(),
            bitrate: extracted.format.bitrate as i32,
            sample_rate: extracted.format.sample_rate_hz(),
            content_length: extracted.format.content_length_bytes().unwrap_or(0) as i64,
            loudness_db: extracted.loudness_db,
            perceptual_loudness_db: extracted.perceptual_loudness_db,
            playback_url: match &extracted.transport {
                StreamTransport::DirectUrl { url } => Some(url.clone()),
                StreamTransport::Hls { manifest_url } => Some(manifest_url.clone()),
                StreamTransport::Sabr { server_abr_url, .. } => Some(server_abr_url.clone()),
            },
        };
        let _ = self.db.with_conn(|conn| upsert_format(conn, &fmt_entity));

        let headers = vec![
            ("User-Agent".into(), extracted.user_agent.clone()),
            ("Origin".into(), "https://music.youtube.com".into()),
            ("Referer".into(), "https://music.youtube.com/".into()),
        ];

        let ext_hint = if extracted.format.mime_type.contains("webm")
            || extracted.format.mime_type.contains("opus")
        {
            Some("webm".into())
        } else if extracted.format.mime_type.starts_with("video/mp4") {
            Some("mp4".into())
        } else {
            Some("m4a".into())
        };

        let direct_video_url = extracted.video_stream_url.clone();
        let (input, cache_info, video_url) = match extracted.transport {
            StreamTransport::DirectUrl { url } => {
                let cache_data = if self.settings.song_cache_enabled() {
                    Some((
                        url.clone(),
                        headers.clone(),
                        ext_hint.clone().unwrap_or_else(|| "m4a".into()),
                    ))
                } else {
                    None
                };
                let v_url = if want_video {
                    direct_video_url.or_else(|| Some(url.clone()))
                } else {
                    None
                };
                (
                    MediaInput::HttpRange {
                        url,
                        headers,
                        known_size: extracted.format.content_length_bytes(),
                        ext_hint,
                    },
                    cache_data,
                    v_url,
                )
            }
            StreamTransport::Hls { manifest_url } => {
                let v_url = if want_video {
                    direct_video_url.or_else(|| Some(manifest_url.clone()))
                } else {
                    None
                };
                (
                    MediaInput::Hls {
                        url_or_path: manifest_url,
                        headers,
                    },
                    None,
                    v_url,
                )
            }
            StreamTransport::Sabr {
                server_abr_url: _,
                bootstrap,
                prefetched,
            } => {
                let v_url = if want_video { direct_video_url } else { None };
                (
                    MediaInput::Sabr {
                        bootstrap,
                        prefetched,
                        ext_hint,
                    },
                    None,
                    v_url,
                )
            }
        };

        let duration_ms_hint = song
            .duration
            .filter(|&s| s > 0)
            .map(|s| s * 1000)
            .or_else(|| {
                extracted
                    .format
                    .approx_duration_ms
                    .as_deref()
                    .and_then(|s| s.parse::<i64>().ok())
                    .filter(|&d| d > 0)
            })
            .or_else(|| {
                extracted
                    .video_details
                    .as_ref()
                    .and_then(|vd| vd.length_seconds.as_deref())
                    .and_then(|s| s.parse::<i64>().ok())
                    .filter(|&s| s > 0)
                    .map(|s| s * 1000)
            });

        Ok(ResolvedStreamSource {
            spec: TrackLoadSpec {
                id: song.id.clone(),
                input,
                loudness_db: extracted.loudness_db,
                perceptual_loudness_db: extracted.perceptual_loudness_db,
                duration_ms_hint,
                start_position_ms: 0,
            },
            video_url,
            mime_type: Some(extracted.format.mime_type),
            cache_download_url: cache_info,
        })
    }

    pub fn desired_video_max_height(&self) -> i32 {
        MusicVideoQuality::from_ordinal(self.settings.get_i32("musicVideoQuality", 0))
            .unwrap_or(MusicVideoQuality::AUTO)
            .target_height()
            .unwrap_or(1080) as i32
    }

    pub async fn preload_next_song(&self, song: &SongItem) {
        if !self.settings.get_bool("preloadNextTrack", true) {
            return;
        }
        if let Ok(resolved) = self.resolve_playback_source(song, false).await
            && let Some((url, headers, ext)) = resolved.cache_download_url
        {
            let _ = self
                .fetch_and_cache_stream(song, &url, &headers, &ext, resolved.mime_type.as_deref())
                .await;
        }
    }

    pub async fn fetch_and_cache_stream(
        &self,
        song: &SongItem,
        url: &str,
        headers: &[(String, String)],
        ext: &str,
        mime: Option<&str>,
    ) -> Option<PathBuf> {
        let mut req = self.http.get(url);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let resp = req.send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let bytes = resp.bytes().await.ok()?;
        if bytes.is_empty() {
            return None;
        }
        self.song_cache
            .store_bytes(song, &bytes, ext, mime, self.settings.max_song_cache_mb())
            .ok()
    }

    pub async fn download_song(&self, song: &SongItem) -> Result<PathBuf> {
        let sem = self.downloads.permits();
        let _permit = sem.acquire().await;
        self.downloads
            .set_status(&song.id, DownloadStatus::Downloading);
        self.upsert_song_item(song)?;

        let resolved = self.resolve_playback_source(song, false).await?;
        let out_path = match resolved.spec.input {
            MediaInput::File(existing) => {
                let bytes = std::fs::read(&existing)?;
                let ext = existing
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("m4a");
                self.downloads.save_downloaded_bytes(
                    song,
                    &bytes,
                    ext,
                    resolved.mime_type.as_deref(),
                )?
            }
            MediaInput::HttpRange {
                url,
                headers,
                ext_hint,
                ..
            } => {
                let mut req = self.http.get(&url);
                for (k, v) in &headers {
                    req = req.header(k, v);
                }
                let resp = req.send().await?;
                if !resp.status().is_success() {
                    let msg = format!("Download HTTP {}", resp.status().as_u16());
                    self.downloads
                        .set_status(&song.id, DownloadStatus::Failed(msg.clone()));
                    return Err(crate::error::CoreError::InvalidInput(msg));
                }
                let bytes = resp.bytes().await?;
                let ext = ext_hint.as_deref().unwrap_or("m4a");
                self.downloads.save_downloaded_bytes(
                    song,
                    &bytes,
                    ext,
                    resolved.mime_type.as_deref(),
                )?
            }
            MediaInput::Sabr {
                bootstrap,
                ext_hint,
                ..
            } => {
                let bytes = match metrolist_innertube::sabr::download_sabr_audio(
                    &self.http,
                    &bootstrap,
                    96 * 1024 * 1024,
                )
                .await
                {
                    Ok(b) => b,
                    Err(e) => {
                        let msg = e.to_string();
                        self.downloads
                            .set_status(&song.id, DownloadStatus::Failed(msg.clone()));
                        return Err(crate::error::CoreError::InvalidInput(msg));
                    }
                };
                let ext = ext_hint.as_deref().unwrap_or("webm");
                self.downloads.save_downloaded_bytes(
                    song,
                    &bytes,
                    ext,
                    resolved.mime_type.as_deref(),
                )?
            }
            _ => {
                let msg = "HLS download requires FFmpeg".to_string();
                self.downloads
                    .set_status(&song.id, DownloadStatus::Failed(msg.clone()));
                return Err(crate::error::CoreError::InvalidInput(msg));
            }
        };

        if let Ok(Some(lyr)) = self.fetch_or_load_lyrics(song, false).await {
            let lrc_path = out_path.with_extension("lrc");
            let _ = metrolist_settings::properties::atomic_write_bytes(
                &lrc_path,
                lyr.lyrics.as_bytes(),
                false,
            );
        }
        Ok(out_path)
    }

    pub async fn fetch_or_load_lyrics(
        &self,
        song: &SongItem,
        force_refresh: bool,
    ) -> Result<Option<LyricsEntity>> {
        if !force_refresh
            && let Some(cached) = self.db.with_conn(|c| lyrics_by_id(c, &song.id))?
            && cached.lyrics != LyricsEntity::LYRICS_NOT_FOUND
        {
            return Ok(Some(cached));
        }

        let artist_str = song
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let order_str = self.settings.get_string(
            "lyricsProviderOrder",
            "BetterLyrics,Unison,LrcLib,KuGou,SimpMusic,YouTubeSubtitle,YouTube",
        );
        let mut order: Vec<LyricsProvider> = order_str
            .split(',')
            .filter_map(LyricsProvider::parse_token)
            .collect();
        if order.is_empty() {
            order = LyricsProvider::USER_CONFIGURABLE.to_vec();
        }
        order.extend_from_slice(LyricsProvider::ALWAYS_LAST_FALLBACKS);

        let prefer_word = self.settings.get_bool(PREFER_WORD_SYNCED_LYRICS, true);
        let req = LyricsRequest {
            title: &song.title,
            artist: &artist_str,
            duration_ms: song.duration.map(|s| s * 1000),
            album: song.album.as_ref().map(|a| a.name.as_str()),
            video_id: Some(&song.id),
            provider: LyricsProvider::AUTO,
            is_video_context: song.is_video_song(),
        };

        let fetched = self
            .lyrics_client
            .get_lyrics(&req, &order, prefer_word)
            .await?;

        let Some(found) = fetched else {
            return Ok(None);
        };

        let offset = lrc_offset_ms(&found.lyrics) as i32;
        let mut entity = LyricsEntity::new(&song.id, found.lyrics, found.provider);
        entity.offset_ms = offset;
        let _ = self.db.with_conn(|c| upsert_lyrics(c, &entity));
        Ok(Some(entity))
    }

    pub fn parse_and_romanize_lyrics(
        &self,
        entity: &LyricsEntity,
    ) -> (Vec<metrolist_lyrics::models::LyricsEntry>, LyricsTimingKind) {
        let raw = entity
            .user_lyrics
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&entity.lyrics);
        let mut doc = MlxParser::parse(raw);
        let kind = lyrics_timing_kind(&doc.lines);
        if self.settings.get_bool("lyricsRomanize", true) {
            for line in &mut doc.lines {
                if line.romanized_text.is_none() && LyricsRomanizer::needs_romanization(&line.text)
                {
                    line.romanized_text = LyricsRomanizer::auto_romanize(&line.text);
                }
            }
        }
        (doc.lines, kind)
    }

    pub async fn translate_lyrics_for_song(
        &self,
        song_id: &str,
        lines: &[String],
    ) -> Result<Vec<String>> {
        let provider = self
            .settings
            .get_string("lyricsAiProvider", "Google Translate");
        let target_lang = self.settings.get_string("lyricsTranslationLanguage", "en");
        let mode = self.settings.get_string("lyricsTranslationMode", "Literal");
        let api_key = self.settings.get_string("lyricsAiApiKey", "");
        let endpoint = self.settings.get_string("lyricsAiEndpoint", "");
        let model = self.settings.get_string("lyricsAiModel", "");

        let res = self
            .translator
            .translate_lines(
                lines,
                &provider,
                &target_lang,
                &mode,
                &api_key,
                &endpoint,
                &model,
            )
            .await?;

        let translated = res.translated_lines.unwrap_or_default();
        if !translated.is_empty()
            && let Some(mut ent) = self.db.with_conn(|c| lyrics_by_id(c, song_id))?
        {
            ent.translated_lyrics = translated.join("\n");
            ent.translation_language = target_lang;
            ent.translation_mode = mode;
            let _ = self.db.with_conn(|c| upsert_lyrics(c, &ent));
        }
        Ok(translated)
    }

    pub async fn record_play_and_scrobble(&self, song: &SongItem, played_ms: i64) {
        let _ = self.upsert_song_item(song);
        let artists_str = song
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let artist_names: Vec<String> = song.artists.iter().map(|a| a.name.clone()).collect();
        let now_ms = now_epoch_ms();
        let _ = self.db.with_conn(|conn| {
            record_history_play(
                conn,
                &song.id,
                &song.title,
                &artists_str,
                Some(&artist_names),
                song.album.as_ref().map(|a| a.name.as_str()),
                song.album.as_ref().and_then(|a| a.id.as_deref()),
                song.duration,
                song.thumbnail.as_deref(),
                played_ms.max(0),
                played_ms > 0,
                "LOCAL",
                now_ms,
                None,
                false,
                None,
                None,
                0,
            )
        });

        if !self.settings.get_bool("scrobbleEnabled", false) {
            return;
        }
        let primary_artist = song
            .artists
            .first()
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "Unknown Artist".into());
        let params = ScrobbleTrackParams {
            artist: primary_artist.clone(),
            track: song.title.clone(),
            album: song.album.as_ref().map(|a| a.name.clone()),
            album_artist: None,
            duration_secs: song.duration,
            timestamp_secs: Some(now_ms / 1000),
        };

        let lfm_key = self.settings.get_string("lastFmApiKey", "");
        let lfm_sec = self.settings.get_string("lastFmApiSecret", "");
        let lfm_sess = self.settings.get_string("lastFmSession", "");
        if !lfm_sess.is_empty() && !lfm_key.is_empty() {
            let client = LastFmClient::new(self.http.clone(), lfm_key, lfm_sec, Some(lfm_sess));
            if client.scrobble(&params, None).await.is_err() {
                let pending = PendingScrobble {
                    id: format!("lfm:{}:{now_ms}", song.id),
                    provider: "lastfm".into(),
                    account: "default".into(),
                    track: params.track.clone(),
                    artist: params.artist.clone(),
                    album: params.album.clone(),
                    album_artist: None,
                    duration: song.duration.map(|d| d as i32),
                    timestamp: now_ms / 1000,
                    attempt_count: 0,
                    next_attempt_at_ms: now_ms + 30_000,
                };
                let _ = self.db.with_conn(|c| upsert_pending_scrobble(c, &pending));
            }
        }

        let librefm_sess = self.settings.get_string("libreFmSession", "");
        if self.settings.get_bool("libreFmEnabled", false) && !librefm_sess.is_empty() {
            let pending = PendingScrobble {
                id: format!("librefm:{}:{now_ms}", song.id),
                provider: "librefm".into(),
                account: "default".into(),
                track: params.track.clone(),
                artist: params.artist.clone(),
                album: params.album.clone(),
                album_artist: None,
                duration: song.duration.map(|d| d as i32),
                timestamp: now_ms / 1000,
                attempt_count: 0,
                next_attempt_at_ms: now_ms + 5_000,
            };
            let _ = self.db.with_conn(|c| upsert_pending_scrobble(c, &pending));
        }

        let lb_tok = self.settings.get_string("listenBrainzToken", "");
        let lb_root = self.settings.get_string(LISTEN_BRAINZ_API_URL, "");
        if self.settings.get_bool("listenBrainzEnabled", false) && !lb_tok.is_empty() {
            let lb = ListenBrainzClient::new(
                self.http.clone(),
                Some(lb_tok),
                (!lb_root.is_empty()).then_some(lb_root.as_str()),
            );
            if lb.scrobble(&params).await.is_err() {
                let pending = PendingScrobble {
                    id: format!("lb:{}:{now_ms}", song.id),
                    provider: "listenbrainz".into(),
                    account: "default".into(),
                    track: params.track,
                    artist: params.artist,
                    album: params.album,
                    album_artist: None,
                    duration: song.duration.map(|d| d as i32),
                    timestamp: now_ms / 1000,
                    attempt_count: 0,
                    next_attempt_at_ms: now_ms + 30_000,
                };
                let _ = self.db.with_conn(|c| upsert_pending_scrobble(c, &pending));
            }
        }
    }

    pub async fn flush_offline_scrobbles(&self) -> Result<DrainSummary> {
        let now_ms = now_epoch_ms();
        let due = self.db.with_conn(|c| due_pending_scrobbles(c, now_ms))?;
        if due.is_empty() {
            return Ok(DrainSummary {
                sent: 0,
                deferred: 0,
                dropped: 0,
            });
        }
        let lfm_key = self.settings.get_string("lastFmApiKey", "");
        let lfm_sec = self.settings.get_string("lastFmApiSecret", "");
        let lfm_sess = self.settings.get_string("lastFmSession", "");
        let lastfm = (!lfm_sess.is_empty() && !lfm_key.is_empty())
            .then(|| LastFmClient::new(self.http.clone(), lfm_key, lfm_sec, Some(lfm_sess)));

        let lb_tok = self.settings.get_string("listenBrainzToken", "");
        let lb_root = self.settings.get_string(LISTEN_BRAINZ_API_URL, "");
        let listenbrainz = (!lb_tok.is_empty()).then(|| {
            ListenBrainzClient::new(
                self.http.clone(),
                Some(lb_tok),
                (!lb_root.is_empty()).then_some(lb_root.as_str()),
            )
        });

        let summary =
            flush_pending_scrobbles(&self.db, lastfm.as_ref(), listenbrainz.as_ref()).await?;
        Ok(summary)
    }

    pub async fn toggle_song_like(&self, song: &SongItem) -> Result<bool> {
        self.upsert_song_item(song)?;
        let now = now_epoch_ms();
        let new_liked = self.db.transaction(|conn| {
            let currently_liked: bool = conn
                .query_row(
                    "SELECT liked FROM song WHERE id = ?1",
                    rusqlite::params![song.id],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap_or(0)
                != 0;
            let target = !currently_liked;
            let liked_date = target.then_some(now);
            conn.execute(
                "UPDATE song SET liked = ?1, likedDate = ?2 WHERE id = ?3",
                rusqlite::params![target as i64, liked_date, song.id],
            )?;
            Ok(target)
        })?;
        if !song.is_local
            && !song.id.starts_with("local_")
            && !self.settings.inner_tube_cookie().trim().is_empty()
        {
            let _ = self.youtube.like_song(&song.id, new_liked).await;
        }
        Ok(new_liked)
    }

    pub fn toggle_song_library(&self, song: &SongItem) -> Result<bool> {
        self.upsert_song_item(song)?;
        let now = now_epoch_ms();
        self.db
            .transaction(|conn| {
                let in_lib: Option<i64> = conn
                    .query_row(
                        "SELECT inLibrary FROM song WHERE id = ?1",
                        rusqlite::params![song.id],
                        |r| r.get(0),
                    )
                    .unwrap_or(None);
                let next = if in_lib.is_some() { None } else { Some(now) };
                conn.execute(
                    "UPDATE song SET inLibrary = ?1 WHERE id = ?2",
                    rusqlite::params![next, song.id],
                )?;
                Ok(next.is_some())
            })
            .map_err(Into::into)
    }

    pub fn set_song_custom_metadata(
        &self,
        song_id: &str,
        custom_title: Option<&str>,
        custom_artist: Option<&str>,
    ) -> Result<()> {
        let ct = custom_title.map(str::trim).filter(|s| !s.is_empty());
        let ca = custom_artist.map(str::trim).filter(|s| !s.is_empty());
        self.db.with_conn(|conn| {
            conn.execute(
                "UPDATE song SET customTitle = ?1, customArtist = ?2, dateModified = ?3 WHERE id = ?4",
                rusqlite::params![ct, ca, now_epoch_ms(), song_id],
            )?;
            Ok(())
        })?;
        Ok(())
    }

    pub fn upsert_song_item(&self, item: &SongItem) -> Result<()> {
        self.db
            .transaction(|conn| {
                let mut entity = SongEntity::new(&item.id, &item.title);
                entity.custom_title = item.custom_title.clone();
                entity.custom_artist = item.custom_artist.clone();
                entity.duration = item.duration.unwrap_or(-1) as i32;
                entity.thumbnail_url = item.thumbnail.clone();
                entity.album_id = item.album.as_ref().and_then(|a| a.id.clone());
                entity.album_name = item.album.as_ref().map(|a| a.name.clone());
                entity.explicit = item.is_explicit;
                entity.explicitness = item.explicitness;
                entity.year = item.year;
                entity.library_add_token = item.library_add_token.clone();
                entity.library_remove_token = item.library_remove_token.clone();
                entity.is_uploaded = item.is_uploaded;
                entity.is_local = item.is_local;
                entity.is_video = item.is_video_song();
                entity.is_episode = item.is_podcast();
                entity.is_unavailable = item.is_unavailable;
                upsert_song(conn, &entity)?;

                if let Some(alb) = &item.album
                    && let Some(aid) = &alb.id
                {
                    let mut ae = AlbumEntity::new(aid, &alb.name);
                    ae.thumbnail_url = item.thumbnail.clone();
                    upsert_album(conn, &ae)?;
                }

                for (pos, a) in item.artists.iter().enumerate() {
                    let aid = a.id.clone().unwrap_or_else(|| {
                        format!(
                            "local_artist_{}",
                            crate::cache::sanitize_filename_component(&a.name)
                        )
                    });
                    let mut ae = ArtistEntity::new(&aid, &a.name);
                    ae.thumbnail_url = a.thumbnail.clone();
                    upsert_artist(conn, &ae)?;
                    upsert_song_artist_map(
                        conn,
                        &SongArtistMap {
                            song_id: item.id.clone(),
                            artist_id: aid,
                            position: pos as i32,
                        },
                    )?;
                }
                Ok(())
            })
            .map_err(Into::into)
    }

    pub fn song_item_from_db(s: &Song) -> SongItem {
        SongItem {
            id: s.song.id.clone(),
            title: s.song.title.clone(),
            custom_title: s.song.custom_title.clone(),
            custom_artist: s.song.custom_artist.clone(),
            thumbnail: s.thumbnail_url().map(str::to_string),
            artists: s
                .artists
                .iter()
                .map(|a| metrolist_innertube::models::ArtistTiny {
                    id: Some(a.id.clone()),
                    name: a.name.clone(),
                    thumbnail: a.thumbnail_url.clone(),
                })
                .collect(),
            album: s
                .album
                .as_ref()
                .map(|a| metrolist_innertube::models::AlbumTiny {
                    id: Some(a.id.clone()),
                    name: a.title.clone(),
                }),
            duration: (s.song.duration > 0).then_some(i64::from(s.song.duration)),
            is_explicit: s.song.explicit,
            playlist_set_video_id: None,
            endpoint_params: None,
            library_add_token: s.song.library_add_token.clone(),
            library_remove_token: s.song.library_remove_token.clone(),
            music_video_type: s
                .song
                .is_episode
                .then_some(metrolist_innertube::MUSIC_VIDEO_TYPE_PODCAST_EPISODE.into()),
            explicitness: s.song.explicitness,
            is_unavailable: s.song.is_unavailable,
            is_uploaded: s.song.is_uploaded,
            is_local: s.song.is_local,
            year: s.song.year,
            upload_entity_id: s.song.upload_entity_id.clone(),
            play_count_text: None,
            is_new: false,
            podcast_id: None,
        }
    }

    pub async fn recognize_from_microphone(&self, duration: Duration) -> Result<RecognitionResult> {
        let pcm = tokio::task::spawn_blocking(move || capture_pcm16_16khz(duration))
            .await
            .map_err(|e| crate::error::CoreError::InvalidInput(e.to_string()))??;
        let locale = YouTubeLocale::resolve(
            &self.settings.content_country(),
            &self.settings.content_language(),
        );
        let signature = metrolist_media::shazam::shazam_signature_from_slice(&pcm);
        let res = self
            .shazam
            .recognize(&signature, (duration.as_millis() as i64).max(1000), &locale)
            .await?;

        let record = RecognitionHistory {
            id: 0,
            track_id: res.track_id.clone(),
            title: res.title.clone(),
            artist: res.artist.clone(),
            album: res.album.clone(),
            cover_art_url: res.cover_art_url.clone(),
            cover_art_hq_url: res.cover_art_hq_url.clone(),
            genre: res.genre.clone(),
            release_date: res.release_date.clone(),
            label: res.label.clone(),
            shazam_url: res.shazam_url.clone(),
            apple_music_url: res.apple_music_url.clone(),
            spotify_url: res.spotify_url.clone(),
            isrc: res.isrc.clone(),
            youtube_video_id: res.youtube_video_id.clone(),
            recognized_at: now_epoch_ms(),
            liked: false,
        };
        let _ = self
            .db
            .with_conn(|c| insert_recognition_history(c, &record));
        Ok(res)
    }

    pub async fn extract_seed_for_song(&self, song: &SongItem) -> Option<u32> {
        let url = song.thumbnail.as_deref()?;
        let bytes = self.image_cache.fetch_or_get(url).await?;
        extract_seed_color_from_image_bytes(&bytes)
    }

    pub async fn check_for_updates(&self, current_version: &str) -> Result<Option<LatestRelease>> {
        let checker = UpdateChecker::new(self.http.clone());
        Ok(checker.check_latest(current_version).await?)
    }

    pub async fn download_update_asset(&self, url: &str, dest: &Path) -> Result<u64> {
        let checker = UpdateChecker::new(self.http.clone());
        Ok(checker.download_windows_asset(url, dest).await?)
    }

    pub fn pending_scrobble_count(&self) -> usize {
        self.db
            .with_conn(|c| {
                let count: i64 =
                    c.query_row("SELECT COUNT(*) FROM pending_scrobble", [], |r| r.get(0))?;
                Ok(usize::try_from(count).unwrap_or(0))
            })
            .unwrap_or(0)
    }

    pub fn export_backup_to(&self, dest: &Path) -> Result<()> {
        export_backup(&self.db, &self.settings, dest)?;
        Ok(())
    }

    pub fn stage_backup_restore(&self, archive: &Path) -> Result<()> {
        stage_restore_archive(archive, &self.paths.pending_restore_dir())?;
        Ok(())
    }

    pub fn smtc_metadata_for(song: Option<&SongItem>) -> SmtcMetadataUpdate {
        match song {
            Some(s) => SmtcMetadataUpdate {
                title: s.title.clone(),
                artist: s
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                album: s.album.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
                artwork_url: s.thumbnail.clone(),
            },
            None => SmtcMetadataUpdate::default(),
        }
    }

    pub fn smtc_playback_update(&self) -> SmtcPlaybackUpdate {
        let tel = self.player.telemetry();
        let q = self.queue.lock().expect("queue lock");
        SmtcPlaybackUpdate {
            has_track: q.current().is_some(),
            is_playing: tel.is_playing,
            can_next: q.can_next(),
            can_previous: q.can_previous(),
            position_ms: tel.position_ms,
            duration_ms: tel.duration_ms,
        }
    }

    pub fn save_queue(&self) -> Result<()> {
        let pos = self.player.telemetry().position_ms;
        let q = self.queue.lock().expect("queue lock");
        q.save_to_file(&self.paths.state_dir.join("persisted_queue.json"), pos)
    }

    pub fn clean_shutdown(&self) {
        let _ = self.save_queue();
        let _ = self.settings.flush();
        self.player.stop();
        let _ = self.sentinel.mark_clean_exit();
    }
}

struct WinBotGuardRuntime(Arc<metrolist_win::BotGuardWebViewHost>);

impl BotGuardJsRuntime for WinBotGuardRuntime {
    fn is_available(&self) -> bool {
        self.0.is_available()
    }

    fn evaluate(&self, script: &str) -> metrolist_innertube::Result<String> {
        self.0
            .evaluate(script)
            .map_err(|e| metrolist_innertube::InnerTubeError::Sabr(e.to_string()))
    }

    fn reset(&self) {
        self.0.reset();
    }
}
