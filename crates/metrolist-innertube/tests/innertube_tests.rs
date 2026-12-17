use std::collections::HashSet;
use std::path::PathBuf;

use metrolist_innertube::cipher::{eval_unary_string_fn, extract_sts};
use metrolist_innertube::parsers::{
    parse_album_page, parse_artist_header_counts, parse_display_count, parse_item,
    parse_playlist_page,
};
use metrolist_innertube::sabr::{
    ProtoWriter, SabrBootstrap, SabrFormatId, encode_sabr_request, parse_ump_response,
    ump_part_type,
};
use metrolist_innertube::{
    AudioQuality, ContentHints, Format, InnerTubeClient, PlayerResponse, StreamResolver,
    StreamTransport, YTItem, YouTubeLocale, sapisid_auth_header_at, select_best_audio_format,
};
use serde_json::{Map, Value};

fn fixture_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("metrolist-ref")
        .join(rel)
}

#[test]
fn parses_sapisidhash_deterministically() {
    let header = sapisid_auth_header_at(
        "https://music.youtube.com",
        "test-sapisid-token",
        1_700_000_000,
    );
    assert!(header.starts_with("SAPISIDHASH 1700000000_"));
    assert_eq!(header.len(), "SAPISIDHASH 1700000000_".len() + 40);
}

#[test]
fn parses_greyed_album_and_playlist_header_fixtures() {
    let greyed_path = fixture_path("shared/src/desktopTest/resources/youtube/greyed-album.json");
    if greyed_path.is_file() {
        let val: Value =
            serde_json::from_str(&std::fs::read_to_string(greyed_path).unwrap()).unwrap();
        let (album, songs) = parse_album_page(&val, "MPREb_test");
        assert!(album.is_some());
        assert!(!songs.is_empty());
    }

    for name in [
        "playlist-header-album.json",
        "playlist-header-curated.json",
        "playlist-header-large.json",
        "playlist-header-user.json",
    ] {
        let p = fixture_path(&format!("shared/src/desktopTest/resources/youtube/{name}"));
        if p.is_file() {
            let val: Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
            let (header, _) = parse_playlist_page(&val, "PLtest");
            let hdr = header.unwrap();
            assert!(!hdr.title.is_empty());
        }
    }
}

#[test]
fn parses_unavailable_playlist_and_greyed_rows() {
    for name in [
        "unavailable-playlist.json",
        "unavailable-playlist-continuation.json",
    ] {
        let p = fixture_path(&format!("shared/src/desktopTest/resources/youtube/{name}"));
        if !p.is_file() {
            continue;
        }
        let val: Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
        let arr = val["contents"][0]["musicPlaylistShelfRenderer"]["contents"]
            .as_array()
            .unwrap();
        for row in arr {
            let parsed = parse_item(row);
            assert!(matches!(parsed, Some(YTItem::Song(_))));
            if let Some(YTItem::Song(s)) = parsed {
                assert!(!s.is_unavailable);
                assert!(s.playlist_set_video_id.is_some());
            }
        }

        // Row without flexColumns / title and null metadata must remain marked unavailable.
        if let Some(first) = arr.first() {
            let mut obj = first["musicResponsiveListItemRenderer"]
                .as_object()
                .unwrap()
                .clone();
            for k in [
                "thumbnail",
                "flexColumns",
                "fixedColumns",
                "overlay",
                "navigationEndpoint",
                "onTap",
            ] {
                obj.insert(k.into(), Value::Null);
            }
            let mut wrap = Map::new();
            wrap.insert("musicResponsiveListItemRenderer".into(), Value::Object(obj));
            let expected_id =
                first["musicResponsiveListItemRenderer"]["playlistItemData"]["videoId"]
                    .as_str()
                    .unwrap()
                    .to_string();
            let expected_set_id =
                first["musicResponsiveListItemRenderer"]["playlistItemData"]["playlistSetVideoId"]
                    .as_str()
                    .map(str::to_string);
            let parsed = parse_item(&Value::Object(wrap)).unwrap();
            match parsed {
                YTItem::Song(s) => {
                    assert!(s.is_unavailable);
                    assert_eq!(s.id, expected_id);
                    assert_eq!(s.playlist_set_video_id, expected_set_id);
                }
                _ => panic!("Expected unavailable SongItem"),
            }
        }
    }
}

#[test]
fn parses_all_27_locale_artist_count_fixtures() {
    let dir = fixture_path("shared/src/jvmSharedTest/resources/youtube/artist-counts");
    if !dir.is_dir() {
        return;
    }
    let mut tested = 0usize;
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let val: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let (subs, listeners) = parse_artist_header_counts(&val);
        assert!(subs.is_some(), "missing subs in {}", path.display());
        assert!(
            listeners.is_some(),
            "missing listeners in {}",
            path.display()
        );
        tested += 1;
    }
    assert!(tested >= 25);
}

#[test]
fn parses_display_counts_and_rejects_approximate_units() {
    assert_eq!(parse_display_count(Some("1,234 songs")), Some(1234));
    assert_eq!(parse_display_count(Some("1,23,456 tracks")), Some(123456));
    assert_eq!(parse_display_count(Some("1.2K songs")), None);
}

