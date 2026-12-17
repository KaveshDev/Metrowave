use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Cursor;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use image::{ImageFormat, Rgba, RgbaImage};
use metrolist_db::MusicDatabase;
use metrolist_innertube::models::{ArtistTiny, HomeSection, SongItem, YTItem};
use metrolist_settings::{AppPaths, RepeatMode, SettingsStore, ThemeMode, ThemePaletteStyle};

use metrolist_core::cache::SongCacheManager;
use metrolist_core::filter::{
    ContentFilterConfig, apply_artist_alias, filter_home_sections, filter_songs,
};
use metrolist_core::palette::{
    extract_seed_color_from_image_bytes, generate_material_scheme, resolve_active_palette,
};
use metrolist_core::queue::{MusicQueue, SleepTimer};

fn sample_song(id: &str, title: &str, artist: &str, explicit: bool) -> SongItem {
    SongItem {
        id: id.into(),
        title: title.into(),
        custom_title: None,
        custom_artist: None,
        thumbnail: Some(format!("https://example.invalid/{id}.jpg")),
        artists: vec![ArtistTiny {
            id: Some(format!("UC_{artist}")),
            name: artist.into(),
            thumbnail: None,
        }],
        album: None,
        duration: Some(180),
        is_explicit: explicit,
        playlist_set_video_id: None,
        endpoint_params: None,
        library_add_token: None,
        library_remove_token: None,
        music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
        explicitness: None,
        is_unavailable: false,
        is_uploaded: false,
        is_local: false,
        year: Some(2025),
        upload_entity_id: None,
        play_count_text: None,
        is_new: false,
        podcast_id: None,
    }
}

#[test]
fn queue_shuffle_repeat_and_persistence_round_trip() {
    let mut q = MusicQueue::new();
    let songs: Vec<SongItem> = (0..6)
        .map(|i| sample_song(&format!("id_{i}"), &format!("Song {i}"), "Artist", false))
        .collect();
    q.play_list(songs, 1, Some("Album".into()), Some("PL1".into()));
    assert_eq!(q.current_index(), Some(1));
    assert_eq!(q.current().unwrap().song.id, "id_1");

    // Modern shuffle keeps played prefix through index 1 and keeps upcoming items after it.
    q.toggle_shuffle(false);
    assert!(q.is_shuffled());
    assert_eq!(q.items()[0].song.id, "id_0");
    assert_eq!(q.items()[1].song.id, "id_1");

    // Append radio tracks after explicit songs.
    q.append_recommendations(
        vec![sample_song("rec_1", "Radio 1", "Other", false)],
        Some("cont_tok".into()),
    );
    assert_eq!(q.items().len(), 7);
    assert_eq!(q.cycle_repeat(), RepeatMode::ALL);

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("metrolist_core_q_{stamp}"));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("persisted_queue.json");
    q.save_to_file(&file, 42_500).unwrap();

    let (mut restored, pos) = MusicQueue::load_from_file(&file).unwrap();
    assert_eq!(pos, 42_500);
    assert_eq!(restored.items().len(), 7);
    assert_eq!(restored.repeat_mode(), RepeatMode::ALL);
    assert!(restored.is_shuffled());

    // Legacy shuffle un-shuffle restores original order.
    restored.toggle_shuffle(true);
    assert!(!restored.is_shuffled());
    let ids: Vec<&str> = restored
        .items()
        .iter()
        .take(6)
        .map(|e| e.song.id.as_str())
        .collect();
    assert_eq!(ids, vec!["id_0", "id_1", "id_2", "id_3", "id_4", "id_5"]);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn filter_excludes_desktop_library_shelves_and_blocked_tracks() {
    let s_ok = sample_song("s_ok", "Clean Track", "Good Artist", false);
    let s_explicit = sample_song("s_exp", "Explicit Track", "Good Artist", true);
    let s_blocked_artist = sample_song("s_bad", "Track", "BlockedBand", false);

    let mut cfg = ContentFilterConfig {
        hide_explicit: true,
        hide_youtube_shorts: true,
        ..Default::default()
    };
    cfg.blocked_artist_names.insert("blockedband".into());

    let filtered = filter_songs(
        vec![s_ok.clone(), s_explicit.clone(), s_blocked_artist.clone()],
        &cfg,
    );
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, "s_ok");

    let sections = vec![
        HomeSection {
            title: "Your Library".into(),
            browse_id: Some("FEmusic_library_landing".into()),
            params: None,
            items: vec![YTItem::Song(s_ok.clone())],
        },
        HomeSection {
            title: "Artist Archive".into(),
            browse_id: Some("MPLAUC123".into()),
            params: None,
            items: vec![YTItem::Song(s_ok.clone())],
        },
        HomeSection {
            title: "Heard in Shorts".into(),
            browse_id: Some("FEmusic_shorts".into()),
            params: None,
            items: vec![YTItem::Song(s_ok.clone())],
        },
        HomeSection {
            title: "Quick picks".into(),
            browse_id: Some("FEmusic_quickpicks".into()),
            params: None,
            items: vec![YTItem::Song(s_ok.clone()), YTItem::Song(s_explicit)],
        },
    ];

    let visible = filter_home_sections(sections, &cfg, &HashSet::new(), true);
    // Note: "Quick picks" item `s_ok` also appeared in "Heard in Shorts", so with hide_youtube_shorts=true
    // shorts item deduplication removes it cleanly too! Test non-shorts song in discovery shelf:
    assert!(visible.is_empty());

    let discovery_only = vec![
        HomeSection {
            title: "Your Library".into(),
            browse_id: Some("FEmusic_library_corpus_tracklist".into()),
            params: None,
            items: vec![YTItem::Song(sample_song("lib_only", "Lib", "A", false))],
        },
        HomeSection {
            title: "Quick picks".into(),
            browse_id: Some("FEmusic_quickpicks".into()),
            params: None,
            items: vec![YTItem::Song(sample_song("qp_1", "Fresh Song", "B", false))],
        },
    ];
    let kept = filter_home_sections(discovery_only, &cfg, &HashSet::new(), false);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].title, "Quick picks");

    let mut aliases = BTreeMap::new();
    aliases.insert("Original Artist".into(), "Aliased Name".into());
    assert_eq!(
        apply_artist_alias("Original Artist", &aliases),
        "Aliased Name"
    );
}

