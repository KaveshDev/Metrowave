use std::f64::consts::PI;
use std::path::PathBuf;

use metrolist_media::{
    AudioDecoder, AudioResampler, AudioSpectrumMeter, DirectPlaybackCache, EqualizerPreset,
    FilterType, ParametricEqBand, ParametricEqualizer, PcmSilenceSkipper, PlaybackResource,
    demux_webm_opus, evaluate_eq_response_db, instant_silence_seek_target, java_string_hash_code,
    opus_packet_samples, parse_autoeq_index, parse_parametric_eq, parse_sponsorblock_segments,
    playback_crossfade_gains, playback_normalization_gain, remux_webm_opus_to_mp4,
    resample_clip_f32, shazam_signature_from_i16, skip_target_ms,
};
use metrolist_settings::LoudnessLevel;

fn ref_fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../metrolist-ref")
        .join(rel)
}

fn assert_decoded_tone(path: PathBuf, expected_sr: u32) {
    let mut decoder = AudioDecoder::from_path(&path).expect("open audio fixture");
    assert_eq!(decoder.sample_rate, expected_sr);
    assert_eq!(decoder.channels, 2);

    let pcm = decoder.decode_all_i16().expect("decode all frames");
    assert!(!pcm.is_empty());
    let seconds = pcm.len() as f64 / (f64::from(expected_sr) * 2.0);
    assert!(
        (seconds - 2.0).abs() < 0.06,
        "{}: decoded {seconds}s instead of ~2.0s",
        path.display()
    );
    let energy: f64 = pcm.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    let rms = (energy / pcm.len() as f64).sqrt() / f64::from(i16::MAX);
    assert!(
        (0.04..=0.09).contains(&rms),
        "{}: RMS {rms} out of expected tone bounds",
        path.display()
    );
}

#[test]
fn decodes_real_opus_webm_aac_m4a_and_hls_ts_fixtures() {
    let webm = ref_fixture("shared/src/desktopTest/resources/ffmpeg/opus-251.webm");
    let aac = ref_fixture("shared/src/desktopTest/resources/ffmpeg/aac-140.m4a");
    let hls = ref_fixture("shared/src/desktopTest/resources/ffmpeg/hls.m3u8");
    if webm.is_file() {
        assert_decoded_tone(webm, 48_000);
    }
    if aac.is_file() {
        assert_decoded_tone(aac, 44_100);
    }
    if hls.is_file() {
        assert_decoded_tone(hls, 44_100);
    }
}

#[test]
fn webm_opus_demuxer_and_mp4_remuxer_match_fixture() {
    let webm_path = ref_fixture("shared/src/desktopTest/resources/ffmpeg/opus-251.webm");
    if webm_path.is_file() {
        let bytes = std::fs::read(&webm_path).unwrap();
        let parsed = demux_webm_opus(&bytes).unwrap();
        assert_eq!(parsed.channels, 2);
        assert_eq!(parsed.pre_skip, 312);
        assert_eq!(parsed.input_sample_rate, 48_000);
        assert_eq!(parsed.packets.len(), 101);
        assert!(parsed.packets.iter().all(|p| p.samples == 960));
        assert_eq!(parsed.discard_samples, 648);
        assert_eq!(parsed.duration_samples(), 96_000);

        let mp4 = remux_webm_opus_to_mp4(&bytes).unwrap();
        assert!(mp4.windows(4).any(|w| w == b"ftyp"));
        assert!(mp4.windows(4).any(|w| w == b"dOps"));
        assert!(mp4.windows(4).any(|w| w == b"elst"));
        assert!(mp4.windows(4).any(|w| w == b"stco"));
        assert!(mp4.windows(4).any(|w| w == b"mdat"));
        for cut in [0, 1, 16, bytes.len() / 2, bytes.len() - 1] {
            assert!(demux_webm_opus(&bytes[..cut]).is_err());
        }
    }

    assert_eq!(opus_packet_samples(&[0x80]).unwrap(), 120);
    assert_eq!(opus_packet_samples(&[0xf8]).unwrap(), 960);
    assert_eq!(opus_packet_samples(&[24]).unwrap(), 2880);
    assert_eq!(opus_packet_samples(&[0xfb, 6]).unwrap(), 5760);
    assert!(opus_packet_samples(&[]).is_err());
    assert!(opus_packet_samples(&[3]).is_err());
    assert!(opus_packet_samples(&[3, 0]).is_err());
    assert!(opus_packet_samples(&[0xfb, 7]).is_err());
}

#[test]
fn shazam_signature_matches_java_hashcode_and_length() {
    let mut samples = vec![0u8; 16_000 * 12 * 2];
    let mut noise: i32 = 12345;
    for i in 0..(samples.len() / 2) {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let value = ((noise as u32) >> 16) as i16;
        let bytes = value.to_le_bytes();
        samples[i * 2] = bytes[0];
        samples[i * 2 + 1] = bytes[1];
    }
    let sig = shazam_signature_from_i16(&samples).unwrap();
    assert_eq!(sig.len(), 13241);
    assert_eq!(java_string_hash_code(&sig), -771824122);
}

