use crate::error::{IntegrationsError, Result};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
#[cfg(windows)]
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, watch};
use tokio::time::{Duration, Instant, sleep};
use tokio_tungstenite::{connect_async, tungstenite::Message};

pub const DISCORD_APP_ID: &str = "1447278780795064401";
pub const DISCORD_OAUTH_AUTHORIZE_URL: &str = "https://discord.com/oauth2/authorize";
pub const DISCORD_OAUTH_TOKEN_URL: &str = "https://discord.com/api/v10/oauth2/token";
pub const DISCORD_USER_ME_URL: &str = "https://discord.com/api/v10/users/@me";
pub const DISCORD_REDIRECT_URI: &str = "metrolist-auth://discord/callback";
pub const DISCORD_OAUTH_SCOPES: &str = "openid sdk.social_layer_presence";
pub const DISCORD_GATEWAY_URL: &str = "wss://gateway.discord.gg/?v=10&encoding=json";
pub const DISCORD_DEFAULT_HEARTBEAT_MS: u64 = 41_250;
pub const DISCORD_YOUTUBE_WATCH_URL: &str = "https://music.youtube.com/watch?v=";
pub const DISCORD_BUTTON2_DEFAULT_URL: &str = "https://metrolist.app";
pub const DISCORD_MIN_PRESENCE_INTERVAL_MS: u64 = 5_000;

pub const OP_DISPATCH: i64 = 0;
pub const OP_HEARTBEAT: i64 = 1;
pub const OP_IDENTIFY: i64 = 2;
pub const OP_PRESENCE_UPDATE: i64 = 3;
pub const OP_RESUME: i64 = 6;
pub const OP_RECONNECT: i64 = 7;
pub const OP_INVALID_SESSION: i64 = 9;
pub const OP_HELLO: i64 = 10;
pub const OP_HEARTBEAT_ACK: i64 = 11;

fn is_album_browse_id(id: &str) -> bool {
    id.starts_with("MPREb_") || id.starts_with("OLAK5uy_")
}

