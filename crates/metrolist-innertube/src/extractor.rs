use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::cipher::YouTubeCipherService;
use crate::client::InnerTubeClient;
use crate::error::{InnerTubeError, Result};
use crate::models::{
    AudioQuality, ContentHints, ExtractedStream, Format, PlayerResponse, PoTokenBinding,
    StreamTransport, YouTubeClient,
};
use crate::sabr::{
    SabrBootstrap, SabrFormatId, SabrPrefetch, SabrStreamSession, decode_base64url_bytes,
    extract_base_js_url_from_watch_html, format_xtags_acont,
};

pub use crate::po_token::{NoopPoTokenProvider, PoTokenProvider, decode_po_token_bytes};

#[derive(Debug, Clone, Default)]
struct ClientHealthEntry {
    consecutive_failures: u32,
    cooldown_until: Option<Instant>,
}

/// Tracks per-client playback success/failure rates and enforces exponential cooldown on failing profiles.
#[derive(Clone, Default)]
pub struct ClientHealthTracker {
    states: Arc<Mutex<HashMap<String, ClientHealthEntry>>>,
}

impl ClientHealthTracker {
    pub fn record_success(&self, client_id: &str) {
        self.states
            .lock()
            .expect("health lock")
            .insert(client_id.to_string(), ClientHealthEntry::default());
    }

    pub fn record_failure(&self, client_id: &str, status_code: Option<u16>) {
        let mut map = self.states.lock().expect("health lock");
        let entry = map.entry(client_id.to_string()).or_default();
        entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
        let secs = match status_code {
            Some(403 | 429) => 120 * (1u64 << entry.consecutive_failures.min(4)),
            _ => 30 * (1u64 << entry.consecutive_failures.min(3)),
        };
        entry.cooldown_until = Some(Instant::now() + Duration::from_secs(secs));
    }

    pub fn is_cooled_down(&self, client_id: &str) -> bool {
        self.states
            .lock()
            .expect("health lock")
            .get(client_id)
            .and_then(|e| e.cooldown_until)
            .is_some_and(|until| Instant::now() < until)
    }

    pub fn failure_penalty(&self, client_id: &str) -> i32 {
        self.states
            .lock()
            .expect("health lock")
            .get(client_id)
            .map(|e| (e.consecutive_failures as i32) * 20)
            .unwrap_or(0)
    }
}

/// Selects the optimal audio format matching `FormatSelectors.kt` (`originalAudioTrack`, `acont=original`, quality preferences).
pub fn select_best_audio_format(
    formats: &[Format],
    quality: AudioQuality,
    require_url: bool,
) -> Option<Format> {
    let mut audio_only: Vec<&Format> = formats
        .iter()
        .filter(|f| {
            f.is_audio() && (!require_url || f.url.as_deref().is_some_and(|u| !u.is_empty()))
        })
        .collect();
    if audio_only.is_empty() {
        audio_only = formats
            .iter()
            .filter(|f| {
                f.has_audio_track()
                    && (!require_url || f.url.as_deref().is_some_and(|u| !u.is_empty()))
            })
            .collect();
    }
    if audio_only.is_empty() {
        return None;
    }

    // Prefer original audio track over dubbed audio tracks using protobuf xtags or audioIsDefault.
    let original: Vec<&Format> = {
        let acont: Vec<&Format> = audio_only
            .iter()
            .copied()
            .filter(|f| {
                f.xtags.as_deref().and_then(format_xtags_acont).as_deref() == Some("original")
            })
            .collect();
        if !acont.is_empty() {
            acont
        } else {
            let defaults: Vec<&Format> = audio_only
                .iter()
                .copied()
                .filter(|f| f.audio_track.as_ref().and_then(|a| a.audio_is_default) == Some(true))
                .collect();
            if !defaults.is_empty() {
                defaults
            } else {
                audio_only
            }
        }
    };

    let picked = match quality {
        AudioQuality::Low => original
            .iter()
            .copied()
            .filter(|f| f.mime_type.to_ascii_lowercase().contains("audio/mp4"))
            .min_by_key(|f| f.bitrate)
            .or_else(|| original.iter().copied().min_by_key(|f| f.bitrate)),
        AudioQuality::Auto => original
            .iter()
            .copied()
            .filter(|f| f.mime_type.to_ascii_lowercase().contains("audio/webm"))
            .max_by_key(|f| audio_format_score(f))
            .or_else(|| {
                original
                    .iter()
                    .copied()
                    .max_by_key(|f| audio_format_score(f))
            }),
        AudioQuality::High => original
            .iter()
            .copied()
            .max_by_key(|f| (f.bitrate, audio_format_score(f))),
        AudioQuality::Mp4 => original
            .iter()
            .copied()
            .filter(|f| f.mime_type.to_ascii_lowercase().contains("audio/mp4"))
            .max_by_key(|f| audio_format_score(f))
            .or_else(|| {
                original
                    .iter()
                    .copied()
                    .max_by_key(|f| audio_format_score(f))
            }),
    };

    picked.cloned()
}