#[test]
fn solves_youtube_cipher_and_n_parameter_in_boa_vm() {
    let sample_player_js = r#"
        var g = { signatureTimestamp: 20455 };
        var sigHelper = {
            r: function(a) { a.reverse(); },
            s: function(a, b) { return a.splice(0, b); }
        };
        var decSig = function(a) {
            a = a.split("");
            sigHelper.r(a);
            return a.join("");
        };
        var nFunc = function(a) {
            var b = a.split("");
            return b.reverse().join("") + "_ok";
        };
    "#;
    assert_eq!(extract_sts(sample_player_js), Some(20455));
    assert_eq!(
        eval_unary_string_fn(sample_player_js, "decSig", "abcde").unwrap(),
        "edcba"
    );
    assert_eq!(
        eval_unary_string_fn(sample_player_js, "nFunc", "xyz").unwrap(),
        "zyx_ok"
    );
}

#[test]
fn format_selector_prefers_original_audio_over_higher_bitrate_dub() {
    // base64 of protobuf { field 1 = { field 1 = "acont", field 2 = "original" } }
    // field1 tag=0x0a len=0x11; sub: 0x0a 0x05 "acont" 0x12 0x08 "original"
    fn encode_xtags_original() -> String {
        // Hand-crafted base64 for exact byte sequence: 0a 11 0a 05 61 63 6f 6e 74 12 08 6f 72 69 67 69 6e 61 6c
        "ChEKBWFjb250EghvcmlnaW5hbA==".to_string()
    }
    fn fmt(itag: i32, bitrate: i64, xtags: Option<String>) -> Format {
        Format {
            itag,
            url: Some(format!(
                "https://rr1.googlevideo.com/videoplayback?itag={itag}"
            )),
            signature_cipher: None,
            cipher: None,
            mime_type: "audio/webm; codecs=\"opus\"".into(),
            bitrate,
            average_bitrate: None,
            width: None,
            height: None,
            last_modified: None,
            content_length: None,
            approx_duration_ms: None,
            quality: None,
            fps: None,
            audio_sample_rate: Some("48000".into()),
            audio_channels: Some(2),
            loudness_db: None,
            xtags,
            audio_track: None,
            is_drc: None,
        }
    }

    let orig = fmt(251, 130_000, Some(encode_xtags_original()));
    let dub = fmt(774, 256_000, None);
    let chosen = select_best_audio_format(&[dub, orig], AudioQuality::High, true).unwrap();
    assert_eq!(chosen.itag, 251);
}

#[test]
fn sabr_request_and_ump_frame_roundtrip() {
    let bootstrap = SabrBootstrap {
        video_id: "dQw4w9WgXcQ".into(),
        server_abr_streaming_url: "https://rr1.googlevideo.com/videoplayback".into(),
        ustreamer_config: vec![1, 2, 3],
        client_proto_id: 5,
        client_version: "21.26.4".into(),
        audio_format: SabrFormatId {
            itag: 251,
            last_modified: 12345,
            xtags: None,
        },
        discard_video_format: SabrFormatId {
            itag: 137,
            last_modified: 11111,
            xtags: None,
        },
        discard_video_height: 720,
        duration_ms: 212_000,
        is_drc: false,
        audio_track_id: None,
        po_token: None,
        user_agent: "Test".into(),
        origin: "https://www.youtube.com".into(),
    };
    let req = encode_sabr_request(&bootstrap, 0, false, &[], None, &[], &HashSet::new());
    assert!(!req.is_empty());

    // Build synthetic UMP frame: MEDIA_HEADER(hid=7, itag=251) -> MEDIA(hid=7, b"opus") -> MEDIA_END(hid=7)
    let mut mh = ProtoWriter::default();
    mh.int32(1, 7);
    mh.int32(3, 251);
    mh.int64(11, 0);
    mh.int64(12, 5000);
    let mh_bytes = mh.into_bytes();

    let mut raw_ump = Vec::new();
    raw_ump.push(ump_part_type::MEDIA_HEADER as u8);
    raw_ump.push(mh_bytes.len() as u8);
    raw_ump.extend_from_slice(&mh_bytes);

    raw_ump.push(ump_part_type::MEDIA as u8);
    raw_ump.push(5); // headerId (1 byte) + "opus" (4 bytes)
    raw_ump.push(7);
    raw_ump.extend_from_slice(b"opus");

    raw_ump.push(ump_part_type::MEDIA_END as u8);
    raw_ump.push(1);
    raw_ump.push(7);

    let events = parse_ump_response(&raw_ump).unwrap();
    assert_eq!(events.len(), 2);
}

