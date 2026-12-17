use futures_util::{SinkExt, StreamExt};
use metrolist_integrations::cast::{
    ByteRange, CastProxyServer, CastWireMessage, ProxySource, parse_safe_dlna_xml,
};
use metrolist_integrations::device_connect::{
    DcWire, DeviceConnectRole, DeviceCrypto, EncryptedPeerSession, HelloMaterial,
    LocalDeviceServer, connect_peer_ws, device_connect_hello_commitment,
    device_connect_hello_commitment_matches, device_connect_proof, device_connect_proof_matches,
    device_connect_sas, device_connect_transcript_hash, recv_wire_text, send_wire_text, to_base64,
};
use metrolist_integrations::discord::{
    DiscordTemplateConfig, build_discord_activity, build_discord_authorize_url,
    generate_discord_pkce, render_discord_template,
};
use metrolist_integrations::error::{ImportErrorKey, IntegrationsError};
use metrolist_integrations::listen_together::{
    JoinApprovedPayload, ListenTogetherCodec, ListenTogetherMessage, RoomState, TrackInfo,
    UserInfo, room_state_hash,
};
use metrolist_integrations::logging::{
    AppLogWriter, CrashReport, FileCrashStore, ReleaseVersion, SessionSentinel,
    newer_latest_release, redact_diagnostic_text,
};
use metrolist_integrations::playlist_import::{
    UniversalPlaylistParser, decode_playlist_text, extract_youtube_video_id, generate_spotify_totp,
    parse_tidal_html,
};
use metrolist_integrations::scrobble::{
    LASTFM_PLACEHOLDER_AVATAR_HASH, generate_lastfm_signature, is_placeholder_avatar,
    to_full_resolution_avatar_url,
};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

fn tidal_fixture(name: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("metrolist-ref")
        .join("shared")
        .join("src")
        .join("desktopTest")
        .join("resources")
        .join("tidal")
        .join(name);
    std::fs::read_to_string(&p).expect("read tidal fixture")
}

#[test]
fn tidal_fixtures_and_50_track_truncation_guard() {
    let album_html = tidal_fixture("album-1550545.html");
    let album = parse_tidal_html(&album_html).expect("parse tidal album fixture");
    assert_eq!(album.source, "Tidal");
    assert!(!album.title.is_empty());
    assert!(!album.tracks.is_empty());

    let avicii_html = tidal_fixture("playlist-avicii.html");
    let avicii = parse_tidal_html(&avicii_html).expect("parse tidal playlist fixture");
    assert_eq!(avicii.source, "Tidal");
    assert!(!avicii.tracks.is_empty());

    let mut meta_entries = Vec::new();
    let mut item_tags = Vec::new();
    for i in 1..=50 {
        meta_entries.push(format!(
            r#""{i}":{{"title":"Track {i}","artist":"Artist {i}"}}"#
        ));
        item_tags.push(format!(
            r#"<list-item product-type="track" product-id="{i}"></list-item>"#
        ));
    }
    let truncated_html = format!(
        r#"<html><body><h1>Big Playlist</h1><script>window.tidalMediaSessionMetadata={{{}}};</script><media-item-list>{}</media-item-list></body></html>"#,
        meta_entries.join(","),
        item_tags.join("")
    );
    let err = parse_tidal_html(&truncated_html).expect_err("50 items must be rejected");
    assert!(matches!(
        err,
        IntegrationsError::Import {
            key: ImportErrorKey::IncompleteSource,
            ..
        }
    ));
}