pub fn select_best_video_format(
    formats: &[Format],
    require_url: bool,
    max_height: i32,
) -> Option<Format> {
    let videos: Vec<&Format> = formats
        .iter()
        .filter(|f| {
            f.width.is_some()
                && f.height.is_some_and(|h| h > 0)
                && (!require_url || f.url.as_deref().is_some_and(|u| !u.is_empty()))
        })
        .collect();
    if videos.is_empty() {
        return None;
    }
    videos
        .iter()
        .copied()
        .filter(|f| f.height.unwrap_or(0) <= max_height)
        .max_by_key(|f| (f.height.unwrap_or(0), f.fps.unwrap_or(0), f.bitrate))
        .or_else(|| {
            videos
                .iter()
                .copied()
                .min_by_key(|f| (f.height.unwrap_or(i32::MAX), -f.bitrate))
        })
        .cloned()
}

fn audio_format_score(f: &Format) -> i64 {
    let mut score = f.bitrate;
    if f.mime_type.to_ascii_lowercase().contains("opus") {
        score += 20_000;
    }
    if f.is_drc == Some(true) {
        score -= 5_000;
    }
    score
}

/// Orchestrates multi-client player resolution with cipher deobfuscation, health fallback, and SABR support.
pub struct StreamResolver {
    innertube: InnerTubeClient,
    cipher: YouTubeCipherService,
    health: ClientHealthTracker,
    po_tokens: Arc<dyn PoTokenProvider>,
    cached_player_url: Arc<Mutex<Option<String>>>,
}

impl StreamResolver {
    pub fn new(innertube: InnerTubeClient, po_tokens: Option<Arc<dyn PoTokenProvider>>) -> Self {
        let cipher_http = reqwest::Client::builder()
            .http1_only()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_else(|_| innertube.http().clone());
        Self {
            innertube,
            cipher: YouTubeCipherService::new(cipher_http),
            health: ClientHealthTracker::default(),
            po_tokens: po_tokens.unwrap_or_else(|| Arc::new(NoopPoTokenProvider)),
            cached_player_url: Arc::new(Mutex::new(None)),
        }
    }

    pub fn health(&self) -> &ClientHealthTracker {
        &self.health
    }