#[test]
fn player_response_decodes_stringified_numbers_and_skips_malformed_formats() {
    let payload = serde_json::json!({
        "playabilityStatus": { "status": "OK" },
        "streamingData": {
            "expiresInSeconds": "21540",
            "formats": [
                {
                    "itag": "18",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=18",
                    "mimeType": "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
                    "bitrate": "500000",
                    "contentLength": 1234567
                }
            ],
            "adaptiveFormats": [
                {
                    "itag": 251,
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=251",
                    "mimeType": "audio/webm; codecs=\"opus\"",
                    "bitrate": "131072",
                    "averageBitrate": "128000",
                    "lastModified": 1700000000000000i64,
                    "contentLength": "3456789",
                    "approxDurationMs": 176000,
                    "audioSampleRate": 48000,
                    "audioChannels": "2",
                    "loudnessDb": "-4.5"
                },
                "malformed_entry"
            ]
        },
        "videoDetails": {
            "videoId": "2RLXyo7Bf54",
            "title": "Kangana Tera Nee 2.0",
            "lengthSeconds": 176
        }
    });
    let parsed: PlayerResponse = serde_json::from_value(payload).unwrap();
    let sd = parsed.streaming_data.unwrap();
    assert_eq!(sd.expires_in_seconds, Some(21540));
    assert_eq!(sd.adaptive_formats.len(), 1);
    let f = &sd.adaptive_formats[0];
    assert_eq!(f.itag, 251);
    assert_eq!(f.bitrate, 131072);
    assert_eq!(f.average_bitrate, Some(128000));
    assert_eq!(f.content_length.as_deref(), Some("3456789"));
    assert_eq!(f.approx_duration_ms.as_deref(), Some("176000"));
    assert_eq!(f.audio_sample_rate.as_deref(), Some("48000"));
    assert_eq!(f.audio_channels, Some(2));
    assert_eq!(
        parsed.video_details.unwrap().length_seconds.as_deref(),
        Some("176")
    );
}

#[test]
fn album_page_propagates_artwork_and_artist_to_songs() {
    let payload = serde_json::json!({
        "header": {
            "musicResponsiveHeaderRenderer": {
                "title": { "runs": [{ "text": "Kangana Tera Nee 2.0" }] },
                "straplineTextOne": {
                    "runs": [{
                        "text": "Abeer Arora",
                        "navigationEndpoint": {
                            "browseEndpoint": {
                                "browseId": "UCtestArtist123",
                                "browseEndpointContextSupportedConfigs": {
                                    "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_ARTIST" }
                                }
                            }
                        }
                    }]
                },
                "subtitle": { "runs": [{ "text": "Single" }, { "text": " • " }, { "text": "2024" }] },
                "thumbnail": {
                    "musicThumbnailRenderer": {
                        "thumbnail": {
                            "thumbnails": [{ "url": "https://lh3.googleusercontent.com/album-art=w544-h544" }]
                        }
                    }
                }
            }
        },
        "contents": {
            "singleColumnBrowseResultsRenderer": {
                "tabs": [{
                    "tabRenderer": {
                        "content": {
                            "sectionListRenderer": {
                                "contents": [{
                                    "musicShelfRenderer": {
                                        "contents": [{
                                            "musicResponsiveListItemRenderer": {
                                                "playlistItemData": { "videoId": "2RLXyo7Bf54" },
                                                "flexColumns": [{
                                                    "musicResponsiveListItemFlexColumnRenderer": {
                                                        "text": {
                                                            "runs": [{
                                                                "text": "Kangana Tera Nee 2.0",
                                                                "navigationEndpoint": { "watchEndpoint": { "videoId": "2RLXyo7Bf54" } }
                                                            }]
                                                        }
                                                    }
                                                }],
                                                "fixedColumns": [{
                                                    "musicResponsiveListItemFixedColumnRenderer": {
                                                        "text": { "runs": [{ "text": "2:56" }] }
                                                    }
                                                }]
                                            }
                                        }]
                                    }
                                }]
                            }
                        }
                    }
                }]
            }
        }
    });
    let (album, songs) = parse_album_page(&payload, "MPREb_test");
    let album = album.expect("album header parsed");
    assert_eq!(album.artists.len(), 1);
    assert_eq!(album.artists[0].name, "Abeer Arora");
    assert_eq!(album.year, Some(2024));
    assert_eq!(songs.len(), 1);
    let s = &songs[0];
    assert_eq!(
        s.thumbnail.as_deref(),
        Some("https://lh3.googleusercontent.com/album-art=w544-h544")
    );
    assert_eq!(s.artists.len(), 1);
    assert_eq!(s.artists[0].name, "Abeer Arora");
    assert_eq!(
        s.album.as_ref().map(|a| a.name.as_str()),
        Some("Kangana Tera Nee 2.0")
    );
    assert_eq!(s.year, Some(2024));
}