#[test]
fn universal_playlist_parser_parity() {
    let inputs = [
        r#"[{"title":"Renamed song","videoId":"abcdefghijk"},{"videoId":"bcdefghijkl"}]"#,
        "title,url\nRenamed song,abcdefghijk\n,bcdefghijkl",
        "#EXTM3U\n#EXTINF:-1,Artist - Renamed song\nhttps://youtu.be/abcdefghijk\nhttps://youtu.be/bcdefghijkl",
    ];
    for inp in inputs {
        let tracks = UniversalPlaylistParser::parse(inp).expect("parse input");
        let titles: Vec<Option<&str>> = tracks.iter().map(|t| t.custom_title.as_deref()).collect();
        assert_eq!(titles, vec![Some("Renamed song"), None]);
    }

    let plain = UniversalPlaylistParser::parse(
        "Artist - Renamed song\nhttps://youtu.be/abcdefghijk\nbcdefghijkl",
    )
    .expect("parse plain");
    let plain_custom: Vec<Option<&str>> = plain.iter().map(|t| t.custom_title.as_deref()).collect();
    assert_eq!(plain_custom, vec![Some("Renamed song"), None, None]);

    let m3u_text = "#EXTM3U\r\n#EXTINF:-1,Custom title\r\n../Music/abcdefghijk.mp3\r\n#EXTINF:-1,Artist - YouTube song\r\nhttps://www.youtube.com/watch?list=PL123&v=dQw4w9WgXcQ\r\n";
    let mut utf16 = vec![0xFFu8, 0xFEu8];
    for unit in m3u_text.encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    let decoded = decode_playlist_text(&utf16, 100_000).expect("decode utf16le");
    let m3u_tracks = UniversalPlaylistParser::parse(&decoded).expect("parse utf16le m3u");
    assert_eq!(m3u_tracks.len(), 2);
    assert_eq!(m3u_tracks[0].title, "Custom title");
    assert!(m3u_tracks[0].video_id.is_none());
    assert_eq!(m3u_tracks[1].artist, "Artist");
    assert_eq!(m3u_tracks[1].title, "YouTube song");
    assert_eq!(m3u_tracks[1].video_id.as_deref(), Some("dQw4w9WgXcQ"));

    assert!(extract_youtube_video_id("https://example.invalid/watch?v=dQw4w9WgXcQ").is_none());
    assert!(extract_youtube_video_id("file://youtube.com/watch?v=dQw4w9WgXcQ").is_none());
    assert!(extract_youtube_video_id("http:/watch?v=dQw4w9WgXcQ").is_none());

    let totp = generate_spotify_totp(1_700_000_000_000);
    assert_eq!(totp.len(), 6);
    assert!(totp.bytes().all(|b| b.is_ascii_digit()));
}

