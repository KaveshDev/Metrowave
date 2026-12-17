use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{
    AUTHORIZATION, CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, ORIGIN, REFERER,
    USER_AGENT,
};
use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use crate::error::{InnerTubeError, Result};
use crate::models::{YouTubeClient, YouTubeLocale};

pub const API_BASE_MUSIC: &str = "https://music.youtube.com/youtubei/v1";
pub const ORIGIN_MUSIC: &str = "https://music.youtube.com";
pub const REFERER_MUSIC: &str = "https://music.youtube.com/";
pub const API_BASE_WWW: &str = "https://www.youtube.com/youtubei/v1";
pub const ORIGIN_WWW: &str = "https://www.youtube.com";
pub const REFERER_WWW: &str = "https://www.youtube.com/";
pub const API_BASE_MWEB: &str = "https://m.youtube.com/youtubei/v1";
pub const ORIGIN_MWEB: &str = "https://m.youtube.com";
pub const REFERER_MWEB: &str = "https://m.youtube.com/";
pub const API_BASE_STUDIO: &str = "https://studio.youtube.com/youtubei/v1";
pub const ORIGIN_STUDIO: &str = "https://studio.youtube.com";
pub const REFERER_STUDIO: &str = "https://studio.youtube.com/";

pub const MAX_API_RESPONSE_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_PLAYER_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct SessionSnapshot {
    pub locale: YouTubeLocale,
    pub visitor_data: Option<String>,
    pub data_sync_id: Option<String>,
    pub delegated_session_id: Option<String>,
    pub auth_user: String,
    pub cookie: Option<String>,
    pub sapisid: Option<String>,
    pub use_login_for_browse: bool,
    pub generation: u64,
}

impl SessionSnapshot {
    pub fn has_sap_cookie_auth(&self) -> bool {
        self.cookie.as_deref().is_some_and(|c| !c.is_empty())
            && self.sapisid.as_deref().is_some_and(|s| !s.is_empty())
    }
}

/// Async InnerTube HTTP client handling session cookies, `SAPISIDHASH` signing, and retries.
#[derive(Clone)]
pub struct InnerTubeClient {
    http: Client,
    http1_http: Client,
    no_redirect_http: Client,
    api_base_override: Option<String>,
    session: Arc<RwLock<SessionSnapshot>>,
}

#[cfg(target_os = "android")]
pub fn android_rustls_config(http1_only: bool) -> rustls::ClientConfig {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("valid rustls protocol versions")
    .with_root_certificates(roots)
    .with_no_client_auth();
    cfg.alpn_protocols = if http1_only {
        vec![b"http/1.1".to_vec()]
    } else {
        vec![b"h2".to_vec(), b"http/1.1".to_vec()]
    };
    cfg
}

pub fn configure_http_builder(
    mut builder: reqwest::ClientBuilder,
    http1_only: bool,
) -> reqwest::ClientBuilder {
    if http1_only {
        builder = builder.http1_only();
    }
    #[cfg(target_os = "android")]
    {
        builder = builder.tls_backend_preconfigured(android_rustls_config(http1_only));
    }
    builder
}

pub fn build_http_client(
    timeout: Duration,
    connect_timeout: Duration,
    http1_only: bool,
) -> std::result::Result<reqwest::Client, reqwest::Error> {
    configure_http_builder(Client::builder(), http1_only)
        .connect_timeout(connect_timeout)
        .timeout(timeout)
        .build()
}