    pub async fn resolve(
        &self,
        video_id: &str,
        hints: ContentHints,
        quality: AudioQuality,
        override_client_id: Option<&str>,
    ) -> Result<ExtractedStream> {
        let mut last_err = String::from("No playback client succeeded");

        // Ensure player JS URL (for signature/n cipher & sts) and anonymous visitorData (required by VISIONOS_0_1 & SABR).
        let (player_url, watch_visitor) = self
            .ensure_watch_config(video_id)
            .await
            .unwrap_or((None, None));
        if self.innertube.session_snapshot().visitor_data.is_none() {
            let visitor = match watch_visitor {
                Some(v) => Some(v),
                None => self
                    .innertube
                    .fetch_fresh_visitor_data()
                    .await
                    .ok()
                    .flatten(),
            };
            if let Some(v) = visitor {
                self.innertube.set_visitor_data(Some(v));
            }
        }

        let candidates = self.ordered_clients(hints, override_client_id);
        let sts = if let Some(ref u) = player_url {
            self.cipher
                .extract_signature_timestamp(u)
                .await
                .ok()
                .flatten()
        } else {
            None
        };

        for client in candidates {
            if self.health.is_cooled_down(client.id) && override_client_id.is_none() {
                continue;
            }
            let session = self.innertube.session_snapshot();
            let (player_po, stream_po) = if client.use_web_po_tokens || client.require_po_token {
                let po_tokens = Arc::clone(&self.po_tokens);
                let vid = video_id.to_string();
                let vis = session.visitor_data.clone();
                let cookie = session.cookie.clone();
                tokio::task::spawn_blocking(move || {
                    po_tokens.mint_pair(&vid, vis.as_deref(), cookie.as_deref(), client)
                })
                .await
                .unwrap_or((None, None))
            } else {
                (None, None)
            };
            if client.require_po_token && player_po.is_none() && stream_po.is_none() {
                continue;
            }

            let resp_player_po =
                if client.use_sabr && client.po_token_binding == Some(PoTokenBinding::VideoId) {
                    None
                } else {
                    player_po.as_deref()
                };
            let resp_val = match self
                .innertube
                .player(
                    client,
                    video_id,
                    None,
                    client.use_signature_timestamp.then_some(sts).flatten(),
                    resp_player_po,
                    Some(&generate_cpn()),
                    session.has_sap_cookie_auth(),
                )
                .await
            {
                Ok(v) => v,
                Err(e) => {
                    self.health.record_failure(client.id, None);
                    last_err = e.to_string();
                    continue;
                }
            };

            let parsed: PlayerResponse = match serde_json::from_value(resp_val) {
                Ok(p) => p,
                Err(e) => {
                    last_err = format!("Decode PlayerResponse from {}: {e}", client.id);
                    continue;
                }
            };

            if parsed.playability_status.status != "OK" {
                self.health.record_failure(client.id, None);
                last_err = format!(
                    "{}: {} ({})",
                    client.id,
                    parsed.playability_status.status,
                    parsed.playability_status.reason.unwrap_or_default()
                );
                continue;
            }

            let Some(sd) = parsed.streaming_data else {
                last_err = format!("{}: response has no streamingData", client.id);
                continue;
            };

            let mut all_formats = Vec::new();
            if let Some(fmts) = sd.formats {
                all_formats.extend(fmts);
            }
            all_formats.extend(sd.adaptive_formats);

            let processed = if client.use_sabr {
                all_formats
            } else {
                match self
                    .cipher
                    .process_formats(player_url.as_deref(), all_formats)
                    .await
                {
                    Ok(f) => f,
                    Err(e) => {
                        last_err = format!("Cipher error on {}: {e}", client.id);
                        continue;
                    }
                }
            };

            let picked =
                select_best_audio_format(&processed, quality, !client.use_sabr).or_else(|| {
                    if hints.want_video {
                        select_best_video_format(&processed, !client.use_sabr, 1080)
                    } else {
                        None
                    }
                });
            let mut video_stream_url = if hints.want_video {
                select_best_video_format(&processed, true, 1080).and_then(|v| v.url)
            } else {
                None
            };

            let Some(format) = picked else {
                last_err = format!("{}: no matching audio format", client.id);
                continue;
            };

            let sabr_po = match client.po_token_binding {
                Some(PoTokenBinding::VisitorData) => player_po.as_deref(),
                _ => stream_po.as_deref().or(player_po.as_deref()),
            };
            let sabr_bootstrap = build_sabr_bootstrap(
                client,
                video_id,
                &format,
                &processed,
                sd.server_abr_streaming_url.as_deref(),
                parsed.player_config.as_ref(),
                parsed.video_details.as_ref(),
                sabr_po,
            );

            let transport = if client.use_sabr {
                if let Some(bootstrap) = sabr_bootstrap {
                    let mut session = SabrStreamSession::new(bootstrap.clone());
                    match session.fetch_next_bytes(self.innertube.http()).await {
                        Ok(bytes) if !bytes.is_empty() => StreamTransport::Sabr {
                            server_abr_url: bootstrap.server_abr_streaming_url.clone(),
                            bootstrap: Box::new(bootstrap),
                            prefetched: Some(Box::new(SabrPrefetch {
                                session,
                                initial_bytes: bytes,
                            })),
                        },
                        Ok(_) => {
                            self.health.record_failure(client.id, None);
                            last_err =
                                format!("{}: SABR initial turn yielded zero audio", client.id);
                            continue;
                        }
                        Err(e) => {
                            self.health.record_failure(client.id, Some(403));
                            last_err = format!("{}: SABR turn 0 error: {e}", client.id);
                            continue;
                        }
                    }
                } else if let Some(url) = format.url.clone().filter(|u| !u.is_empty()) {
                    StreamTransport::DirectUrl {
                        url: append_pot_param(url, stream_po.as_deref()),
                    }
                } else if let Some(hls) = sd.hls_manifest_url {
                    StreamTransport::Hls { manifest_url: hls }
                } else {
                    last_err = format!("{}: incomplete SABR bootstrap metadata", client.id);
                    continue;
                }
            } else if let Some(url) = format.url.clone().filter(|u| !u.is_empty()) {
                let url = append_pot_param(url, stream_po.as_deref());
                if override_client_id.is_none() && !self.probe_direct_url(&url, client).await {
                    self.health.record_failure(client.id, Some(403));
                    last_err =
                        format!("{}: direct stream URL rejected (403/unreadable)", client.id);
                    continue;
                }
                StreamTransport::DirectUrl { url }
            } else if let Some(bootstrap) = sabr_bootstrap {
                let mut session = SabrStreamSession::new(bootstrap.clone());
                match session.fetch_next_bytes(self.innertube.http()).await {
                    Ok(bytes) if !bytes.is_empty() => StreamTransport::Sabr {
                        server_abr_url: bootstrap.server_abr_streaming_url.clone(),
                        bootstrap: Box::new(bootstrap),
                        prefetched: Some(Box::new(SabrPrefetch {
                            session,
                            initial_bytes: bytes,
                        })),
                    },
                    Ok(_) => {
                        self.health.record_failure(client.id, None);
                        last_err = format!("{}: SABR fallback yielded zero audio", client.id);
                        continue;
                    }
                    Err(e) => {
                        self.health.record_failure(client.id, Some(403));
                        last_err = format!("{}: SABR fallback error: {e}", client.id);
                        continue;
                    }
                }
            } else if let Some(hls) = sd.hls_manifest_url {
                StreamTransport::Hls { manifest_url: hls }
            } else {
                last_err = format!(
                    "{}: format has no direct, SABR, or HLS transport",
                    client.id
                );
                continue;
            };

            self.health.record_success(client.id);
            if hints.want_video
                && video_stream_url.is_none()
                && client.id != YouTubeClient::ANDROID.id
                && let Ok(vid_resp) = self
                    .innertube
                    .player(
                        &YouTubeClient::ANDROID,
                        video_id,
                        None,
                        None,
                        None,
                        Some(&generate_cpn()),
                        false,
                    )
                    .await
                && let Ok(parsed_v) = serde_json::from_value::<PlayerResponse>(vid_resp)
                && let Some(sd_v) = parsed_v.streaming_data
            {
                let all_v: Vec<Format> = sd_v
                    .formats
                    .unwrap_or_default()
                    .into_iter()
                    .chain(sd_v.adaptive_formats)
                    .collect();
                video_stream_url = select_best_video_format(&all_v, true, 1080).and_then(|v| v.url);
            }
            let audio_cfg = parsed
                .player_config
                .as_ref()
                .and_then(|pc| pc.audio_config.as_ref());

            return Ok(ExtractedStream {
                client_id: client.id.to_string(),
                client_name: client.client_name.to_string(),
                user_agent: client.user_agent.to_string(),
                format,
                transport,
                video_stream_url,
                video_details: parsed.video_details,
                loudness_db: audio_cfg.and_then(|a| a.loudness_db),
                perceptual_loudness_db: audio_cfg.and_then(|a| a.perceptual_loudness_db),
                expires_in_seconds: sd.expires_in_seconds,
                po_token: stream_po.or(player_po),
            });
        }

        Err(InnerTubeError::NoPlayableStream {
            video_id: video_id.to_string(),
            detail: last_err,
        })
    }