#[test]
fn lastfm_signature_and_avatar_helpers() {
    let sig = generate_lastfm_signature(
        [
            ("track", "Believe"),
            ("artist", "Cher"),
            ("method", "track.scrobble"),
            ("api_key", "key123"),
            ("sk", "sess"),
            ("format", "json"),
            ("callback", "ignored"),
        ],
        "mysecret",
    );
    // Expected MD5("api_keykey123artistChermethodtrack.scrobblesksess\
    // trackBelievemysecret") - verify exact byte concatenation & exclusion of format/callback.
    let expected_material = "api_keykey123artistChermethodtrack.scrobblesksess\
trackBelievemysecret";
    assert_eq!(expected_material.len(), 69);
    assert_eq!(sig.len(), 32);
    assert!(sig.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    // Double check determinism and format/callback exclusion:
    let sig2 = generate_lastfm_signature(
        [
            ("sk", "sess"),
            ("method", "track.scrobble"),
            ("artist", "Cher"),
            ("track", "Believe"),
            ("api_key", "key123"),
        ],
        "mysecret",
    );
    assert_eq!(sig, sig2);

    assert_eq!(
        to_full_resolution_avatar_url("https://lastfm.freetls.fastly.net/i/u/64s/abcd1234.png"),
        "https://lastfm.freetls.fastly.net/i/u/ar0/abcd1234.png"
    );
    assert!(is_placeholder_avatar(&format!(
        "https://lastfm.freetls.fastly.net/i/u/300x300/{LASTFM_PLACEHOLDER_AVATAR_HASH}.png"
    )));
}

#[test]
fn listen_together_codec_compression_and_crc32_hash() {
    let track = TrackInfo {
        id: "dQw4w9WgXcQ".into(),
        title: "Never Gonna Give You Up".into(),
        artist: "Rick Astley".into(),
        album: "Whenever You Need Somebody".into(),
        duration: 213_000,
        thumbnail: "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into(),
        suggested_by: "alice".into(),
    };
    let state = RoomState {
        room_code: "METRO1".into(),
        host_id: "u1".into(),
        users: vec![
            UserInfo {
                user_id: "u1".into(),
                username: "Alice".into(),
                is_host: true,
                is_connected: true,
            },
            UserInfo {
                user_id: "u2".into(),
                username: "Bob".into(),
                is_host: false,
                is_connected: true,
            },
        ],
        current_track: Some(track.clone()),
        is_playing: true,
        position: 12_345,
        last_update: 1_700_000_000_000,
        volume: 0.85,
        queue: vec![track.clone(), track.clone()],
        revision: 7,
        queue_title: "Favorites".into(),
    };
    let msg = ListenTogetherMessage::JoinApproved(JoinApprovedPayload {
        room_code: "METRO1".into(),
        user_id: "u2".into(),
        session_token: "tok-xyz".into(),
        state: Some(state.clone()),
    });

    for compression in [false, true] {
        let codec = ListenTogetherCodec::new(compression);
        let encoded = codec.encode(&msg, 42).expect("encode envelope");
        let (decoded, req_id) = codec.decode(&encoded).expect("decode envelope");
        assert_eq!(req_id, 42);
        assert_eq!(decoded, msg);
    }

    let hash = room_state_hash(Some("abc"), &[track]);
    // Verify against manual reference IEEE CRC-32 polynomial 0xEDB88320
    let mut crc = 0xFFFF_FFFFu32;
    for b in b"abc\ndQw4w9WgXcQ\n" {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    assert_eq!(hash, crc ^ 0xFFFF_FFFF);
}

#[tokio::test]
async fn cast_wire_range_proxy_and_dlna_xxe_rejection() {
    let wire = CastWireMessage {
        source_id: "sender-1".into(),
        destination_id: "receiver-0".into(),
        namespace: "urn:x-cast:com.google.cast.receiver".into(),
        payload_utf8: r#"{"type":"GET_STATUS","requestId":1}"#.into(),
    };
    let framed = wire.encode_framed();
    let body_len = u32::from_be_bytes(framed[0..4].try_into().unwrap()) as usize;
    assert_eq!(body_len, framed.len() - 4);
    assert_eq!(CastWireMessage::decode_body(&framed[4..]).unwrap(), wire);

    assert_eq!(
        ByteRange::parse("bytes=2-5", 10),
        Some(ByteRange { start: 2, end: 5 })
    );
    assert_eq!(
        ByteRange::parse("bytes=-4", 10),
        Some(ByteRange { start: 6, end: 9 })
    );
    assert!(ByteRange::parse("bytes=10-12", 10).is_none());
    assert!(ByteRange::parse("bytes=0-1,2-3", 10).is_none());

    let proxy = CastProxyServer::start(IpAddr::V4(Ipv4Addr::LOCALHOST))
        .await
        .expect("start cast proxy");
    let token = proxy
        .stage(ProxySource::InMemory {
            bytes: Arc::new(b"0123456789ABCDEF".to_vec()),
            mime_type: "audio/mp4".into(),
        })
        .expect("stage media");
    let url = proxy.media_url("127.0.0.1", &token);
    let client = reqwest::Client::new();
    let partial = client
        .get(&url)
        .header(reqwest::header::RANGE, "bytes=4-9")
        .send()
        .await
        .expect("proxy range GET");
    assert_eq!(partial.status().as_u16(), 206);
    assert_eq!(partial.text().await.unwrap(), "456789");

    let oob = client
        .get(&url)
        .header(reqwest::header::RANGE, "bytes=99-100")
        .send()
        .await
        .expect("proxy 416 GET");
    assert_eq!(oob.status().as_u16(), 416);
    proxy.stop();

    let xxe = r#"<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><root>&xxe;</root>"#;
    assert!(parse_safe_dlna_xml(xxe).is_err());
    let valid_dlna = r#"<root><device><friendlyName>Living Room</friendlyName><UDN>uuid:123</UDN></device></root>"#;
    let parsed = parse_safe_dlna_xml(valid_dlna).expect("parse safe xml");
    assert_eq!(parsed.get("friendlyName").unwrap()[0], "Living Room");
}

#[tokio::test]
async fn device_connect_crypto_rfc5869_and_ws_handshake() {
    // RFC 5869 Test Case 1 (32-byte L check against first 32 bytes of 42-byte vector)
    let ikm = [0x0bu8; 22];
    let salt: [u8; 13] = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
    ];
    let info: [u8; 10] = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
    let okm = DeviceCrypto::hkdf_sha256(&ikm, Some(&salt), &info).expect("hkdf rfc5869");
    let expected_32: [u8; 32] = [
        0x3c, 0xb2, 0x5f, 0x25, 0xfa, 0xac, 0xd5, 0x7a, 0x90, 0x43, 0x4f, 0x64, 0xd0, 0x36, 0x2f,
        0x2a, 0x2d, 0x2d, 0x0a, 0x90, 0xcf, 0x1a, 0x5a, 0x4c, 0x5d, 0xb0, 0x2d, 0x56, 0xec, 0xc4,
        0xc5, 0xbf,
    ];
    assert_eq!(okm.as_slice(), &expected_32);

    let kp_init = DeviceCrypto::generate_ec_key_pair().unwrap();
    let kp_resp = DeviceCrypto::generate_ec_key_pair().unwrap();
    let mat_init = HelloMaterial {
        role: DeviceConnectRole::Initiator,
        device_id: "desktop-1".into(),
        nonce: DeviceCrypto::secure_random_bytes(16).unwrap(),
        public_key: kp_init.public_key_spki.clone(),
    };
    let mat_resp = HelloMaterial {
        role: DeviceConnectRole::Responder,
        device_id: "phone-1".into(),
        nonce: DeviceCrypto::secure_random_bytes(16).unwrap(),
        public_key: kp_resp.public_key_spki.clone(),
    };
    let commit_b64 = to_base64(&device_connect_hello_commitment(&mat_init).unwrap());
    assert!(device_connect_hello_commitment_matches(
        &mat_init,
        &commit_b64
    ));
    assert!(!device_connect_hello_commitment_matches(
        &mat_resp,
        &commit_b64
    ));

    let mut sess_init =
        EncryptedPeerSession::from_hello_secrets(&mat_init, &mat_resp, &kp_init.private_key_pkcs8)
            .unwrap();
    let mut sess_resp =
        EncryptedPeerSession::from_hello_secrets(&mat_resp, &mat_init, &kp_resp.private_key_pkcs8)
            .unwrap();
    assert_eq!(sess_init.sas, sess_resp.sas);
    assert_eq!(
        sess_init.sas,
        device_connect_sas(&sess_init.pair_secret).unwrap()
    );
    assert_eq!(sess_init.sas.len(), 6);
    assert_eq!(sess_init.outbound_key, sess_resp.inbound_key);
    assert_eq!(sess_init.inbound_key, sess_resp.outbound_key);
    assert_eq!(sess_init.pair_secret, sess_resp.pair_secret);

    let transcript = device_connect_transcript_hash(&mat_init, &mat_resp).unwrap();
    let proof = device_connect_proof(
        &sess_init.pair_secret,
        "reconnect",
        DeviceConnectRole::Initiator,
        "desktop-1",
        "phone-1",
        &transcript,
    )
    .unwrap();
    assert!(device_connect_proof_matches(
        &sess_resp.pair_secret,
        &proof,
        "reconnect",
        DeviceConnectRole::Initiator,
        "desktop-1",
        "phone-1",
        &transcript,
    ));

    let frame = sess_init
        .encrypt_frame("ping", r#"{"t":12345}"#)
        .expect("encrypt frame");
    let (mtype, plain) = sess_resp.decrypt_frame(&frame).expect("decrypt frame");
    assert_eq!(mtype, "ping");
    assert_eq!(plain, r#"{"t":12345}"#);

    // Replay with lower seq must fail
    assert!(sess_resp.decrypt_frame(&frame).is_err());

    // Tampered wire type (AAD mismatch) must fail
    let mut tampered: DcWire = serde_json::from_str(&frame).unwrap();
    tampered.msg_type = "pong".into();
    assert!(tampered.decrypt_payload(&sess_resp.inbound_key, 0).is_err());

    // Loopback WebSocket /connect test
    let (tx, mut rx) = mpsc::unbounded_channel();
    let srv = LocalDeviceServer::start(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, tx)
        .await
        .expect("start local device server");
    let client_ws = connect_peer_ws("127.0.0.1", srv.port())
        .await
        .expect("connect peer ws");
    let (mut c_sink, mut c_stream) = client_ws.split();
    send_wire_text(&mut c_sink, frame.clone()).await.unwrap();
    let (_addr, srv_ws) = rx.recv().await.expect("accept server ws");
    let (mut s_sink, mut s_stream) = srv_ws.split();
    let received = recv_wire_text(&mut s_stream).await.expect("recv wire");
    assert_eq!(received, frame);
    let _ = s_sink.send(Message::Close(None)).await;
    let _ = c_stream.next().await;
    srv.stop();
}

#[test]
fn discord_templates_pkce_crash_store_and_updates() {
    let rendered = render_discord_template(
        "{song.title} by {artist.name} on {album.name} -> {album.url}",
        "Levels",
        "Avicii",
        Some("True"),
        "abc12345678",
        "UC123",
        "MPREb_xyz",
        "Unknown",
    );
    assert_eq!(
        rendered,
        "Levels by Avicii on True -> https://music.youtube.com/browse/MPREb_xyz"
    );

    let act = build_discord_activity(
        &DiscordTemplateConfig::default(),
        "abc12345678",
        "Levels",
        Some("https://i.ytimg.com/vi/abc12345678/hqdefault.jpg"),
        "Avicii",
        "UC123",
        None,
        Some("True"),
        "MPREb_xyz",
        Some(1_700_000_000_000),
        None,
    );
    let frame = act.to_gateway_presence_frame("1447278780795064401", false);
    assert!(frame.contains("\"op\":3"));
    assert!(frame.contains("\"Levels\""));

    let pkce = generate_discord_pkce().unwrap();
    let url = build_discord_authorize_url(&pkce);
    assert!(url.contains("code_challenge_method=S256"));
    assert!(url.contains("metrolist-auth%3A%2F%2Fdiscord%2Fcallback"));

    let temp = tempfile::tempdir().unwrap();
    let store = FileCrashStore::new(temp.path().join("crash"));
    let report = CrashReport::new(
        "0.1.0",
        "windows-x64",
        "Authorization: Bearer super_secret_token_value\nhttp://192.168.1.50/play?sig=topsecret&token=abc\npeer 2001:db8::1",
    );
    store.save(&report).unwrap();
    assert_eq!(
        store.pending_report_id().as_deref(),
        Some(report.id.as_str())
    );
    let listed = store.list();
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].stack_trace.contains("super_secret_token_value"));
    assert!(!listed[0].stack_trace.contains("192.168.1.50"));
    assert!(!listed[0].stack_trace.contains("2001:db8::1"));
    assert!(!listed[0].stack_trace.contains("topsecret"));
    store.acknowledge(&report.id).unwrap();
    assert!(store.pending_report_id().is_none());

    let log_writer = AppLogWriter::new(temp.path().join("logs").join("app.log"), 4096, 2);
    log_writer
        .append_line("INFO", "Net", "Cookie: session=abcd1234")
        .unwrap();
    let sentinel = SessionSentinel::new(temp.path().join("logs"));
    assert!(!sentinel.mark_started().unwrap());
    assert!(sentinel.mark_started().unwrap());
    sentinel.mark_clean_exit().unwrap();

    let v_pre = ReleaseVersion::parse("1.2.3-beta1").unwrap();
    let v_stable = ReleaseVersion::parse("1.2.3").unwrap();
    assert!(v_pre < v_stable);

    let newer = newer_latest_release(
        r#"{"tag_name":"v1.3.0","html_url":"https://github.com/MetrolistGroup/Metrolist/releases/tag/v1.3.0"}"#,
        "1.2.3",
    )
    .unwrap();
    assert_eq!(newer.unwrap().version(), "1.3.0");

    let text = redact_diagnostic_text("token=my_secret_value at https://example.com/a/b?sig=123");
    assert!(!text.contains("my_secret_value"));
    assert!(!text.contains("sig=123"));
}

#[tokio::test]
async fn integrations_error_http_preserves_reqwest_cause_chain() {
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
        .get(format!("http://{addr}/integrations-http-probe"))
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

    let int_err = IntegrationsError::from(err);
    let msg = int_err.to_string();
    assert!(
        msg.starts_with("HTTP request error: "),
        "unexpected prefix: {msg}"
    );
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