#[test]
fn parses_item_section_search_summary_and_video_types() {
    use metrolist_innertube::parsers::{parse_browse_page, parse_search_summary};
    let payload = serde_json::json!({
        "contents": {
            "tabbedSearchResultsRenderer": {
                "tabs": [{
                    "tabRenderer": {
                        "content": {
                            "sectionListRenderer": {
                                "contents": [
                                    {
                                        "musicCardShelfRenderer": {
                                            "title": { "runs": [{ "text": "Kangana Tera Nee 2.0" }] },
                                            "subtitle": {
                                                "runs": [
                                                    { "text": "Song • " },
                                                    {
                                                        "text": "Abeer Arora",
                                                        "navigationEndpoint": {
                                                            "browseEndpoint": {
                                                                "browseId": "UC_abeer",
                                                                "browseEndpointContextSupportedConfigs": {
                                                                    "browseEndpointContextMusicConfig": { "pageType": "MUSIC_PAGE_TYPE_ARTIST" }
                                                                }
                                                            }
                                                        }
                                                    },
                                                    { "text": " • 2:56" }
                                                ]
                                            },
                                            "onTap": { "watchEndpoint": { "videoId": "2RLXyo7Bf54" } }
                                        }
                                    },
                                    {
                                        "itemSectionRenderer": {
                                            "contents": [{
                                                "musicResponsiveListItemRenderer": {
                                                    "flexColumns": [
                                                        {
                                                            "musicResponsiveListItemFlexColumnRenderer": {
                                                                "text": {
                                                                    "runs": [{
                                                                        "text": "Kangna",
                                                                        "navigationEndpoint": {
                                                                            "watchEndpoint": {
                                                                                "videoId": "xJBXykszan0",
                                                                                "watchEndpointMusicSupportedConfigs": {
                                                                                    "watchEndpointMusicConfig": { "musicVideoType": "MUSIC_VIDEO_TYPE_ATV" }
                                                                                }
                                                                            }
                                                                        }
                                                                    }]
                                                                }
                                                            }
                                                        },
                                                        {
                                                            "musicResponsiveListItemFlexColumnRenderer": {
                                                                "text": { "runs": [{ "text": "Song" }, { "text": " • " }, { "text": "Dr Zeus" }, { "text": " • 3:31" }] }
                                                            }
                                                        }
                                                    ]
                                                }
                                            }]
                                        }
                                    },
                                    {
                                        "itemSectionRenderer": {
                                            "contents": [{
                                                "musicResponsiveListItemRenderer": {
                                                    "overlay": {
                                                        "musicItemThumbnailOverlayRenderer": {
                                                            "content": {
                                                                "musicPlayButtonRenderer": {
                                                                    "playNavigationEndpoint": {
                                                                        "watchEndpoint": {
                                                                            "videoId": "zlRiQ8-iZLk",
                                                                            "watchEndpointMusicSupportedConfigs": {
                                                                                "watchEndpointMusicConfig": { "musicVideoType": "MUSIC_VIDEO_TYPE_UGC" }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    },
                                                    "flexColumns": [
                                                        {
                                                            "musicResponsiveListItemFlexColumnRenderer": {
                                                                "text": { "runs": [{ "text": "Kangna Tera Ni (Lyrics)" }] }
                                                            }
                                                        },
                                                        {
                                                            "musicResponsiveListItemFlexColumnRenderer": {
                                                                "text": { "runs": [{ "text": "Video" }, { "text": " • " }, { "text": "Cloudx" }, { "text": " • 3:41" }] }
                                                            }
                                                        }
                                                    ]
                                                }
                                            }]
                                        }
                                    }
                                ]
                            }
                        }
                    }
                }]
            }
        }
    });

    let summary = parse_search_summary(&payload);
    assert_eq!(summary.summaries.len(), 3);
    assert_eq!(summary.summaries[0].title, "Top result");
    assert!(summary.summaries[0].is_top_result);
    assert_eq!(summary.summaries[1].title, "Songs");
    assert_eq!(summary.summaries[2].title, "Videos");
    if let YTItem::Song(vid) = &summary.summaries[2].items[0] {
        assert!(vid.is_video_song());
        assert_eq!(vid.duration, Some(221));
    } else {
        panic!("expected Video SongItem");
    }

    let browse_cont = serde_json::json!({
        "continuationContents": {
            "musicShelfContinuation": {
                "contents": [{
                    "musicResponsiveListItemRenderer": {
                        "playlistItemData": { "videoId": "zlRiQ8-iZLk" },
                        "flexColumns": [
                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Kangna Tera Ni" }] } } },
                            { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Video" }, { "text": " • " }, { "text": "3:41" }] } } }
                        ]
                    }
                }],
                "continuations": [{ "nextContinuationData": { "continuation": "NEXT_TOK" } }]
            }
        }
    });
    let page = parse_browse_page(&browse_cont);
    assert_eq!(page.sections.len(), 1);
    assert_eq!(page.continuation.as_deref(), Some("NEXT_TOK"));
}

#[tokio::test]
#[ignore = "requires live YouTube Music network access"]
async fn live_stream_resolution_for_reported_video() {
    let client = InnerTubeClient::new(YouTubeLocale::resolve("US", "en")).unwrap();
    let resolver = StreamResolver::new(client.clone(), None);
    for c in metrolist_innertube::YouTubeClient::ALL_PLAYBACK_CANDIDATES {
        let t0 = std::time::Instant::now();
        let res = resolver
            .resolve(
                "2RLXyo7Bf54",
                ContentHints::default(),
                AudioQuality::Auto,
                Some(c.id),
            )
            .await;
        match res {
            Ok(s) => eprintln!(
                "  [OK  {:>4}ms] {:<28} itag={} fmt={} clen={:?}",
                t0.elapsed().as_millis(),
                c.id,
                s.format.itag,
                match &s.transport {
                    StreamTransport::DirectUrl { .. } => "DirectUrl",
                    StreamTransport::Sabr { .. } => "Sabr",
                    StreamTransport::Hls { .. } => "Hls",
                },
                s.format.content_length
            ),
            Err(e) => eprintln!(
                "  [ERR {:>4}ms] {:<28} {}",
                t0.elapsed().as_millis(),
                c.id,
                e
            ),
        }
    }
    for vid in ["2RLXyo7Bf54", "dQw4w9WgXcQ"] {
        let t0 = std::time::Instant::now();
        let stream = resolver
            .resolve(vid, ContentHints::default(), AudioQuality::Auto, None)
            .await
            .unwrap_or_else(|e| panic!("failed to resolve {vid}: {e}"));
        eprintln!(
            "Auto-Resolved {vid} in {}ms via {} (itag={}, transport={})",
            t0.elapsed().as_millis(),
            stream.client_id,
            stream.format.itag,
            match &stream.transport {
                StreamTransport::DirectUrl { .. } => "DirectUrl",
                StreamTransport::Sabr { .. } => "Sabr",
                StreamTransport::Hls { .. } => "Hls",
            }
        );
        match &stream.transport {
            StreamTransport::Sabr {
                bootstrap,
                prefetched,
                ..
            } => {
                let bytes = if let Some(pre) = prefetched {
                    pre.initial_bytes.len()
                } else {
                    let mut sess =
                        metrolist_innertube::sabr::SabrStreamSession::new((**bootstrap).clone());
                    sess.fetch_next_bytes(client.http()).await.unwrap().len()
                };
                eprintln!("  SABR Turn 0 prefetched bytes: {bytes}");
                assert!(bytes > 1024);
            }
            StreamTransport::DirectUrl { url } => {
                let resp = client
                    .http()
                    .get(url)
                    .header("User-Agent", &stream.user_agent)
                    .header("Range", "bytes=0-32767")
                    .send()
                    .await
                    .unwrap();
                assert!(
                    resp.status().is_success(),
                    "DirectUrl status {}",
                    resp.status()
                );
                assert!(resp.bytes().await.unwrap().len() > 1024);
            }
            StreamTransport::Hls { manifest_url } => {
                assert!(!manifest_url.is_empty());
            }
        }
    }
}

#[tokio::test]
#[ignore = "requires live YouTube Music network access"]
async fn live_album_metadata_and_artwork_for_reported_track() {
    let client = InnerTubeClient::new(YouTubeLocale::resolve("US", "en")).unwrap();
    let resolver = StreamResolver::new(client.clone(), None);
    let repo = metrolist_innertube::YouTubeRepository::new(client, resolver, None);
    let summary = repo.search_summary("kangana tera nee 2.0").await.unwrap();
    let album_id = summary
        .summaries
        .iter()
        .flat_map(|s| s.items.iter())
        .find_map(|it| match it {
            YTItem::Album(a) => Some(a.id.clone()),
            _ => None,
        })
        .expect("found Kangana Tera Nee 2.0 album in search");
    let (album, songs) = repo.album(&album_id).await.unwrap();
    let album = album.expect("album metadata present");
    assert!(album.thumbnail.is_some(), "album thumbnail present");
    assert!(!album.artists.is_empty(), "album artist present");
    assert!(!songs.is_empty(), "album has tracks");
    for s in &songs {
        assert!(s.thumbnail.is_some(), "track {} inherits album cover", s.id);
        assert!(!s.artists.is_empty(), "track {} inherits artist", s.id);
    }
    eprintln!(
        "Album '{}' ({}) -> artist='{}', tracks={}, track0.thumb={:?}",
        album.title,
        album.id,
        album.artists[0].name,
        songs.len(),
        songs[0].thumbnail
    );
}

#[tokio::test]
#[ignore = "requires live YouTube Music network access"]
async fn live_search_and_explore_diagnostics() {
    let client = InnerTubeClient::new(YouTubeLocale::resolve("US", "en")).unwrap();
    let resolver = StreamResolver::new(client.clone(), None);
    let repo = metrolist_innertube::YouTubeRepository::new(client.clone(), resolver, None);

    let raw_all = client
        .search(
            &metrolist_innertube::YouTubeClient::WEB_REMIX,
            Some("kangana teri ni"),
            None,
            None,
        )
        .await
        .unwrap();
    let sl_keys: Vec<String> = raw_all
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|w| w.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(",")))
                .collect()
        })
        .unwrap_or_default();
    eprintln!("RAW search_summary sectionList keys: {sl_keys:?}");

    if let Some(arr) = raw_all
        .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(Value::as_array)
    {
        for (i, w) in arr.iter().enumerate() {
            if let Some(isec) = w.get("itemSectionRenderer").and_then(|v| v.get("contents")).and_then(Value::as_array) {
                let inner_keys: Vec<String> = isec
                    .iter()
                    .filter_map(|x| x.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(",")))
                    .collect();
                eprintln!("  itemSectionRenderer[{i}] ({} items) inner keys: {inner_keys:?}", isec.len());
            } else if let Some(ms) = w.get("musicShelfRenderer") {
                let title = ms.pointer("/title/runs/0/text").and_then(Value::as_str);
                let cnt = ms.get("contents").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                let has_cont = ms.get("continuations").is_some();
                eprintln!("  musicShelfRenderer[{i}] title={title:?} count={cnt} has_cont={has_cont}");
            } else if let Some(card) = w.get("musicCardShelfRenderer") {
                let title = card.pointer("/header/musicCardShelfHeaderBasicRenderer/title/runs/0/text").and_then(Value::as_str);
                let cnt = card.get("contents").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                eprintln!("  musicCardShelfRenderer[{i}] title={title:?} nested_count={cnt}");
            }
        }
    }

    let parsed_summary = metrolist_innertube::parsers::parse_search_summary(&raw_all);
    eprintln!(
        "PARSED search_summary groups ({}):",
        parsed_summary.summaries.len()
    );
    for g in &parsed_summary.summaries {
        eprintln!(
            "  group '{}' (top={}): {} items",
            g.title,
            g.is_top_result,
            g.items.len()
        );
        for it in g.items.iter().take(5) {
            eprintln!(
                "    - [{}] {}",
                match it {
                    YTItem::Song(s) =>
                        if s.is_video_song() {
                            "VideoSong"
                        } else {
                            "Song"
                        },
                    YTItem::Album(_) => "Album",
                    YTItem::Artist(_) => "Artist",
                    YTItem::Playlist(_) => "Playlist",
                    YTItem::Podcast(_) => "Podcast",
                    YTItem::Episode(_) => "Episode",
                    YTItem::Browse(_) => "Browse",
                },
                it.title()
            );
        }
    }

    for filter in [
        metrolist_innertube::SearchFilter::Song,
        metrolist_innertube::SearchFilter::Video,
        metrolist_innertube::SearchFilter::Album,
    ] {
        let raw_f = client
            .search(
                &metrolist_innertube::YouTubeClient::WEB_REMIX,
                Some("kangana teri ni"),
                Some(filter.params()),
                None,
            )
            .await
            .unwrap();
        let f_keys: Vec<String> = raw_f
            .pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|w| w.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(",")))
                    .collect()
            })
            .unwrap_or_default();
        let parsed_f = metrolist_innertube::parsers::parse_browse_page(&raw_f);
        let total_items: usize = parsed_f.sections.iter().map(|s| s.items.len()).sum();
        eprintln!(
            "FILTER {:?} raw_keys={f_keys:?} parsed_sections={} total_items={} cont={}",
            filter,
            parsed_f.sections.len(),
            total_items,
            parsed_f.continuation.is_some()
        );
        for sec in &parsed_f.sections {
            for it in sec.items.iter().take(5) {
                match it {
                    YTItem::Song(s) => eprintln!(
                        "  item [Song video={} dur={:?}] id={} title='{}' artists='{}'",
                        s.is_video_song(),
                        s.duration,
                        s.id,
                        s.title,
                        s.artists
                            .iter()
                            .map(|a| a.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    other => eprintln!("  item [other] title='{}'", other.title()),
                }
            }
        }
        if matches!(filter, metrolist_innertube::SearchFilter::Video)
            && let Some(YTItem::Song(vid)) = parsed_f.sections.first().and_then(|s| s.items.first())
        {
            for want_v in [false, true] {
                let res = metrolist_innertube::StreamResolver::new(client.clone(), None)
                    .resolve(
                        &vid.id,
                        ContentHints {
                            want_video: want_v,
                            ..Default::default()
                        },
                        AudioQuality::Auto,
                        None,
                    )
                    .await;
                eprintln!(
                    "  Video resolve {} (want_video={want_v}): {:?}",
                    vid.id,
                    res.as_ref().map(|s| (
                        &s.client_id,
                        s.format.itag,
                        s.format.mime_type.as_str()
                    ))
                );
            }
        }
    }

    for (bid, prm) in [
        ("FEmusic_new_releases_videos", None),
        ("FEmusic_moods_and_genres", None),
        (
            "FEmusic_moods_and_genres_category",
            Some("ggMPOg1uX1JOQWZFeDByc2Jm"),
        ),
        ("FEmusic_charts", None),
        ("FEmusic_non_music_audio", None),
    ] {
        let raw_b = client
            .browse(
                &metrolist_innertube::YouTubeClient::WEB_REMIX,
                Some(bid),
                prm,
                None,
                false,
            )
            .await
            .unwrap();
        let parsed_b = metrolist_innertube::parsers::parse_browse_page(&raw_b);
        eprintln!(
            "BROWSE {bid} params={prm:?} -> title={:?} sections={} total_items={} cont={}",
            parsed_b.title,
            parsed_b.sections.len(),
            parsed_b
                .sections
                .iter()
                .map(|s| s.items.len())
                .sum::<usize>(),
            parsed_b.continuation.is_some()
        );
        for sec in parsed_b.sections.iter().take(4) {
            eprintln!("  sec '{}' items={}", sec.title, sec.items.len());
        }
    }

    let explore = repo.explore().await.unwrap();
    eprintln!("EXPLORE sections ({}):", explore.sections.len());
    for s in &explore.sections {
        eprintln!(
            "  section '{}' browse_id={:?} items={}",
            s.title,
            s.browse_id,
            s.items.len()
        );
        for it in s.items.iter().take(5) {
            if let YTItem::Browse(b) = it {
                eprintln!("    Browse '{}' id={} params={:?}", b.title, b.id, b.params);
            }
        }
    }

    let sug = repo.search_suggestions("kangana teri").await.unwrap();
    eprintln!(
        "SUGGESTIONS queries={} recommended={}",
        sug.0.len(),
        sug.1.len()
    );
}

