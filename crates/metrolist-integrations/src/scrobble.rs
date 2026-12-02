use crate::error::{
    IntegrationsError, Result, ScrobbleFailureDisposition, parse_retry_after_ms,
    scrobble_status_disposition,
};
use md5::{Digest, Md5};
use metrolist_db::{MusicDatabase, PendingScrobble, dao_cache};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const LASTFM_API_ROOT: &str = "https://ws.audioscrobbler.com/2.0/";
pub const LASTFM_PLACEHOLDER_AVATAR_HASH: &str = "2a96cbd8b46e442fc41c2b86b821562f";
pub const LISTENBRAINZ_DEFAULT_API_ROOT: &str = "https://api.listenbrainz.org/1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastFmSession {
    pub key: String,
    pub name: String,
    pub subscriber: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastFmUserInfo {
    pub name: String,
    pub realname: String,
    pub url: String,
    pub image_url: Option<String>,
    pub playcount: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScrobbleTrackParams {
    pub artist: String,
    pub track: String,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub duration_secs: Option<i64>,
    pub timestamp_secs: Option<i64>,
}

/// Converts a Last.fm thumbnail URL to its full-resolution `i/u/ar0/` asset URL.
pub fn to_full_resolution_avatar_url(url: &str) -> String {
    if let Some(pos) = url.find("/i/u/") {
        let after = &url[pos + 5..];
        if let Some(slash) = after.find('/') {
            let prefix = &url[..pos + 5];
            let hash_and_rest = &after[slash + 1..];
            return format!("{prefix}ar0/{hash_and_rest}");
        }
    }
    url.to_string()
}

pub fn is_placeholder_avatar(url: &str) -> bool {
    url.contains(LASTFM_PLACEHOLDER_AVATAR_HASH)
}

/// Computes Last.fm `api_sig`: lowercase hex MD5 of alphabetically sorted
/// `key + value` pairs (excluding `"format"` and `"callback"`) + `secret`.
pub fn generate_lastfm_signature<'a>(
    params: impl IntoIterator<Item = (&'a str, &'a str)>,
    secret: &str,
) -> String {
    let mut sorted = BTreeMap::new();
    for (k, v) in params {
        if k != "format" && k != "callback" {
            sorted.insert(k, v);
        }
    }
    let mut material = String::new();
    for (k, v) in sorted {
        material.push_str(k);
        material.push_str(v);
    }
    material.push_str(secret);
    let digest = Md5::digest(material.as_bytes());
    let mut hex = String::with_capacity(32);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

#[derive(Clone)]
pub struct LastFmClient {
    http: reqwest::Client,
    api_key: String,
    secret: String,
    session_key: Option<String>,
}

impl LastFmClient {
    pub fn new(
        http: reqwest::Client,
        api_key: impl Into<String>,
        secret: impl Into<String>,
        session_key: Option<String>,
    ) -> Self {
        Self {
            http,
            api_key: api_key.into(),
            secret: secret.into(),
            session_key,
        }
    }

    pub fn set_session_key(&mut self, key: Option<String>) {
        self.session_key = key;
    }

    fn require_credentials(&self) -> Result<()> {
        if self.api_key.trim().is_empty() || self.secret.trim().is_empty() {
            return Err(IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Permanent,
                status_code: None,
                retry_after_ms: None,
                api_error_code: None,
                message: "Last.fm API key or secret is missing".to_string(),
            });
        }
        Ok(())
    }

    fn require_session<'a>(&'a self, override_session: Option<&'a str>) -> Result<&'a str> {
        override_session
            .or(self.session_key.as_deref())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Authentication,
                status_code: None,
                retry_after_ms: None,
                api_error_code: None,
                message: "No Last.fm session".to_string(),
            })
    }

    fn parse_response(status_code: u16, body: &str, retry_after: Option<&str>) -> Result<Value> {
        let retry_after_ms = parse_retry_after_ms(retry_after);
        let parsed: Value =
            serde_json::from_str(body).map_err(|_| IntegrationsError::Scrobble {
                disposition: scrobble_status_disposition(status_code),
                status_code: Some(status_code),
                retry_after_ms,
                api_error_code: None,
                message: format!("Last.fm returned an invalid response (HTTP {status_code})"),
            })?;
        if let Some(code) = parsed.get("error").and_then(|v| v.as_i64()) {
            let msg = parsed
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown Last.fm error")
                .to_string();
            let disposition = match code {
                4 | 9 | 14 => ScrobbleFailureDisposition::Authentication,
                11 | 16 | 29 => ScrobbleFailureDisposition::Retry,
                _ => ScrobbleFailureDisposition::Permanent,
            };
            return Err(IntegrationsError::Scrobble {
                disposition,
                status_code: Some(status_code),
                retry_after_ms,
                api_error_code: Some(code),
                message: format!("Last.fm error ({code}): {msg}"),
            });
        }
        if !(200..=299).contains(&status_code) {
            return Err(IntegrationsError::Scrobble {
                disposition: scrobble_status_disposition(status_code),
                status_code: Some(status_code),
                retry_after_ms,
                api_error_code: None,
                message: format!("Last.fm request failed (HTTP {status_code})"),
            });
        }
        Ok(parsed)
    }

    async fn signed_post(&self, mut params: BTreeMap<&'static str, String>) -> Result<Value> {
        self.require_credentials()?;
        let sig =
            generate_lastfm_signature(params.iter().map(|(&k, v)| (k, v.as_str())), &self.secret);
        params.insert("api_sig", sig);
        params.insert("format", "json".to_string());

        let encoded: String = params
            .iter()
            .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        let resp = self
            .http
            .post(LASTFM_API_ROOT)
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(encoded)
            .send()
            .await?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let text = resp.text().await?;
        Self::parse_response(status, &text, retry_after.as_deref())
    }

    pub async fn get_mobile_session(
        &self,
        username: &str,
        password: &str,
    ) -> Result<LastFmSession> {
        let mut params = BTreeMap::new();
        params.insert("method", "auth.getMobileSession".to_string());
        params.insert("username", username.to_string());
        params.insert("password", password.to_string());
        params.insert("api_key", self.api_key.clone());

        let root = self.signed_post(params).await?;
        let session = root
            .get("session")
            .ok_or_else(|| IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Authentication,
                status_code: None,
                retry_after_ms: None,
                api_error_code: None,
                message: "Missing session field in Last.fm auth response".to_string(),
            })?;
        Ok(LastFmSession {
            key: session
                .get("key")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            name: session
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            subscriber: session
                .get("subscriber")
                .and_then(|v| v.as_i64())
                .unwrap_or(0) as i32,
        })
    }

    pub async fn get_user_info(&self, username: &str) -> Result<LastFmUserInfo> {
        self.require_credentials()?;
        let url = format!(
            "{LASTFM_API_ROOT}?method=user.getinfo&user={}&api_key={}&format=json",
            urlencoding::encode(username),
            urlencoding::encode(&self.api_key)
        );
        let resp = self.http.get(&url).send().await?;
        let status = resp.status().as_u16();
        let text = resp.text().await?;
        let root = Self::parse_response(status, &text, None)?;
        let user = root
            .get("user")
            .ok_or_else(|| IntegrationsError::Protocol("Missing user object".into()))?;
        let image_url = user
            .get("image")
            .and_then(|v| v.as_array())
            .and_then(|arr| {
                arr.iter()
                    .rev()
                    .filter_map(|item| item.get("#text").and_then(|t| t.as_str()))
                    .find(|url| !url.is_empty() && !is_placeholder_avatar(url))
                    .map(to_full_resolution_avatar_url)
            });
        Ok(LastFmUserInfo {
            name: user
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            realname: user
                .get("realname")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            url: user
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            image_url,
            playcount: user
                .get("playcount")
                .and_then(|v| {
                    v.as_str()
                        .and_then(|s| s.parse().ok())
                        .or_else(|| v.as_i64())
                })
                .unwrap_or(0),
        })
    }

    pub async fn update_now_playing(
        &self,
        track: &ScrobbleTrackParams,
        session_override: Option<&str>,
    ) -> Result<()> {
        let sk = self.require_session(session_override)?.to_string();
        let mut params = BTreeMap::new();
        params.insert("method", "track.updateNowPlaying".to_string());
        params.insert("artist", track.artist.clone());
        params.insert("track", track.track.clone());
        params.insert("api_key", self.api_key.clone());
        params.insert("sk", sk);
        if let Some(album) = &track.album {
            params.insert("album", album.clone());
        }
        if let Some(album_artist) = &track.album_artist {
            params.insert("albumArtist", album_artist.clone());
        }
        if let Some(duration) = track.duration_secs {
            params.insert("duration", duration.to_string());
        }
        self.signed_post(params).await?;
        Ok(())
    }

    pub async fn scrobble(
        &self,
        track: &ScrobbleTrackParams,
        session_override: Option<&str>,
    ) -> Result<()> {
        let sk = self.require_session(session_override)?.to_string();
        let timestamp = track
            .timestamp_secs
            .ok_or_else(|| IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Permanent,
                status_code: None,
                retry_after_ms: None,
                api_error_code: None,
                message: "Scrobble timestamp is required".to_string(),
            })?;
        let mut params = BTreeMap::new();
        params.insert("method", "track.scrobble".to_string());
        params.insert("artist", track.artist.clone());
        params.insert("track", track.track.clone());
        params.insert("timestamp", timestamp.to_string());
        params.insert("api_key", self.api_key.clone());
        params.insert("sk", sk);
        params.insert("chosenByUser", "1".to_string());
        if let Some(album) = &track.album {
            params.insert("album", album.clone());
        }
        if let Some(album_artist) = &track.album_artist {
            params.insert("albumArtist", album_artist.clone());
        }
        if let Some(duration) = track.duration_secs {
            params.insert("duration", duration.to_string());
        }

        let resp = self.signed_post(params).await?;
        let accepted = resp
            .pointer("/scrobbles/@attr/accepted")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
            })
            .unwrap_or(0);
        if accepted <= 0 {
            return Err(IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Permanent,
                status_code: Some(200),
                retry_after_ms: None,
                api_error_code: None,
                message: "Last.fm did not accept the scrobble".to_string(),
            });
        }
        Ok(())
    }

    pub async fn love(
        &self,
        artist: &str,
        track: &str,
        love: bool,
        session_override: Option<&str>,
    ) -> Result<()> {
        let sk = self.require_session(session_override)?.to_string();
        let mut params = BTreeMap::new();
        params.insert(
            "method",
            if love { "track.love" } else { "track.unlove" }.to_string(),
        );
        params.insert("artist", artist.to_string());
        params.insert("track", track.to_string());
        params.insert("api_key", self.api_key.clone());
        params.insert("sk", sk);
        self.signed_post(params).await?;
        Ok(())
    }

    pub async fn get_recent_tracks(&self, user: &str, limit: usize) -> Result<Value> {
        self.require_credentials()?;
        let url = format!(
            "{LASTFM_API_ROOT}?method=user.getRecentTracks&user={}&api_key={}&limit={limit}&format=json&extended=1",
            urlencoding::encode(user),
            urlencoding::encode(&self.api_key)
        );
        let resp = self.http.get(&url).send().await?;
        let status = resp.status().as_u16();
        let text = resp.text().await?;
        let root = Self::parse_response(status, &text, None)?;
        root.get("recenttracks")
            .cloned()
            .ok_or_else(|| IntegrationsError::Protocol("No recent tracks found".into()))
    }
}