impl InnerTubeClient {
    pub fn new(locale: YouTubeLocale) -> Result<Self> {
        let http = configure_http_builder(Client::builder(), false)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(8)
            .build()?;
        let http1_http = configure_http_builder(Client::builder(), true)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(8)
            .build()?;
        let no_redirect_http = configure_http_builder(Client::builder(), false)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            http1_http,
            no_redirect_http,
            api_base_override: None,
            session: Arc::new(RwLock::new(SessionSnapshot {
                locale,
                visitor_data: None,
                data_sync_id: None,
                delegated_session_id: None,
                auth_user: "0".into(),
                cookie: None,
                sapisid: None,
                use_login_for_browse: false,
                generation: 1,
            })),
        })
    }

    pub fn http(&self) -> &Client {
        &self.http
    }

    pub fn no_redirect_http(&self) -> &Client {
        &self.no_redirect_http
    }

    pub fn with_api_base(mut self, api_base: impl Into<String>) -> Self {
        self.api_base_override = Some(api_base.into());
        self
    }

    pub fn session_snapshot(&self) -> SessionSnapshot {
        self.session.read().expect("session lock").clone()
    }

    pub fn set_locale(&self, locale: YouTubeLocale) {
        let mut g = self.session.write().expect("session lock");
        g.locale = locale;
        g.generation += 1;
    }

    pub fn replace_session(
        &self,
        cookie: Option<&str>,
        visitor_data: Option<&str>,
        data_sync_id: Option<&str>,
        auth_user: &str,
        use_login_for_browse: bool,
        delegated_session_id: Option<&str>,
    ) -> Result<()> {
        let sanitized_cookie = cookie
            .filter(|c| !c.trim().is_empty())
            .map(sanitize_cookie_string)
            .transpose()?;
        let sapisid = sanitized_cookie.as_deref().and_then(resolve_sapisid_value);
        let auth_user_clean: String = auth_user.chars().filter(|c| c.is_ascii_digit()).collect();
        let auth_user = if auth_user_clean.is_empty() {
            "0".into()
        } else {
            auth_user_clean
        };

        let mut g = self.session.write().expect("session lock");
        g.cookie = sanitized_cookie;
        g.sapisid = sapisid;
        g.visitor_data = sanitize_visitor_data(visitor_data);
        g.data_sync_id = data_sync_id.filter(|s| !s.is_empty()).map(str::to_string);
        g.delegated_session_id = delegated_session_id
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
        g.auth_user = auth_user;
        g.use_login_for_browse = use_login_for_browse;
        g.generation += 1;
        Ok(())
    }

    pub fn set_visitor_data(&self, visitor_data: Option<String>) {
        let mut g = self.session.write().expect("session lock");
        g.visitor_data = sanitize_visitor_data(visitor_data.as_deref());
    }

    /// Posts an InnerTube JSON request to `endpoint` with retry backoff and size limits.
    #[allow(clippy::too_many_arguments)]
    pub async fn post_endpoint(
        &self,
        client: &YouTubeClient,
        endpoint: &str,
        mut body: Value,
        set_login: bool,
        include_account_cookies: bool,
        extra_headers: &[(&str, &str)],
        max_bytes: usize,
    ) -> Result<Value> {
        let session = self.session_snapshot();
        let (api_base, origin, referer) = resolve_endpoints(client, endpoint);
        let base = self
            .api_base_override
            .as_deref()
            .map(|b| b.trim_end_matches('/'))
            .unwrap_or(api_base);
        let url = format!("{base}/{endpoint}?prettyPrint=false");

        if let Some(obj) = body.as_object_mut()
            && !obj.contains_key("context")
        {
            let on_behalf = session.delegated_session_id.as_deref();
            obj.insert(
                "context".into(),
                client.context_json(&session.locale, session.visitor_data.as_deref(), on_behalf),
            );
        }

        let body_bytes = serde_json::to_vec(&body)?;
        let headers = build_client_headers(
            client,
            &session,
            origin,
            if client.is_embedded {
                "https://www.reddit.com/"
            } else {
                referer
            },
            set_login,
            include_account_cookies,
            extra_headers,
        );

        let resp_bytes = self
            .post_with_retries(&url, headers, body_bytes, max_bytes)
            .await?;
        Ok(serde_json::from_slice(&resp_bytes)?)
    }

    async fn post_with_retries(
        &self,
        url: &str,
        headers: HeaderMap,
        body_bytes: Vec<u8>,
        max_bytes: usize,
    ) -> Result<Vec<u8>> {
        let mut use_http1 = false;
        let mut delay = Duration::from_millis(400);
        for attempt in 0..3 {
            let client = if use_http1 {
                &self.http1_http
            } else {
                &self.http
            };
            let resp = match client
                .post(url)
                .headers(headers.clone())
                .body(body_bytes.clone())
                .send()
                .await
            {
                Ok(r) => r,
                Err(err) => {
                    if err.is_builder() || err.is_redirect() {
                        return Err(err.into());
                    }
                    let retryable_transport =
                        err.is_connect() || err.is_timeout() || err.is_request() || err.is_body();
                    if retryable_transport && attempt < 2 {
                        use_http1 = true;
                        tokio::time::sleep(delay).await;
                        delay *= 2;
                        continue;
                    }
                    return Err(err.into());
                }
            };
            let status = resp.status();
            if status.is_success() {
                match read_bounded_bytes(resp, max_bytes).await {
                    Ok(bytes) => return Ok(bytes),
                    Err(InnerTubeError::Http(err))
                        if (err.is_request()
                            || err.is_timeout()
                            || err.is_body()
                            || err.is_connect())
                            && attempt < 2 =>
                    {
                        use_http1 = true;
                        tokio::time::sleep(delay).await;
                        delay *= 2;
                        continue;
                    }
                    Err(err) => return Err(err),
                }
            }
            let retryable = matches!(
                status,
                StatusCode::REQUEST_TIMEOUT
                    | StatusCode::TOO_EARLY
                    | StatusCode::TOO_MANY_REQUESTS
                    | StatusCode::INTERNAL_SERVER_ERROR
                    | StatusCode::BAD_GATEWAY
                    | StatusCode::SERVICE_UNAVAILABLE
                    | StatusCode::GATEWAY_TIMEOUT
            );
            if retryable && attempt < 2 {
                tokio::time::sleep(delay).await;
                delay *= 2;
                continue;
            }
            let err_text = resp.text().await.unwrap_or_default();
            return Err(InnerTubeError::HttpStatus {
                status: status.as_u16(),
                message: err_text.chars().take(240).collect(),
            });
        }
        unreachable!()
    }

    pub async fn browse(
        &self,
        client: &YouTubeClient,
        browse_id: Option<&str>,
        params: Option<&str>,
        continuation: Option<&str>,
        set_login: bool,
    ) -> Result<Value> {
        let mut body = json!({});
        let obj = body.as_object_mut().unwrap();
        if let Some(id) = browse_id {
            obj.insert("browseId".into(), json!(id));
        }
        if let Some(p) = params {
            obj.insert("params".into(), json!(p));
        }
        if let Some(c) = continuation {
            obj.insert("continuation".into(), json!(c));
        }
        self.post_endpoint(
            client,
            "browse",
            body,
            set_login,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn search(
        &self,
        client: &YouTubeClient,
        query: Option<&str>,
        params: Option<&str>,
        continuation: Option<&str>,
    ) -> Result<Value> {
        let mut body = json!({});
        let obj = body.as_object_mut().unwrap();
        if let Some(q) = query {
            obj.insert("query".into(), json!(q));
        }
        if let Some(p) = params {
            obj.insert("params".into(), json!(p));
        }
        if let Some(c) = continuation {
            obj.insert("continuation".into(), json!(c));
        }
        self.post_endpoint(
            client,
            "search",
            body,
            self.session_snapshot().use_login_for_browse,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn get_search_suggestions(
        &self,
        client: &YouTubeClient,
        input: &str,
    ) -> Result<Value> {
        self.post_endpoint(
            client,
            "music/get_search_suggestions",
            json!({ "input": input }),
            self.session_snapshot().use_login_for_browse,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn next(
        &self,
        client: &YouTubeClient,
        video_id: Option<&str>,
        playlist_id: Option<&str>,
        playlist_set_video_id: Option<&str>,
        index: Option<i32>,
        params: Option<&str>,
        continuation: Option<&str>,
    ) -> Result<Value> {
        let mut body = json!({
            "enablePersistentPlaylistPanel": true,
            "isAudioOnly": true,
            "tunerSettingValue": "AUTOMIX_SETTING_NORMAL",
        });
        let obj = body.as_object_mut().unwrap();
        if let Some(v) = video_id {
            obj.insert("videoId".into(), json!(v));
        }
        if let Some(p) = playlist_id {
            obj.insert("playlistId".into(), json!(p));
        }
        if let Some(sv) = playlist_set_video_id {
            obj.insert("playlistSetVideoId".into(), json!(sv));
        }
        if let Some(i) = index {
            obj.insert("index".into(), json!(i));
        }
        if let Some(p) = params {
            obj.insert("params".into(), json!(p));
        }
        if let Some(c) = continuation {
            obj.insert("continuation".into(), json!(c));
        }
        self.post_endpoint(
            client,
            "next",
            body,
            self.session_snapshot().use_login_for_browse,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn get_queue(
        &self,
        client: &YouTubeClient,
        video_ids: &[&str],
        playlist_id: Option<&str>,
    ) -> Result<Value> {
        let mut body = json!({});
        let obj = body.as_object_mut().unwrap();
        if !video_ids.is_empty() {
            obj.insert("videoIds".into(), json!(video_ids));
        }
        if let Some(p) = playlist_id {
            obj.insert("playlistId".into(), json!(p));
        }
        self.post_endpoint(
            client,
            "music/get_queue",
            body,
            self.session_snapshot().use_login_for_browse,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn get_transcript(&self, client: &YouTubeClient, params: &str) -> Result<Value> {
        self.post_endpoint(
            client,
            "music/get_transcript",
            json!({ "params": params }),
            false,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn player(
        &self,
        client: &YouTubeClient,
        video_id: &str,
        playlist_id: Option<&str>,
        signature_timestamp: Option<i64>,
        po_token: Option<&str>,
        cpn: Option<&str>,
        include_account_cookies: bool,
    ) -> Result<Value> {
        let mut body = json!({
            "videoId": video_id,
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        let obj = body.as_object_mut().unwrap();
        if let Some(pl) = playlist_id {
            obj.insert("playlistId".into(), json!(pl));
        }
        if let Some(c) = cpn {
            obj.insert("cpn".into(), json!(c));
        }
        if let Some(sts) = signature_timestamp {
            obj.insert(
                "playbackContext".into(),
                json!({
                    "contentPlaybackContext": {
                        "signatureTimestamp": sts
                    }
                }),
            );
        }
        if let Some(pt) = po_token {
            obj.insert(
                "serviceIntegrityDimensions".into(),
                json!({ "poToken": pt }),
            );
        }
        self.post_endpoint(
            client,
            "player",
            body,
            client.login_supported && include_account_cookies,
            include_account_cookies,
            &[],
            MAX_PLAYER_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn account_menu(&self) -> Result<Value> {
        self.post_endpoint(
            &YouTubeClient::WEB_REMIX,
            "account/account_menu",
            json!({}),
            true,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn like_video(&self, video_id: &str, action: &str) -> Result<Value> {
        // `action` is `"like"`, `"dislike"`, or `"removelike"`.
        self.post_endpoint(
            &YouTubeClient::WEB_REMIX,
            &format!("like/{action}"),
            json!({ "target": { "videoId": video_id } }),
            true,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn subscribe(&self, channel_id: &str, subscribe: bool) -> Result<Value> {
        let endpoint = if subscribe {
            "subscription/subscribe"
        } else {
            "subscription/unsubscribe"
        };
        self.post_endpoint(
            &YouTubeClient::WEB_REMIX,
            endpoint,
            json!({ "channelIds": [channel_id] }),
            true,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn create_playlist(
        &self,
        title: &str,
        description: Option<&str>,
        privacy: &str,
        video_ids: &[&str],
    ) -> Result<Value> {
        let mut body = json!({
            "title": title,
            "privacyStatus": privacy,
        });
        let obj = body.as_object_mut().unwrap();
        if let Some(d) = description {
            obj.insert("description".into(), json!(d));
        }
        if !video_ids.is_empty() {
            obj.insert("videoIds".into(), json!(video_ids));
        }
        self.post_endpoint(
            &YouTubeClient::WEB_REMIX,
            "playlist/create",
            body,
            true,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn edit_playlist(&self, playlist_id: &str, actions: Value) -> Result<Value> {
        let pid = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        self.post_endpoint(
            &YouTubeClient::WEB_REMIX,
            "browse/edit_playlist",
            json!({ "playlistId": pid, "actions": actions }),
            true,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn delete_playlist(&self, playlist_id: &str) -> Result<Value> {
        let pid = playlist_id.strip_prefix("VL").unwrap_or(playlist_id);
        self.post_endpoint(
            &YouTubeClient::WEB_REMIX,
            "playlist/delete",
            json!({ "playlistId": pid }),
            true,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn feedback(&self, tokens: &[&str]) -> Result<Value> {
        self.post_endpoint(
            &YouTubeClient::WEB_REMIX,
            "feedback",
            json!({ "feedbackTokens": tokens }),
            true,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    pub async fn resolve_url(&self, raw_url: &str) -> Result<Value> {
        self.post_endpoint(
            &YouTubeClient::WEB_REMIX,
            "navigation/resolve_url",
            json!({ "url": raw_url }),
            self.session_snapshot().use_login_for_browse,
            true,
            &[],
            MAX_API_RESPONSE_BYTES,
        )
        .await
    }

    /// Generates an InnerTube `visitorData` string anonymously from YouTube.
    pub async fn fetch_fresh_visitor_data(&self) -> Result<Option<String>> {
        if let Ok(resp) = self
            .post_endpoint(
                &YouTubeClient::WEB,
                "visitor_data",
                json!({}),
                false,
                false,
                &[],
                1024 * 1024,
            )
            .await
            && let Some(vis) = resp
                .pointer("/responseContext/visitorData")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        {
            return Ok(Some(vis.to_string()));
        }

        let resp = self
            .post_endpoint(
                &YouTubeClient::WEB_REMIX,
                "guide",
                json!({}),
                false,
                false,
                &[],
                1024 * 1024,
            )
            .await?;
        Ok(resp
            .pointer("/responseContext/visitorData")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string))
    }
}

fn resolve_endpoints(
    client: &YouTubeClient,
    endpoint: &str,
) -> (&'static str, &'static str, &'static str) {
    if (endpoint == "player" && client.use_music_player_endpoint)
        || client.client_name == "WEB_REMIX"
    {
        (API_BASE_MUSIC, ORIGIN_MUSIC, REFERER_MUSIC)
    } else if client.client_name == "WEB_CREATOR" {
        (API_BASE_STUDIO, ORIGIN_STUDIO, REFERER_STUDIO)
    } else if client.client_name == "MWEB" {
        (API_BASE_MWEB, ORIGIN_MWEB, REFERER_MWEB)
    } else {
        (API_BASE_WWW, ORIGIN_WWW, REFERER_WWW)
    }
}

fn build_client_headers(
    client: &YouTubeClient,
    session: &SessionSnapshot,
    origin: &str,
    referer: &str,
    set_login: bool,
    include_account_cookies: bool,
    extra: &[(&str, &str)],
) -> HeaderMap {
    let mut map = HeaderMap::new();
    map.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    if let Ok(ua) = HeaderValue::from_str(client.user_agent) {
        map.insert(USER_AGENT, ua);
    }
    map.insert("X-Goog-Api-Format-Version", HeaderValue::from_static("1"));
    map.insert(
        "X-YouTube-Client-Name",
        HeaderValue::from_static(client.client_id),
    );
    map.insert(
        "X-YouTube-Client-Version",
        HeaderValue::from_static(client.client_version),
    );
    if let Ok(o) = HeaderValue::from_str(origin) {
        map.insert(ORIGIN, o.clone());
        map.insert("X-Origin", o);
    }
    if let Ok(r) = HeaderValue::from_str(referer) {
        map.insert(REFERER, r);
    }
    if let Ok(al) = HeaderValue::from_str(&session.locale.accept_language_header()) {
        map.insert("Accept-Language", al);
    }
    if let Some(vd) = &session.visitor_data
        && let Ok(v) = HeaderValue::from_str(vd)
    {
        map.insert("X-Goog-Visitor-Id", v);
    }
    if client.login_supported && include_account_cookies {
        let cookie_str = effective_pref_cookie(
            session.cookie.as_deref(),
            session.locale.hl.as_deref(),
            session.locale.gl.as_deref(),
        );
        if let Ok(cv) = HeaderValue::from_str(&cookie_str) {
            map.insert(COOKIE, cv);
        }
    }
    if set_login && client.login_supported && session.cookie.is_some() {
        if let Ok(au) = HeaderValue::from_str(&session.auth_user) {
            map.insert("X-Goog-AuthUser", au);
        }
        if let Some(pid) = &session.delegated_session_id
            && let Ok(pv) = HeaderValue::from_str(pid)
        {
            map.insert("X-Goog-PageId", pv);
        }
        if let Some(sapisid) = session.sapisid.as_deref()
            && let Some(auth) = sapisid_auth_header(origin, sapisid)
            && let Ok(av) = HeaderValue::from_str(&auth)
        {
            map.insert(AUTHORIZATION, av);
        }
    }
    for (k, v) in extra {
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            map.insert(hn, hv);
        }
    }
    map
}

pub fn sanitize_cookie_string(cookie: &str) -> Result<String> {
    let normalized: String = cookie
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\t')
        .collect();
    if normalized.chars().any(|c| c.is_control()) {
        return Err(InnerTubeError::Invalid(
            "Cookie must not contain control characters".into(),
        ));
    }
    let trimmed = normalized.trim();
    let stripped = trimmed
        .strip_prefix("Cookie:")
        .or_else(|| trimmed.strip_prefix("cookie:"))
        .unwrap_or(trimmed)
        .trim();
    Ok(stripped.to_string())
}

pub fn sanitize_visitor_data(visitor_data: Option<&str>) -> Option<String> {
    let filtered: String = visitor_data?
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    (!filtered.is_empty() && filtered.chars().all(|c| ('!'..='~').contains(&c))).then_some(filtered)
}

pub fn parse_cookie_string(cookie: &str) -> BTreeMap<String, String> {
    let Ok(clean) = sanitize_cookie_string(cookie) else {
        return BTreeMap::new();
    };
    let mut map = BTreeMap::new();
    for pair in clean.split(';') {
        let pair = pair.trim();
        if pair.is_empty() {
            continue;
        }
        let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = raw_k
            .trim()
            .strip_prefix("Cookie:")
            .or_else(|| raw_k.trim().strip_prefix("cookie:"))
            .unwrap_or(raw_k.trim())
            .trim();
        map.insert(key.to_string(), raw_v.trim().to_string());
    }
    map
}

pub fn resolve_sapisid_value(cookie: &str) -> Option<String> {
    let map = parse_cookie_string(cookie);
    for key in ["SAPISID", "__Secure-3PAPISID", "__Secure-1PAPISID"] {
        if let Some(val) = map.get(key).filter(|s| !s.is_empty()) {
            return Some(val.clone());
        }
    }
    None
}

pub fn sapisid_auth_header(origin: &str, sapisid: &str) -> Option<String> {
    if sapisid.is_empty() {
        return None;
    }
    let now_sec = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some(sapisid_auth_header_at(origin, sapisid, now_sec))
}

pub fn sapisid_auth_header_at(origin: &str, sapisid: &str, epoch_secs: u64) -> String {
    let input = format!("{epoch_secs} {sapisid} {origin}");
    let digest = Sha1::digest(input.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("SAPISIDHASH {epoch_secs}_{hex}")
}

fn effective_pref_cookie(cookie: Option<&str>, hl: Option<&str>, gl: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(c) = cookie.filter(|s| !s.is_empty()) {
        parts.push(c.to_string());
    }
    if cookie.is_none_or(|c| !c.contains("PREF=")) {
        let mut pref = vec!["f6=40000".to_string(), "f7=100".to_string()];
        if let Some(h) = hl {
            pref.push(format!("hl={h}"));
        }
        if let Some(g) = gl {
            pref.push(format!("gl={g}"));
        }
        parts.push(format!("PREF={}", pref.join("&")));
    }
    parts.join("; ")
}

pub async fn read_bounded_bytes(mut resp: Response, max_bytes: usize) -> Result<Vec<u8>> {
    if let Some(len) = resp.content_length()
        && len as usize > max_bytes
    {
        return Err(InnerTubeError::ResponseTooLarge { limit: max_bytes });
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if out.len() + chunk.len() > max_bytes {
            return Err(InnerTubeError::ResponseTooLarge { limit: max_bytes });
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}