#[tokio::test]
#[ignore = "requires live YouTube Music network access"]
async fn live_sabr_multi_turn_diagnostics() {
    let client = InnerTubeClient::new(YouTubeLocale::resolve("US", "en")).unwrap();
    let resolver = StreamResolver::new(client.clone(), None);
    let stream = resolver
        .resolve(
            "2RLXyo7Bf54",
            ContentHints::default(),
            AudioQuality::Auto,
            Some("ANDROID_SABR"),
        )
        .await
        .unwrap();
    let StreamTransport::Sabr {
        bootstrap,
        prefetched,
        ..
    } = stream.transport
    else {
        panic!("expected Sabr");
    };
    let mut sess = if let Some(pre) = prefetched {
        eprintln!("Turn 0 prefetched: {} bytes", pre.initial_bytes.len());
        pre.session
    } else {
        metrolist_innertube::sabr::SabrStreamSession::new(*bootstrap)
    };
    for turn in 1..15 {
        if sess.is_ended() {
            eprintln!("Session ended cleanly before turn {turn}");
            break;
        }
        match sess.fetch_next_bytes(client.http()).await {
            Ok(b) => eprintln!(
                "Turn {turn}: got {} bytes (ended={})",
                b.len(),
                sess.is_ended()
            ),
            Err(e) => {
                eprintln!("Turn {turn}: ERR {e}");
                break;
            }
        }
    }
}