#[test]
fn parametric_equalizer_autoeq_response_and_limiter() {
    let apo = "\
Preamp: -4.2 dB
Filter 1: ON PK Fc 100 Hz Gain 6.0 dB Q 1.41
Filter 2: ON LSC Fc 80 Hz Gain 3.0 dB Q 0.707
Filter 3: ON HSC Fc 8000 Hz Gain -2.0 dB Q 0.707
Filter 4: OFF PK Fc 500 Hz Gain 9.0 dB Q 1.0
Filter 5: ON LPQ Fc 18000 Hz Q 0.707
";
    let (preamp, bands) = parse_parametric_eq(apo).unwrap();
    assert!((preamp - (-4.2)).abs() < 1e-6);
    assert_eq!(bands.len(), 4);
    assert_eq!(bands[0].filter_type, FilterType::PK);
    assert_eq!(bands[1].filter_type, FilterType::LSC);
    assert_eq!(bands[2].filter_type, FilterType::HSC);
    assert_eq!(bands[3].filter_type, FilterType::LPQ);

    let mut profile = EqualizerPreset::Bass.to_profile();
    profile.preamp = 3.0;
    profile.bands.push(ParametricEqBand {
        frequency: 60.0,
        gain: 10.0,
        q: 1.41,
        filter_type: FilterType::PK,
        enabled: true,
    });
    let resp_bass = evaluate_eq_response_db(&profile, 60.0, 48_000.0);
    assert!(resp_bass > 10.0);

    let mut eq = ParametricEqualizer::new(48_000, 2);
    eq.update_profile(Some(&profile));
    let mut sine_i16: Vec<i16> = (0..4096)
        .flat_map(|i| {
            let v = ((2.0 * PI * 60.0 * i as f64 / 48_000.0).sin() * 25_000.0) as i16;
            [v, v]
        })
        .collect();
    eq.process_pcm_i16(&mut sine_i16, 12.0);
    assert!(eq.gain_reduction_db > 0.0);

    let mut meter = AudioSpectrumMeter::new();
    let test_f32: Vec<f32> = (0..2048)
        .flat_map(|i| {
            let v = (2.0 * PI * 1000.0 * i as f64 / 48_000.0).sin() as f32;
            [v, v]
        })
        .collect();
    meter.accept_f32(&test_f32, 2, 48_000, 0.0);
    let levels = meter.levels();
    assert!(
        levels[9] > levels[0],
        "1kHz band (idx 9) should dominate 45Hz band"
    );

    let index_md = "- [Sennheiser HD 600](./oratory1990/over-ear/Sennheiser%20HD%20600)\n";
    let entries = parse_autoeq_index(index_md);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].source, "oratory1990");
    assert_eq!(entries[0].rig, "over-ear");
}