/// Renders Metrolist Discord Rich Presence template strings 1:1 with `DiscordTemplateRenderer`.
#[allow(clippy::too_many_arguments)]
pub fn render_discord_template(
    template: &str,
    title: &str,
    artist: &str,
    album: Option<&str>,
    song_id: &str,
    artist_id: &str,
    album_id: &str,
    unknown_album: &str,
) -> String {
    let artist_url = if artist_id.is_empty() {
        String::new()
    } else {
        format!("https://music.youtube.com/channel/{artist_id}")
    };
    let song_url = if song_id.is_empty() {
        String::new()
    } else {
        format!("{DISCORD_YOUTUBE_WATCH_URL}{song_id}")
    };
    let album_url = if is_album_browse_id(album_id) {
        format!("https://music.youtube.com/browse/{album_id}")
    } else if !album_id.is_empty() {
        format!("https://music.youtube.com/playlist?list={album_id}")
    } else {
        song_url.clone()
    };
    let album_name = album.unwrap_or(unknown_album);

    template
        .replace("{song.name}", title)
        .replace("{song_name}", title)
        .replace("{song.title}", title)
        .replace("{song_title}", title)
        .replace("{song.url}", &song_url)
        .replace("{song_url}", &song_url)
        .replace("{artist.name}", artist)
        .replace("{artist_name}", artist)
        .replace("{artist.url}", &artist_url)
        .replace("{artist_url}", &artist_url)
        .replace("{album.name}", album_name)
        .replace("{album_name}", album_name)
        .replace("{album.url}", &album_url)
        .replace("{album_url}", &album_url)
        .replace("{video_id}", song_id)
        .replace("{video.id}", song_id)
        .replace("{song.id}", song_id)
        .replace("{song_id}", song_id)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscordUser {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub global_name: Option<String>,
    #[serde(default)]
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscordActivity {
    pub activity_type: u8,
    pub name: String,
    pub state: Option<String>,
    pub details: Option<String>,
    pub start_timestamp: Option<i64>,
    pub end_timestamp: Option<i64>,
    pub large_image: Option<String>,
    pub large_text: Option<String>,
    pub small_image: Option<String>,
    pub small_text: Option<String>,
    pub button1_label: Option<String>,
    pub button1_url: Option<String>,
    pub button2_label: Option<String>,
    pub button2_url: Option<String>,
}

impl DiscordActivity {
    pub fn to_gateway_presence_frame(&self, app_id: &str, paused: bool) -> String {
        let mut activity = json!({
            "name": self.name,
            "type": self.activity_type,
            "application_id": app_id,
        });
        if let Some(state) = self.state.as_deref().filter(|s| !s.is_empty()) {
            activity["state"] = json!(state);
        }
        if let Some(details) = self.details.as_deref().filter(|s| !s.is_empty()) {
            activity["details"] = json!(details);
        }
        if !paused && (self.start_timestamp.is_some() || self.end_timestamp.is_some()) {
            let mut ts = json!({});
            if let Some(start) = self.start_timestamp {
                ts["start"] = json!(start);
            }
            if let Some(end) = self.end_timestamp {
                ts["end"] = json!(end);
            }
            activity["timestamps"] = ts;
        }
        let mut assets = serde_json::Map::new();
        if let Some(img) = self.large_image.as_deref().filter(|s| !s.is_empty()) {
            assets.insert("large_image".to_string(), json!(img));
        }
        if let Some(txt) = self.large_text.as_deref().filter(|s| !s.is_empty()) {
            assets.insert("large_text".to_string(), json!(txt));
        }
        if let Some(img) = self.small_image.as_deref().filter(|s| !s.is_empty()) {
            assets.insert("small_image".to_string(), json!(img));
        }
        if let Some(txt) = self.small_text.as_deref().filter(|s| !s.is_empty()) {
            assets.insert("small_text".to_string(), json!(txt));
        }
        if !assets.is_empty() {
            activity["assets"] = Value::Object(assets);
        }

        let mut buttons = Vec::new();
        if let (Some(label), Some(url)) = (&self.button1_label, &self.button1_url)
            && !label.is_empty()
            && !url.is_empty()
        {
            buttons.push(json!({ "label": label, "url": url }));
        }
        if let (Some(label), Some(url)) = (&self.button2_label, &self.button2_url)
            && !label.is_empty()
            && !url.is_empty()
        {
            buttons.push(json!({ "label": label, "url": url }));
        }
        if !buttons.is_empty() {
            activity["buttons"] = Value::Array(buttons);
        }

        json!({
            "op": OP_PRESENCE_UPDATE,
            "d": {
                "since": Value::Null,
                "activities": [activity],
                "status": "online",
                "afk": false,
            }
        })
        .to_string()
    }
}

#[derive(Debug, Clone)]
pub struct DiscordTemplateConfig {
    pub activity_type: u8,
    pub advanced_mode: bool,
    pub activity_name: Option<String>,
    pub name_template: String,
    pub details_template: String,
    pub album_template: String,
    pub basic_btn1_label: Option<String>,
    pub basic_btn2_label: Option<String>,
    pub btn1_enabled: bool,
    pub btn1_label: String,
    pub btn1_url: String,
    pub btn2_enabled: bool,
    pub btn2_label: String,
    pub btn2_url: String,
}

impl Default for DiscordTemplateConfig {
    fn default() -> Self {
        Self {
            activity_type: 2,
            advanced_mode: false,
            activity_name: None,
            name_template: "{artist.name}".to_string(),
            details_template: "{song.name}".to_string(),
            album_template: "{album.name}".to_string(),
            basic_btn1_label: Some("Listen on YouTube Music".to_string()),
            basic_btn2_label: Some("Get Metrolist".to_string()),
            btn1_enabled: true,
            btn1_label: "Listen on YouTube Music".to_string(),
            btn1_url: "{song.url}".to_string(),
            btn2_enabled: true,
            btn2_label: "Get Metrolist".to_string(),
            btn2_url: DISCORD_BUTTON2_DEFAULT_URL.to_string(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_discord_activity(
    cfg: &DiscordTemplateConfig,
    song_id: &str,
    song_title: &str,
    song_thumbnail: Option<&str>,
    artist_name: &str,
    artist_id: &str,
    artist_thumbnail: Option<&str>,
    album_name: Option<&str>,
    album_id: &str,
    start_timestamp: Option<i64>,
    end_timestamp: Option<i64>,
) -> DiscordActivity {
    let unknown_album = "";
    let render = |tpl: &str| {
        render_discord_template(
            tpl,
            song_title,
            artist_name,
            album_name,
            song_id,
            artist_id,
            album_id,
            unknown_album,
        )
    };

    let (state, details, b1_label, b1_url, b2_label, b2_url) = if cfg.advanced_mode {
        (
            Some(render(if cfg.name_template.is_empty() {
                "{artist.name}"
            } else {
                &cfg.name_template
            })),
            Some(render(if cfg.details_template.is_empty() {
                "{song.name}"
            } else {
                &cfg.details_template
            })),
            cfg.btn1_enabled.then(|| {
                render(if cfg.btn1_label.is_empty() {
                    "Listen"
                } else {
                    &cfg.btn1_label
                })
            }),
            cfg.btn1_enabled.then(|| {
                render(if cfg.btn1_url.is_empty() {
                    "{song.url}"
                } else {
                    &cfg.btn1_url
                })
            }),
            cfg.btn2_enabled.then(|| {
                render(if cfg.btn2_label.is_empty() {
                    "Get Metrolist"
                } else {
                    &cfg.btn2_label
                })
            }),
            cfg.btn2_enabled.then(|| {
                render(if cfg.btn2_url.is_empty() {
                    DISCORD_BUTTON2_DEFAULT_URL
                } else {
                    &cfg.btn2_url
                })
            }),
        )
    } else {
        (
            Some(artist_name.to_string()),
            Some(song_title.to_string()),
            cfg.basic_btn1_label.clone(),
            Some(format!("{DISCORD_YOUTUBE_WATCH_URL}{song_id}")),
            cfg.basic_btn2_label.clone(),
            Some(DISCORD_BUTTON2_DEFAULT_URL.to_string()),
        )
    };

    let rendered_name = match cfg.activity_name.as_deref().filter(|s| !s.is_empty()) {
        Some(name_tpl) if cfg.advanced_mode => render(name_tpl),
        Some(name_literal) => name_literal.to_string(),
        None => song_title.to_string(),
    };

    let large_text = if cfg.advanced_mode {
        Some(render(if cfg.album_template.is_empty() {
            "{album.name}"
        } else {
            &cfg.album_template
        }))
    } else {
        album_name.map(ToString::to_string)
    };

    DiscordActivity {
        activity_type: cfg.activity_type,
        name: rendered_name,
        state,
        details,
        start_timestamp,
        end_timestamp,
        large_image: song_thumbnail.map(ToString::to_string),
        large_text,
        small_image: artist_thumbnail.map(ToString::to_string),
        small_text: Some(artist_name.to_string()),
        button1_label: b1_label,
        button1_url: b1_url,
        button2_label: b2_label,
        button2_url: b2_url,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscordPkceChallenge {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscordTokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

pub fn generate_discord_pkce() -> Result<DiscordPkceChallenge> {
    let mut verifier_bytes = [0u8; 32];
    getrandom::fill(&mut verifier_bytes)
        .map_err(|e| IntegrationsError::Crypto(format!("PKCE rng failed: {e}")))?;
    let mut state_bytes = [0u8; 16];
    getrandom::fill(&mut state_bytes)
        .map_err(|e| IntegrationsError::Crypto(format!("State rng failed: {e}")))?;

    let verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = URL_SAFE_NO_PAD.encode(state_bytes);
    Ok(DiscordPkceChallenge {
        verifier,
        challenge,
        state,
    })
}

pub fn build_discord_authorize_url(pkce: &DiscordPkceChallenge) -> String {
    format!(
        "{DISCORD_OAUTH_AUTHORIZE_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={}",
        urlencoding::encode(DISCORD_APP_ID),
        urlencoding::encode(DISCORD_REDIRECT_URI),
        urlencoding::encode(DISCORD_OAUTH_SCOPES),
        urlencoding::encode(&pkce.challenge),
        urlencoding::encode(&pkce.state),
    )
}

pub async fn exchange_discord_code(
    http: &reqwest::Client,
    code: &str,
    code_verifier: &str,
) -> Result<DiscordTokenResponse> {
    let body = format!(
        "client_id={}&grant_type=authorization_code&code={}&redirect_uri={}&code_verifier={}",
        urlencoding::encode(DISCORD_APP_ID),
        urlencoding::encode(code),
        urlencoding::encode(DISCORD_REDIRECT_URI),
        urlencoding::encode(code_verifier),
    );
    let resp = http
        .post(DISCORD_OAUTH_TOKEN_URL)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(body)
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(IntegrationsError::Auth(format!(
            "Discord OAuth token exchange HTTP {}",
            resp.status()
        )));
    }
    Ok(resp.json().await?)
}

pub async fn fetch_discord_current_user(
    http: &reqwest::Client,
    access_token: &str,
) -> Result<DiscordUser> {
    let resp = http
        .get(DISCORD_USER_ME_URL)
        .header(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {access_token}"),
        )
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(IntegrationsError::Auth(format!(
            "Discord user profile HTTP {}",
            resp.status()
        )));
    }
    Ok(resp.json().await?)
}

/// Resolves external HTTPS artwork URLs into Discord `mp:...` external assets with caching.
#[derive(Clone)]
pub struct DiscordExternalAssets {
    http: reqwest::Client,
    cache: Arc<Mutex<HashMap<String, String>>>,
}

impl DiscordExternalAssets {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn resolve_assets(&self, urls: &[String]) -> Result<HashMap<String, String>> {
        let mut out = HashMap::new();
        let mut missing = Vec::new();
        {
            let cache = self.cache.lock().expect("assets cache poisoned");
            for u in urls {
                if u.starts_with("mp:") {
                    out.insert(u.clone(), u.clone());
                } else if let Some(cached) = cache.get(u) {
                    out.insert(u.clone(), cached.clone());
                } else if u.starts_with("https://") || u.starts_with("http://") {
                    missing.push(u.clone());
                }
            }
        }
        if missing.is_empty() {
            return Ok(out);
        }
        let endpoint =
            format!("https://discord.com/api/v9/applications/{DISCORD_APP_ID}/external-assets");
        let resp = self
            .http
            .post(&endpoint)
            .json(&json!({ "urls": missing }))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(IntegrationsError::Protocol(format!(
                "Discord external-assets HTTP {}",
                resp.status()
            )));
        }
        let entries: Vec<Value> = resp.json().await?;
        let mut cache = self.cache.lock().expect("assets cache poisoned");
        if cache.len() > 2048 {
            cache.clear();
        }
        for entry in entries {
            let Some(url) = entry.get("url").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(ext) = entry.get("external_asset_path").and_then(|v| v.as_str()) else {
                continue;
            };
            let mp = if ext.starts_with("mp:") {
                ext.to_string()
            } else {
                format!("mp:{ext}")
            };
            cache.insert(url.to_string(), mp.clone());
            out.insert(url.to_string(), mp);
        }
        Ok(out)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscordGatewayEvent {
    Connecting,
    Ready { session_id: Option<String> },
    Resumed,
    Disconnected { code: u16, reason: String },
    Error(String),
}

/// Async Discord Gateway v10 Rich Presence client with heartbeat + >= 5s presence pacing.
pub struct DiscordGatewayClient {
    presence_tx: mpsc::Sender<String>,
    shutdown_tx: watch::Sender<bool>,
}

impl DiscordGatewayClient {
    pub fn connect(token: String, event_tx: mpsc::UnboundedSender<DiscordGatewayEvent>) -> Self {
        let (presence_tx, mut presence_rx) = mpsc::channel::<String>(8);
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        tokio::spawn(async move {
            let mut gateway_url = DISCORD_GATEWAY_URL.to_string();
            let mut session_id: Option<String> = None;
            let mut seq: Option<i64> = None;
            let mut latest_presence: Option<String> = None;
            let mut last_presence_sent = Instant::now() - Duration::from_secs(10);

            loop {
                if *shutdown_rx.borrow() {
                    break;
                }
                let _ = event_tx.send(DiscordGatewayEvent::Connecting);
                let conn = connect_async(&gateway_url).await;
                let (ws, _) = match conn {
                    Ok(pair) => pair,
                    Err(e) => {
                        let _ = event_tx.send(DiscordGatewayEvent::Error(e.to_string()));
                        tokio::select! {
                            _ = sleep(Duration::from_secs(5)) => {}
                            _ = shutdown_rx.changed() => break,
                        }
                        continue;
                    }
                };
                let (mut sink, mut stream) = ws.split();
                let mut heartbeat_interval_ms = DISCORD_DEFAULT_HEARTBEAT_MS;
                let mut hb_deadline = Instant::now() + Duration::from_secs(3600);
                let mut ready = false;

                loop {
                    let presence_wait = if ready && latest_presence.is_some() {
                        let target = last_presence_sent
                            + Duration::from_millis(DISCORD_MIN_PRESENCE_INTERVAL_MS);
                        if Instant::now() >= target {
                            Duration::from_millis(0)
                        } else {
                            target.saturating_duration_since(Instant::now())
                        }
                    } else {
                        Duration::from_secs(3600)
                    };

                    tokio::select! {
                        _ = shutdown_rx.changed() => {
                            let _ = sink.close().await;
                            return;
                        }
                        Some(frame) = presence_rx.recv() => {
                            latest_presence = Some(frame);
                        }
                        _ = tokio::time::sleep_until(hb_deadline) => {
                            let hb = json!({
                                "op": OP_HEARTBEAT,
                                "d": seq,
                            });
                            if sink.send(Message::Text(hb.to_string().into())).await.is_err() {
                                break;
                            }
                            hb_deadline = Instant::now() + Duration::from_millis(heartbeat_interval_ms);
                        }
                        _ = sleep(presence_wait), if ready && latest_presence.is_some() => {
                            if let Some(frame) = latest_presence.take() {
                                if sink.send(Message::Text(frame.into())).await.is_err() {
                                    break;
                                }
                                last_presence_sent = Instant::now();
                            }
                        }
                        incoming = stream.next() => {
                            let Some(msg_res) = incoming else {
                                break;
                            };
                            match msg_res {
                                Ok(Message::Text(txt)) => {
                                    let Ok(val) = serde_json::from_str::<Value>(&txt) else {
                                        continue;
                                    };
                                    if let Some(s) = val.get("s").and_then(|v| v.as_i64()) {
                                        seq = Some(s);
                                    }
                                    let op = val.get("op").and_then(|v| v.as_i64()).unwrap_or(-1);
                                    match op {
                                        OP_HELLO => {
                                            if let Some(iv) = val.pointer("/d/heartbeat_interval").and_then(|v| v.as_u64()) {
                                                heartbeat_interval_ms = iv;
                                            }
                                            hb_deadline = Instant::now() + Duration::from_millis(heartbeat_interval_ms / 2);
                                            let init = if let (Some(sid), Some(last_seq)) = (&session_id, seq) {
                                                json!({
                                                    "op": OP_RESUME,
                                                    "d": {
                                                        "token": token,
                                                        "session_id": sid,
                                                        "seq": last_seq,
                                                    }
                                                })
                                            } else {
                                                json!({
                                                    "op": OP_IDENTIFY,
                                                    "d": {
                                                        "token": token,
                                                        "intents": 0,
                                                        "properties": {
                                                            "os": std::env::consts::OS,
                                                            "browser": "Metrolist",
                                                            "device": "Metrolist Desktop",
                                                        },
                                                        "compress": false,
                                                    }
                                                })
                                            };
                                            if sink.send(Message::Text(init.to_string().into())).await.is_err() {
                                                break;
                                            }
                                        }
                                        OP_HEARTBEAT => {
                                            let hb = json!({ "op": OP_HEARTBEAT, "d": seq });
                                            let _ = sink.send(Message::Text(hb.to_string().into())).await;
                                        }
                                        OP_HEARTBEAT_ACK => {}
                                        OP_DISPATCH => {
                                            match val.get("t").and_then(|v| v.as_str()) {
                                                Some("READY") => {
                                                    session_id = val.pointer("/d/session_id").and_then(|v| v.as_str()).map(ToString::to_string);
                                                    if let Some(rurl) = val.pointer("/d/resume_gateway_url").and_then(|v| v.as_str()) {
                                                        gateway_url = if rurl.contains("encoding=json") {
                                                            rurl.to_string()
                                                        } else {
                                                            format!("{}/?v=10&encoding=json", rurl.trim_end_matches('/'))
                                                        };
                                                    }
                                                    ready = true;
                                                    let _ = event_tx.send(DiscordGatewayEvent::Ready { session_id: session_id.clone() });
                                                }
                                                Some("RESUMED") => {
                                                    ready = true;
                                                    let _ = event_tx.send(DiscordGatewayEvent::Resumed);
                                                }
                                                _ => {}
                                            }
                                        }
                                        OP_INVALID_SESSION => {
                                            let resumable = val.get("d").and_then(|v| v.as_bool()).unwrap_or(false);
                                            if !resumable {
                                                session_id = None;
                                                seq = None;
                                            }
                                            break;
                                        }
                                        OP_RECONNECT => break,
                                        _ => {}
                                    }
                                }
                                Ok(Message::Close(frame)) => {
                                    let (code, reason) = frame
                                        .map(|f| (u16::from(f.code), f.reason.to_string()))
                                        .unwrap_or((1000, String::new()));
                                    let _ = event_tx.send(DiscordGatewayEvent::Disconnected { code, reason });
                                    break;
                                }
                                Err(e) => {
                                    let _ = event_tx.send(DiscordGatewayEvent::Error(e.to_string()));
                                    break;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                tokio::select! {
                    _ = sleep(Duration::from_secs(3)) => {}
                    _ = shutdown_rx.changed() => break,
                }
            }
        });

        Self {
            presence_tx,
            shutdown_tx,
        }
    }

    pub async fn send_presence(&self, frame_json: String) -> Result<()> {
        self.presence_tx
            .send(frame_json)
            .await
            .map_err(|_| IntegrationsError::WebSocket("Discord gateway closed".into()))
    }

    pub fn close(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

#[cfg(windows)]
type DiscordIpcStream = std::fs::File;

#[cfg(unix)]
type DiscordIpcStream = std::os::unix::net::UnixStream;

/// Optional local IPC pipe/socket client for Discord Desktop (`\\.\pipe\discord-ipc-0..9` on Windows,
/// `$XDG_RUNTIME_DIR/discord-ipc-0..9` and Flatpak/Snap paths on Unix).
pub struct DiscordIpcClient {
    pipe: DiscordIpcStream,
}

impl DiscordIpcClient {
    #[cfg(windows)]
    fn open_ipc_stream() -> Result<DiscordIpcStream> {
        let mut last_err = None;
        for idx in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{idx}");
            match OpenOptions::new().read(true).write(true).open(&path) {
                Ok(file) => return Ok(file),
                Err(e) => last_err = Some(e),
            }
        }
        Err(IntegrationsError::Io(last_err.unwrap_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "Discord IPC pipe not found")
        })))
    }

    #[cfg(unix)]
    fn open_ipc_stream() -> Result<DiscordIpcStream> {
        use std::os::unix::net::UnixStream;
        use std::path::PathBuf;

        let mut base_dirs: Vec<PathBuf> = Vec::new();
        for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
            if let Ok(val) = std::env::var(var)
                && !val.trim().is_empty()
            {
                let p = PathBuf::from(val);
                base_dirs.push(p.clone());
                base_dirs.push(p.join("app/com.discordapp.Discord"));
                base_dirs.push(p.join("snap.discord"));
            }
        }
        base_dirs.push(PathBuf::from("/tmp"));

        let mut last_err = None;
        for dir in base_dirs {
            for idx in 0..10 {
                let path = dir.join(format!("discord-ipc-{idx}"));
                match UnixStream::connect(&path) {
                    Ok(stream) => return Ok(stream),
                    Err(e) => last_err = Some(e),
                }
            }
        }
        Err(IntegrationsError::Io(last_err.unwrap_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "Discord IPC socket not found")
        })))
    }

    pub fn connect_any(client_id: &str) -> Result<Self> {
        let mut file = Self::open_ipc_stream()?;
        let handshake = json!({ "v": 1, "client_id": client_id }).to_string();
        Self::write_frame(&mut file, 0, handshake.as_bytes())?;
        let (_op, _resp) = Self::read_frame(&mut file)?;
        Ok(Self { pipe: file })
    }

    pub fn set_activity(
        &mut self,
        activity: Option<&DiscordActivity>,
        paused: bool,
    ) -> Result<Value> {
        let pid = std::process::id();
        let nonce = format!(
            "{pid}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let act_json = match activity {
            Some(a) => {
                let mut obj = json!({
                    "name": a.name,
                    "type": a.activity_type,
                });
                if let Some(d) = &a.details {
                    obj["details"] = json!(d);
                }
                if let Some(s) = &a.state {
                    obj["state"] = json!(s);
                }
                if !paused && (a.start_timestamp.is_some() || a.end_timestamp.is_some()) {
                    let mut ts = json!({});
                    if let Some(st) = a.start_timestamp {
                        ts["start"] = json!(st);
                    }
                    if let Some(en) = a.end_timestamp {
                        ts["end"] = json!(en);
                    }
                    obj["timestamps"] = ts;
                }
                obj
            }
            None => Value::Null,
        };
        let frame = json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": pid,
                "activity": act_json,
            },
            "nonce": nonce,
        });
        Self::write_frame(&mut self.pipe, 1, frame.to_string().as_bytes())?;
        let (_op, payload) = Self::read_frame(&mut self.pipe)?;
        Ok(serde_json::from_slice(&payload)?)
    }

    fn write_frame<W: Write>(file: &mut W, opcode: u32, payload: &[u8]) -> Result<()> {
        file.write_all(&opcode.to_le_bytes())?;
        file.write_all(&(payload.len() as u32).to_le_bytes())?;
        file.write_all(payload)?;
        file.flush()?;
        Ok(())
    }

    fn read_frame<R: Read>(file: &mut R) -> Result<(u32, Vec<u8>)> {
        let mut hdr = [0u8; 8];
        file.read_exact(&mut hdr)?;
        let opcode = u32::from_le_bytes(hdr[0..4].try_into().expect("slice"));
        let len = u32::from_le_bytes(hdr[4..8].try_into().expect("slice")) as usize;
        if len > 256 * 1024 {
            return Err(IntegrationsError::Protocol(format!(
                "Discord IPC frame too large: {len}"
            )));
        }
        let mut buf = vec![0u8; len];
        file.read_exact(&mut buf)?;
        Ok((opcode, buf))
    }
}