async fn read_http1_request(stream: &mut tokio::net::TcpStream) -> String {
    use tokio::io::AsyncReadExt;

    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 1024];
    let header_end = loop {
        let n = tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut tmp))
            .await
            .expect("timed out reading HTTP headers")
            .expect("read HTTP headers");
        assert!(n > 0, "unexpected EOF while reading HTTP headers");
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };

    let headers_str = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let content_length = headers_str
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.trim().eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);

    while buf.len() < header_end + content_length {
        let n = tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut tmp))
            .await
            .expect("timed out reading HTTP body")
            .expect("read HTTP body");
        assert!(n > 0, "unexpected EOF while reading HTTP body");
        buf.extend_from_slice(&tmp[..n]);
    }

    headers_str
}

#[tokio::test]
async fn format_reqwest_error_and_innertube_http_preserve_cause_chain() {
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
        .get(format!("http://{addr}/innertube-http-probe"))
        .send()
        .await
        .expect_err("closed loopback port must fail");

    let outer = err.to_string();
    let formatted = metrolist_innertube::format_reqwest_error(&err);
    assert!(
        formatted.contains(&outer),
        "formatted error `{formatted}` missing outer message `{outer}`"
    );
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
    for cause in &causes {
        assert!(
            formatted.contains(cause),
            "formatted error `{formatted}` missing cause `{cause}`"
        );
    }

    let wrapped = metrolist_innertube::InnerTubeError::from(err);
    let display = wrapped.to_string();
    assert_eq!(display, format!("HTTP error: {formatted}"));
}