    async fn probe_direct_url(&self, url: &str, client: &YouTubeClient) -> bool {
        let origin = sabr_origin_for_client(client.client_name);
        let resp = self
            .innertube
            .http()
            .get(url)
            .header("User-Agent", client.user_agent)
            .header("Range", "bytes=0-1023")
            .header("Origin", &origin)
            .header("Referer", format!("{origin}/"))
            .send()
            .await;
        match resp {
            Ok(r) => {
                let code = r.status().as_u16();
                if code != 200 && code != 206 {
                    return false;
                }
                r.bytes().await.is_ok_and(|b| !b.is_empty())
            }
            Err(_) => false,
        }
    }

    fn ordered_clients(
        &self,
        hints: ContentHints,
        override_id: Option<&str>,
    ) -> Vec<&'static YouTubeClient> {
        if let Some(id) = override_id
            && let Some(c) = YouTubeClient::find_by_id(id)
        {
            return vec![c];
        }
        let session = self.innertube.session_snapshot();
        let authed = session.has_sap_cookie_auth();
        let has_visitor = session.visitor_data.is_some();
        let has_po = self.po_tokens.is_available();

        let mut list: Vec<(&'static YouTubeClient, i32)> = YouTubeClient::ALL_PLAYBACK_CANDIDATES
            .iter()
            .copied()
            .filter(|c| !c.login_required || authed)
            .filter(|c| {
                !(hints.age_restricted
                    && !authed
                    && matches!(c.id, "ANDROID_VR_1_61" | "ANDROID_VR_1_65" | "VISIONOS_0_1"))
            })
            .filter(|c| !((hints.kids || hints.want_video) && c.id == "VISIONOS_0_1"))
            .map(|c| {
                let mut score = match c.id {
                    "WEB_REMIX" if authed => 106,
                    "TVHTML5" if authed => 104,
                    "VISIONOS_0_1" if has_visitor => 101,
                    "ANDROID_VR_1_43" => 96,
                    "ANDROID" => 92,
                    "WEB_REMIX_SABR" if authed => 90,
                    "TVHTML5" if has_po => 88,
                    "WEB_REMIX" if has_po => 86,
                    "WEB_SABR" if has_po => 82,
                    "MWEB_SABR" if has_po => 80,
                    "WEB_REMIX_SABR" if has_po => 78,
                    "IOS_SABR" => 76,
                    "WEB_REMIX_SABR" => 72,
                    "WEB_SABR" => 70,
                    "MWEB_SABR" => 69,
                    "WEB_REMIX" => 66,
                    "TVHTML5" => 64,
                    "VISIONOS" => 62,
                    "MWEB" => 60,
                    "WEB" => 58,
                    "ANDROID_VR_1_65" => 56,
                    "ANDROID_VR_1_61" => 54,
                    "VISIONOS_0_1" => 50,
                    "WEB_EMBEDDED_PLAYER" => 44,
                    "IOS" => 40,
                    "ANDROID_SABR" => 32,
                    _ => 30,
                };
                if hints.live && c.use_sabr {
                    score -= 12;
                }
                score -= self.health.failure_penalty(c.id);
                (c, score)
            })
            .collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.1));
        list.into_iter().map(|(c, _)| c).collect()
    }

    async fn ensure_watch_config(
        &self,
        video_id: &str,
    ) -> Result<(Option<String>, Option<String>)> {
        let cached_js = self.cached_player_url.lock().expect("url lock").clone();
        if cached_js.is_some() && self.innertube.session_snapshot().visitor_data.is_some() {
            return Ok((cached_js, None));
        }
        let watch_http = reqwest::Client::builder()
            .http1_only()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build()?;
        let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
        let resp = watch_http
            .get(&watch_url)
            .header("User-Agent", YouTubeClient::USER_AGENT_WEB)
            .header("Accept", "text/html")
            .send()
            .await?;
        let html = resp.text().await?;
        let found_js = extract_base_js_url_from_watch_html(&html).or(cached_js);
        if let Some(ref u) = found_js {
            *self.cached_player_url.lock().expect("url lock") = Some(u.clone());
        }
        let visitor = extract_visitor_data_from_watch_html(&html);
        Ok((found_js, visitor))
    }
}