#[derive(Clone)]
pub struct ListenBrainzClient {
    http: reqwest::Client,
    api_root: String,
    token: Option<String>,
}

impl ListenBrainzClient {
    pub fn new(http: reqwest::Client, token: Option<String>, custom_root: Option<&str>) -> Self {
        let api_root = custom_root
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(LISTENBRAINZ_DEFAULT_API_ROOT)
            .trim_end_matches('/')
            .to_string();
        Self {
            http,
            api_root,
            token,
        }
    }

    fn require_token(&self) -> Result<&str> {
        self.token
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Authentication,
                status_code: None,
                retry_after_ms: None,
                api_error_code: None,
                message: "No ListenBrainz token configured".to_string(),
            })
    }

    pub async fn validate_token(&self) -> Result<String> {
        let token = self.require_token()?;
        let url = format!("{}/validate-token", self.api_root);
        let resp = self
            .http
            .get(&url)
            .header(reqwest::header::AUTHORIZATION, format!("Token {token}"))
            .send()
            .await?;
        let status = resp.status().as_u16();
        let text = resp.text().await?;
        let root: Value = serde_json::from_str(&text)?;
        if !(200..=299).contains(&status) {
            return Err(IntegrationsError::Scrobble {
                disposition: scrobble_status_disposition(status),
                status_code: Some(status),
                retry_after_ms: None,
                api_error_code: None,
                message: root
                    .get("error")
                    .or_else(|| root.get("message"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("ListenBrainz token check failed")
                    .to_string(),
            });
        }
        if root.get("valid").and_then(|v| v.as_bool()) == Some(true) {
            Ok(root
                .get("user_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string())
        } else {
            Err(IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Authentication,
                status_code: Some(status),
                retry_after_ms: None,
                api_error_code: None,
                message: "ListenBrainz token is invalid".to_string(),
            })
        }
    }

    pub async fn update_now_playing(&self, track: &ScrobbleTrackParams) -> Result<()> {
        self.submit_listen("playing_now", track).await
    }

    pub async fn scrobble(&self, track: &ScrobbleTrackParams) -> Result<()> {
        if track.timestamp_secs.is_none() {
            return Err(IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Permanent,
                status_code: None,
                retry_after_ms: None,
                api_error_code: None,
                message: "ListenBrainz scrobble timestamp required".into(),
            });
        }
        self.submit_listen("single", track).await
    }

    async fn submit_listen(&self, listen_type: &str, track: &ScrobbleTrackParams) -> Result<()> {
        let token = self.require_token()?;
        let mut metadata = json!({
            "artist_name": track.artist,
            "track_name": track.track,
        });
        if let Some(album) = &track.album {
            metadata["release_name"] = json!(album);
        }
        if let Some(duration) = track.duration_secs {
            metadata["additional_info"] = json!({
                "duration_ms": duration.saturating_mul(1000),
                "submission_client": "Metrolist",
            });
        }
        let mut listen = json!({
            "track_metadata": metadata,
        });
        if let Some(ts) = track.timestamp_secs {
            listen["listened_at"] = json!(ts);
        }
        let payload = json!({
            "listen_type": listen_type,
            "payload": [listen],
        });
        let url = format!("{}/submit-listens", self.api_root);
        let resp = self
            .http
            .post(&url)
            .header(reqwest::header::AUTHORIZATION, format!("Token {token}"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&payload)
            .send()
            .await?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let text = resp.text().await?;
        let root: Value = serde_json::from_str(&text).map_err(|_| IntegrationsError::Scrobble {
            disposition: scrobble_status_disposition(status),
            status_code: Some(status),
            retry_after_ms: parse_retry_after_ms(retry_after.as_deref()),
            api_error_code: None,
            message: format!("ListenBrainz invalid response (HTTP {status})"),
        })?;
        if !(200..=299).contains(&status) {
            return Err(IntegrationsError::Scrobble {
                disposition: scrobble_status_disposition(status),
                status_code: Some(status),
                retry_after_ms: parse_retry_after_ms(retry_after.as_deref()),
                api_error_code: None,
                message: root
                    .get("error")
                    .or_else(|| root.get("message"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("ListenBrainz request failed")
                    .to_string(),
            });
        }
        if root.get("status").and_then(|v| v.as_str()) != Some("ok") {
            return Err(IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Permanent,
                status_code: Some(status),
                retry_after_ms: None,
                api_error_code: None,
                message: "ListenBrainz rejected the listen".to_string(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrainSummary {
    pub sent: usize,
    pub dropped: usize,
    pub deferred: usize,
}

/// Drains offline queued scrobbles stored in `pending_scrobbles` through configured
/// Last.fm / ListenBrainz clients.
pub async fn flush_pending_scrobbles(
    db: &MusicDatabase,
    lastfm: Option<&LastFmClient>,
    listenbrainz: Option<&ListenBrainzClient>,
) -> Result<DrainSummary> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let pending: Vec<PendingScrobble> =
        db.with_conn(|c| dao_cache::due_pending_scrobbles(c, now_ms))?;
    let mut summary = DrainSummary::default();
    for item in pending {
        let params = ScrobbleTrackParams {
            artist: item.artist.clone(),
            track: item.track.clone(),
            album: item.album.clone(),
            album_artist: item.album_artist.clone(),
            duration_secs: item.duration.map(|d| d as i64),
            timestamp_secs: Some(item.timestamp),
        };
        let res = match item.provider.to_ascii_lowercase().as_str() {
            "lastfm" => match lastfm {
                Some(client) => client.scrobble(&params, None).await,
                None => {
                    summary.deferred += 1;
                    continue;
                }
            },
            "listenbrainz" => match listenbrainz {
                Some(client) => client.scrobble(&params).await,
                None => {
                    summary.deferred += 1;
                    continue;
                }
            },
            _ => Err(IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Permanent,
                status_code: None,
                retry_after_ms: None,
                api_error_code: None,
                message: format!("Unknown scrobble provider {}", item.provider),
            }),
        };
        match res {
            Ok(()) => {
                db.with_conn(|c| dao_cache::delete_pending_scrobble(c, &item.id))?;
                summary.sent += 1;
            }
            Err(IntegrationsError::Scrobble {
                disposition: ScrobbleFailureDisposition::Permanent,
                ..
            }) => {
                db.with_conn(|c| dao_cache::delete_pending_scrobble(c, &item.id))?;
                summary.dropped += 1;
            }
            Err(_) => {
                summary.deferred += 1;
            }
        }
    }
    Ok(summary)
}