#[test]
fn client_and_http_builders_succeed_without_default_crypto_provider() {
    use std::time::Duration;

    // Deliberately avoid calling rustls::crypto::CryptoProvider::install_default()
    // so Android-style builder configuration is exercised without global provider state.
    let _client = InnerTubeClient::new(YouTubeLocale::resolve("US", "en")).unwrap();
    let _h2 = metrolist_innertube::configure_http_builder(reqwest::Client::builder(), false)
        .build()
        .unwrap();
    let _h1 = metrolist_innertube::configure_http_builder(reqwest::Client::builder(), true)
        .build()
        .unwrap();
    let _built_h2 = metrolist_innertube::build_http_client(
        Duration::from_secs(5),
        Duration::from_secs(2),
        false,
    )
    .unwrap();
    let _built_h1 = metrolist_innertube::build_http_client(
        Duration::from_secs(5),
        Duration::from_secs(2),
        true,
    )
    .unwrap();
}

#[tokio::test]
async fn no_redirect_http_refuses_302_redirect() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();

    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        hits_srv.fetch_add(1, Ordering::SeqCst);
        let _req = read_http1_request(&mut stream).await;
        let resp = format!(
            "HTTP/1.1 302 Found\r\nLocation: http://{addr}/redirected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(resp.as_bytes()).await.unwrap();
        stream.shutdown().await.unwrap();
    });

    let client = InnerTubeClient::new(YouTubeLocale::resolve("US", "en")).unwrap();
    let resp = client
        .no_redirect_http()
        .get(format!("http://{addr}/start"))
        .send()
        .await
        .unwrap();

    assert_eq!(resp.status(), reqwest::StatusCode::FOUND);
    assert_eq!(
        resp.headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some(format!("http://{addr}/redirected").as_str())
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    server.await.unwrap();
}