#[test]
fn silence_skipper_normalization_crossfade_sponsorblock_and_cache() {
    let mut skipper = PcmSilenceSkipper::new(48_000, 2);
    let silent = vec![0i16; 48_000 * 2 * 3]; // 3s silence stereo
    let out = skipper.process(&silent, true, true);
    assert!(out.len() < silent.len());
    assert!(skipper.is_long_silence());
    assert_eq!(instant_silence_seek_target(10_000, 120_000), Some(25_000));

    let g = playback_normalization_gain(Some(-14.0), true, LoudnessLevel::BALANCED, None);
    assert!(g > 0.5 && g < 1.5);

    assert_eq!(playback_crossfade_gains(0.0), (1.0, 0.0));
    let (mid_out, mid_in) = playback_crossfade_gains(0.5);
    assert!((mid_out - 0.5).abs() < 1e-4 && (mid_in - 0.5).abs() < 1e-4);

    let sb_json = r#"[{"videoID":"abc123","segments":[{"category":"sponsor","actionType":"skip","segment":[10.0,20.0]}]}]"#;
    let segs = parse_sponsorblock_segments(sb_json, "abc123");
    assert_eq!(skip_target_ms(&segs, 15_000, 60_000), Some(20_000));
    assert_eq!(skip_target_ms(&segs, 25_000, 60_000), None);

    let tmp_dir = std::env::temp_dir().join("metrolist-cache-test");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let res = PlaybackResource {
        video_id: "vid1".into(),
        url: "https://rr1.googlevideo.com/videoplayback".into(),
        itag: Some(251),
        mime_type: Some("audio/webm; codecs=\"opus\"".into()),
        codecs: Some("opus".into()),
        content_length_bytes: Some(2048),
        is_direct_file: true,
        is_sabr: false,
        is_hls: false,
        loudness_db: None,
        perceptual_loudness_db: None,
        expires_in_seconds: Some(3600),
        request_headers: vec![],
    };
    let cap = DirectPlaybackCache::global()
        .begin(&res, &tmp_dir, 100_000)
        .unwrap();
    cap.record_range(0, &vec![42u8; 2048]);
    assert!(cap.is_complete());
    assert_eq!(cap.read_cached(100, 16).unwrap(), vec![42u8; 16]);
    DirectPlaybackCache::global().clear(Some(&tmp_dir));
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn resampler_converts_44100_to_48000_cleanly() {
    let mut r = AudioResampler::new(44_100, 48_000, 2).unwrap();
    let input: Vec<f32> = (0..4410)
        .flat_map(|i| {
            let v = (2.0 * PI * 440.0 * i as f64 / 44_100.0).sin() as f32;
            [v, -v]
        })
        .collect();
    let resampled = r.process(&input).unwrap();
    assert!(!resampled.is_empty());

    let full = resample_clip_f32(&input, 2, 44_100, 48_000).unwrap();
    let expected_samples = 4800 * 2;
    assert!((full.len() as isize - expected_samples as isize).abs() < 32);
}

#[tokio::test]
#[ignore = "requires live YouTube Music network access"]
async fn live_decode_and_seek_reported_video() {
    let client = metrolist_innertube::InnerTubeClient::new(
        metrolist_innertube::YouTubeLocale::resolve("US", "en"),
    )
    .unwrap();
    let resolver = metrolist_innertube::StreamResolver::new(client, None);

    for override_id in ["AUTO"] {
        let override_arg = (override_id != "AUTO").then_some(override_id);
        let t0 = std::time::Instant::now();
        let stream = match resolver
            .resolve(
                "2RLXyo7Bf54",
                metrolist_innertube::ContentHints::default(),
                metrolist_innertube::AudioQuality::Auto,
                override_arg,
            )
            .await
        {
            Ok(s) => s,
            Err(e) => {
                panic!("[{override_id}] resolve failed: {e}");
            }
        };
        let client_used = stream.client_id.clone();
        let ext = if stream.format.mime_type.contains("webm") {
            "webm"
        } else {
            "m4a"
        };
        let transport = stream.transport.clone();
        let ua = stream.user_agent.clone();
        let clen = stream.format.content_length_bytes();
        // Run blocking MediaSource + Symphonia decode on a dedicated OS thread (since AudioDecoder/MediaSource owns a blocking runtime).
        let (frames_before, frames_after_seek, dur_ms) =
            tokio::task::spawn_blocking(move || -> metrolist_media::Result<(usize, usize, i64)> {
                let mut dec = match transport {
                    metrolist_innertube::StreamTransport::DirectUrl { url } => {
                        let src = metrolist_media::HttpRangeMediaSource::new(
                            url,
                            vec![("User-Agent".into(), ua)],
                            clen,
                            None,
                        )?;
                        AudioDecoder::from_media_source(Box::new(src), Some(ext))?
                    }
                    metrolist_innertube::StreamTransport::Sabr {
                        bootstrap,
                        prefetched,
                        ..
                    } => {
                        let src = metrolist_media::SabrMediaSource::new(
                            *bootstrap,
                            prefetched.map(|p| *p),
                        )?;
                        AudioDecoder::from_media_source(Box::new(src), Some(ext))?
                    }
                    _ => return Ok((0, 0, 0)),
                };
                let mut before = 0usize;
                for _ in 0..80 {
                    if let Some(pcm) = dec.next_pcm_f32()? {
                        before += pcm.len();
                    } else {
                        break;
                    }
                }
                dec.seek_ms(45_000)?;
                let mut after = 0usize;
                for _ in 0..40 {
                    if let Some(pcm) = dec.next_pcm_f32()? {
                        after += pcm.len();
                    } else {
                        break;
                    }
                }
                dec.seek_ms(0)?;
                let mut total_samples = 0usize;
                let mut pkts = 0usize;
                while let Some(pcm) = dec.next_pcm_f32()? {
                    total_samples += pcm.len();
                    pkts += 1;
                }
                eprintln!(
                    "  full decode finished: pkts={pkts} samples={total_samples} last_pts_ms={:?} dec_dur={:?}",
                    dec.last_pts_ms, dec.duration_ms
                );
                assert!(
                    dec.last_pts_ms.unwrap_or(0) > 150_000,
                    "expected full ~176s track decode, stopped at {:?}ms",
                    dec.last_pts_ms
                );
                Ok((before, after, dec.duration_ms.unwrap_or(0)))
            })
            .await
            .unwrap()
            .unwrap();
        eprintln!(
            "  [OK {client_used} itag={} ext={ext} {:>4}ms] dur={}ms before={} after={}",
            stream.format.itag,
            t0.elapsed().as_millis(),
            dur_ms,
            frames_before,
            frames_after_seek
        );
        assert!(frames_before > 16_000);
        assert!(frames_after_seek > 8_000);
    }
}

#[tokio::test]
async fn media_error_http_preserves_reqwest_cause_chain() {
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
        .get(format!("http://{addr}/media-http-probe"))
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

    let media_err = metrolist_media::MediaError::from(err);
    let msg = media_err.to_string();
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