#[test]
fn palette_quantizes_cover_png_and_supports_pure_black() {
    let mut img = RgbaImage::new(32, 32);
    for px in img.pixels_mut() {
        *px = Rgba([0x18, 0x90, 0xFF, 0xFF]);
    }
    let mut png_bytes = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut png_bytes, ImageFormat::Png)
        .unwrap();

    let seed = extract_seed_color_from_image_bytes(png_bytes.get_ref())
        .expect("should extract seed color");
    assert_eq!(seed & 0xff00_0000, 0xff00_0000);

    let scheme = generate_material_scheme(seed, true, true, ThemePaletteStyle::EXPRESSIVE);
    assert_eq!(scheme.background, 0xff00_0000);
    assert_eq!(scheme.surface, 0xff00_0000);

    let settings = SettingsStore::in_memory(std::env::temp_dir().join("metrolist_pal_test"));
    settings.set_theme_mode(ThemeMode::PURE_BLACK);
    let active = resolve_active_palette(&settings, Some(seed), None, None, true);
    assert!(active.is_dark);
    assert!(active.pure_black);
    assert_eq!(active.surface_container_lowest, 0xff00_0000);
}

#[test]
fn song_cache_enforces_lru_eviction() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("metrolist_cache_test_{stamp}"));
    let paths = AppPaths::from_isolated_root(dir.clone());
    paths.ensure_dirs().unwrap();
    let db = Arc::new(MusicDatabase::open(paths.database_file()).unwrap());
    let cache = SongCacheManager::new(db, paths.audio_cache_dir()).unwrap();

    let big_a = vec![1u8; 700 * 1024];
    let big_b = vec![2u8; 700 * 1024];
    let sa = sample_song("s_a", "Song A", "A", false);
    let sb = sample_song("s_b", "Song B", "B", false);

    let p_a = cache
        .store_bytes(&sa, &big_a, "m4a", Some("audio/mp4"), 1)
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let p_b = cache
        .store_bytes(&sb, &big_b, "m4a", Some("audio/mp4"), 1)
        .unwrap();

    // 700 KiB + 700 KiB > 1 MiB budget, so `s_a` (LRU) must be evicted while `s_b` remains.
    assert!(!p_a.exists());
    assert!(p_b.exists());
    assert!(cache.total_bytes().unwrap() <= 1024 * 1024);

    let mut timer = SleepTimer::default();
    timer.start_minutes(15);
    assert!(timer.is_active());
    let (expired, gain) = timer.poll_fade_and_expiry();
    assert!(!expired);
    assert!((gain - 1.0).abs() < f32::EPSILON);

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
#[ignore = "requires live YouTube Music network access and WebView2 BotGuard runtime"]
async fn live_botguard_full_track_decode() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("metrolist_bg_live_{stamp}"));
    let paths = AppPaths::from_isolated_root(dir.clone());
    paths.ensure_dirs().unwrap();

    let ctrl = metrolist_core::controller::AppController::initialize(paths).unwrap();

    for (vid, title) in [
        ("2RLXyo7Bf54", "Kangana Tera Nee 2.0"),
        ("zlRiQ8-iZLk", "Secondary Test Track"),
    ] {
        let song = sample_song(vid, title, "Artist", false);
        let resolved = ctrl.resolve_playback_source(&song, false).await.unwrap();
        let mime = resolved.mime_type.clone().unwrap_or_default();
        let input = resolved.spec.input.clone();

        let (pkts, last_pts_ms, dur_ms) =
            tokio::task::spawn_blocking(move || -> (usize, i64, i64) {
                let mut dec = match input {
                    metrolist_media::player::MediaInput::HttpRange {
                        url,
                        headers,
                        known_size,
                        ext_hint,
                    } => {
                        let src = metrolist_media::HttpRangeMediaSource::new(
                            url, headers, known_size, None,
                        )
                        .unwrap();
                        metrolist_media::AudioDecoder::from_media_source(
                            Box::new(src),
                            ext_hint.as_deref(),
                        )
                        .unwrap()
                    }
                    metrolist_media::player::MediaInput::Sabr {
                        bootstrap,
                        prefetched,
                        ext_hint,
                    } => {
                        let src = metrolist_media::SabrMediaSource::new(
                            *bootstrap,
                            prefetched.map(|p| *p),
                        )
                        .unwrap();
                        metrolist_media::AudioDecoder::from_media_source(
                            Box::new(src),
                            ext_hint.as_deref(),
                        )
                        .unwrap()
                    }
                    other => panic!("unexpected resolved MediaInput for {vid}: {other:?}"),
                };
                let mut pkts = 0usize;
                while let Some(_pcm) = dec.next_pcm_f32().unwrap() {
                    pkts += 1;
                }
                (
                    pkts,
                    dec.last_pts_ms.unwrap_or(0),
                    dec.duration_ms.unwrap_or(0),
                )
            })
            .await
            .unwrap();

        eprintln!("  [{vid}] mime={mime} pkts={pkts} last_pts_ms={last_pts_ms} dur_ms={dur_ms}");
        assert!(
            last_pts_ms > 150_000,
            "{vid} stopped early at {last_pts_ms}ms (expected > 150000ms)"
        );
    }

    ctrl.clean_shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn core_error_http_preserves_reqwest_cause_chain() {
    use std::error::Error as _;
    use std::time::Duration;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);

    let client = metrolist_innertube::configure_http_builder(
        reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(3)),
        true,
    )
    .build()
    .unwrap();

    let err = client
        .get(format!("http://{addr}/core-http-probe"))
        .send()
        .await
        .expect_err("closed loopback port must fail");

    let outer = err.to_string();
    let formatted = metrolist_innertube::format_reqwest_error(&err);
    let mut causes = Vec::new();
    let mut src = err.source();
    while let Some(cause) = src {
        causes.push(cause.to_string());
        src = cause.source();
    }
    assert!(
        !causes.is_empty(),
        "expected underlying source cause chain on reqwest connect error: {outer}"
    );

    let core_err = metrolist_core::CoreError::from(err);
    let msg = core_err.to_string();
    assert!(msg.starts_with("HTTP error: "), "unexpected prefix: {msg}");
    assert!(msg.contains(&outer), "missing outer URL error in `{msg}`");
    assert!(
        msg.contains(&formatted),
        "missing full formatted cause chain `{formatted}` in `{msg}`"
    );
    for cause in &causes {
        assert!(
            msg.contains(cause),
            "missing inner cause `{cause}` in `{msg}`"
        );
    }
}