#[tokio::test]
async fn post_endpoint_retries_connection_drop_with_http1_fallback() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_srv = attempts.clone();

    let server = tokio::spawn(async move {
        // Attempt 0: read request then drop connection abruptly without a response.
        let (mut stream0, _) = listener.accept().await.unwrap();
        attempts_srv.fetch_add(1, Ordering::SeqCst);
        let _req0 = read_http1_request(&mut stream0).await;
        drop(stream0);

        // Attempt 1: succeed with HTTP/1.1 200 JSON.
        let (mut stream1, _) = listener.accept().await.unwrap();
        attempts_srv.fetch_add(1, Ordering::SeqCst);
        let req1 = read_http1_request(&mut stream1).await;
        assert!(
            req1.starts_with("POST /youtubei/v1/browse?prettyPrint=false HTTP/1.1"),
            "unexpected request line: {req1}"
        );
        let body = r#"{"contents":{"recoveredViaFallback":true}}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream1.write_all(resp.as_bytes()).await.unwrap();
        stream1.shutdown().await.unwrap();
    });

    let client = InnerTubeClient::new(YouTubeLocale::resolve("US", "en"))
        .unwrap()
        .with_api_base(format!("http://{addr}/youtubei/v1"));
    let val = client
        .browse(
            &metrolist_innertube::YouTubeClient::WEB_REMIX,
            Some("FEmusic_home"),
            None,
            None,
            false,
        )
        .await
        .expect("attempt 1 fallback should succeed after attempt 0 connection drop");

    assert_eq!(
        val["contents"]["recoveredViaFallback"],
        serde_json::json!(true)
    );
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    server.await.unwrap();
}

#[tokio::test]
async fn post_endpoint_retries_503_then_succeeds_on_200() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_srv = attempts.clone();

    let server = tokio::spawn(async move {
        // Attempt 0: HTTP 503 Service Unavailable.
        let (mut stream0, _) = listener.accept().await.unwrap();
        attempts_srv.fetch_add(1, Ordering::SeqCst);
        let _req0 = read_http1_request(&mut stream0).await;
        let err_body = "unavailable";
        let resp0 = format!(
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            err_body.len(),
            err_body
        );
        stream0.write_all(resp0.as_bytes()).await.unwrap();
        stream0.shutdown().await.unwrap();

        // Attempt 1: HTTP 200 OK JSON.
        let (mut stream1, _) = listener.accept().await.unwrap();
        attempts_srv.fetch_add(1, Ordering::SeqCst);
        let req1 = read_http1_request(&mut stream1).await;
        assert!(
            req1.starts_with("POST /youtubei/v1/browse?prettyPrint=false HTTP/1.1"),
            "unexpected request line: {req1}"
        );
        let ok_body = r#"{"status":"ok_after_503"}"#;
        let resp1 = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            ok_body.len(),
            ok_body
        );
        stream1.write_all(resp1.as_bytes()).await.unwrap();
        stream1.shutdown().await.unwrap();
    });

    let client = InnerTubeClient::new(YouTubeLocale::resolve("US", "en"))
        .unwrap()
        .with_api_base(format!("http://{addr}/youtubei/v1"));
    let val = client
        .post_endpoint(
            &metrolist_innertube::YouTubeClient::WEB_REMIX,
            "browse",
            serde_json::json!({ "browseId": "FEmusic_home" }),
            false,
            false,
            &[],
            1024 * 1024,
        )
        .await
        .expect("503 followed by 200 must succeed via retry");

    assert_eq!(val["status"], serde_json::json!("ok_after_503"));
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    server.await.unwrap();
}

#[tokio::test]
async fn post_endpoint_fails_immediately_on_non_retryable_builder_error() {
    use std::time::{Duration, Instant};

    let client = InnerTubeClient::new(YouTubeLocale::resolve("US", "en"))
        .unwrap()
        .with_api_base("http://[::1");

    let t0 = Instant::now();
    let err = client
        .browse(
            &metrolist_innertube::YouTubeClient::WEB_REMIX,
            Some("FEmusic_home"),
            None,
            None,
            false,
        )
        .await
        .expect_err("malformed URL must fail with builder error");

    // Retry backoff starts at 400ms; builder errors must fail immediately without sleeping.
    assert!(
        t0.elapsed() < Duration::from_millis(350),
        "builder error should not retry/sleep, elapsed={:?}",
        t0.elapsed()
    );
    assert!(
        matches!(err, metrolist_innertube::InnerTubeError::Http(ref e) if e.is_builder()),
        "expected InnerTubeError::Http with is_builder() == true, got: {err}"
    );
}