fn sabr_origin_for_client(client_name: &str) -> String {
    match client_name {
        "WEB_REMIX" => "https://music.youtube.com".into(),
        "MWEB" => "https://m.youtube.com".into(),
        _ => "https://www.youtube.com".into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_sabr_bootstrap(
    client: &YouTubeClient,
    video_id: &str,
    audio_format: &Format,
    all_formats: &[Format],
    server_abr_url: Option<&str>,
    player_config: Option<&crate::models::PlayerConfig>,
    video_details: Option<&crate::models::VideoDetails>,
    po_token: Option<&str>,
) -> Option<SabrBootstrap> {
    let url = server_abr_url.filter(|s| !s.is_empty())?;
    let ustreamer_b64 = player_config?
        .media_common_config
        .as_ref()?
        .media_ustreamer_request_config
        .as_ref()?
        .video_playback_ustreamer_config
        .as_deref()
        .filter(|s| !s.is_empty())?;
    let ustreamer_config = decode_base64url_bytes(ustreamer_b64)?;
    let audio_last_modified = audio_format
        .last_modified
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|&v| v > 0)?;
    let discard_video = all_formats
        .iter()
        .filter(|f| {
            !f.is_audio()
                && f.height.is_some_and(|h| h > 0)
                && f.last_modified
                    .as_deref()
                    .and_then(|s| s.parse::<i64>().ok())
                    .is_some_and(|v| v > 0)
        })
        .min_by_key(|f| (f.height.unwrap_or(i32::MAX), f.bitrate))?;
    let discard_last_modified = discard_video
        .last_modified
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|&v| v > 0)?;
    let duration_ms = audio_format
        .approx_duration_ms
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| {
            video_details
                .and_then(|vd| vd.length_seconds.as_deref())
                .and_then(|s| s.parse::<i64>().ok())
                .map(|s| s * 1000)
        })
        .filter(|&d| d > 0)?;

    Some(SabrBootstrap {
        video_id: video_details
            .map(|d| d.video_id.clone())
            .unwrap_or_else(|| video_id.to_string()),
        server_abr_streaming_url: url.to_string(),
        ustreamer_config,
        client_proto_id: client.client_proto_id,
        client_version: client.client_version.to_string(),
        audio_format: SabrFormatId {
            itag: audio_format.itag,
            last_modified: audio_last_modified,
            xtags: audio_format.xtags.clone(),
        },
        discard_video_format: SabrFormatId {
            itag: discard_video.itag,
            last_modified: discard_last_modified,
            xtags: discard_video.xtags.clone(),
        },
        discard_video_height: discard_video.height.unwrap_or(144),
        duration_ms,
        is_drc: audio_format.is_drc.unwrap_or(false),
        audio_track_id: audio_format.audio_track.as_ref().and_then(|t| t.id.clone()),
        po_token: po_token
            .filter(|s| !s.is_empty())
            .and_then(decode_po_token_bytes),
        user_agent: client.user_agent.to_string(),
        origin: sabr_origin_for_client(client.client_name),
    })
}

fn append_pot_param(url: String, po_token: Option<&str>) -> String {
    let Some(pot) = po_token.filter(|s| !s.is_empty()) else {
        return url;
    };
    if url.contains("&pot=") || url.contains("?pot=") {
        return url;
    }
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}pot={pot}")
}

fn extract_visitor_data_from_watch_html(html: &str) -> Option<String> {
    let re =
        regex::Regex::new(r#"(?:"VISITOR_DATA"|"visitorData")\s*:\s*"([A-Za-z0-9_%-]+)""#).ok()?;
    re.captures(html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .filter(|s| !s.is_empty())
}

pub fn generate_cpn() -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut out = String::with_capacity(16);
    for _ in 0..16 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let idx = ((seed >> 32) as usize) % CHARS.len();
        out.push(CHARS[idx] as char);
    }
    out
}

pub fn unused_import_check(set: &HashSet<String>) -> usize {
    set.len()
}
