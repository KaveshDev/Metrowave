use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use regex::Regex;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::error::{InnerTubeError, Result};
use crate::models::YouTubeClient;

pub const PAGE_BOUND_TOKEN_ORIGIN_URL: &str = "https://www.youtube.com/robots.txt";
pub const PAGE_BOUND_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";

const BOTGUARD_REQUEST_KEY: &str = "O43z0dpjhgX20SCx4KAo";
const BOTGUARD_GOOGLE_API_KEY: &str = "AIzaSyDyT5W0Jh49F30Pqqtyfdf7pDLFKLJoAnw";
const CONSENT_COOKIE: &str = "SOCS=CAI";
const MINTER_EXPIRY_MARGIN_SECS: u64 = 600;
const TOKEN_CACHE_TTL_SECS: u64 = 600;
const JS_POLL_TIMEOUT_MS: u64 = 16_000;
const JS_POLL_INTERVAL_MS: u64 = 30;
const WEB_PAGE_LIMIT: usize = 4 * 1024 * 1024;
const INTERPRETER_LIMIT: usize = 8 * 1024 * 1024;
const INTEGRITY_LIMIT: usize = 1024 * 1024;
const IDENTIFIER_LIMIT: usize = 1024;

pub const PAGE_BOUND_TOKEN_SCRIPT: &str = r#"
var bgVmFunctions = null;
var poTokenMinter = null;
function loadBotGuard(challengeData) {
  var bgVm = window[challengeData.globalName];
  bgVmFunctions = null;
  if (!bgVm || !bgVm.a) throw new Error("BotGuard VM is unavailable");
  var vmLoad = bgVm.a(challengeData.program, function(asyncSnapshotFunction, shutdownFunction, passEventFunction, checkCameraFunction) {
    bgVmFunctions = { asyncSnapshotFunction: asyncSnapshotFunction, shutdownFunction: shutdownFunction,
      passEventFunction: passEventFunction, checkCameraFunction: checkCameraFunction };
  }, true, undefined, function() {}, [[], []], undefined, false,
    [function() {}, function() {}, function() {}, function() {}, function() {}]);
  return Promise.resolve(vmLoad).then(function() {
    return new Promise(function(resolve, reject) {
      var attempts = 0;
      var interval = setInterval(function() {
        if (bgVmFunctions && bgVmFunctions.asyncSnapshotFunction) { clearInterval(interval); resolve(bgVmFunctions); }
        else if (++attempts >= 10000) { clearInterval(interval); reject(new Error("Timed out waiting for BotGuard snapshot")); }
      }, 1);
    });
  });
}
function snapshot(vmFunctions, webPoSignalOutput) {
  return new Promise(function(resolve, reject) {
    try { vmFunctions.asyncSnapshotFunction(function(response) { resolve(response); },
      [undefined, undefined, webPoSignalOutput, undefined]); } catch (error) { reject(error); }
  });
}
function runBotGuard(challengeData) {
  var interpreter = challengeData.interpreterJavascript.privateDoNotAccessOrElseSafeScriptWrappedValue;
  if (!interpreter) throw new Error("BotGuard interpreter is unavailable");
  new Function(interpreter)();
  var webPoSignalOutput = [];
  return loadBotGuard({ globalName: challengeData.globalName, program: challengeData.program })
    .then(function(vmFunctions) { return snapshot(vmFunctions, webPoSignalOutput); })
    .then(function(response) { return { webPoSignalOutput: webPoSignalOutput, botguardResponse: response }; });
}
async function createPoTokenMinter(webPoSignalOutput, integrityToken) {
  var getMinter = webPoSignalOutput[0];
  if (typeof getMinter !== "function") throw new Error("BotGuard minter factory is unavailable");
  poTokenMinter = await getMinter(integrityToken);
  if (typeof poTokenMinter !== "function") throw new Error("BotGuard minter is unavailable");
}
async function obtainPoToken(identifier) {
  if (!poTokenMinter) throw new Error("BotGuard minter has not been initialized");
  var result = await poTokenMinter(identifier);
  if (!(result instanceof Uint8Array)) throw new Error("BotGuard returned an invalid token");
  return result;
}
"#;

/// Host JavaScript runtime interface for executing YouTube's WebPO BotGuard interpreter.
pub trait BotGuardJsRuntime: Send + Sync {
    fn is_available(&self) -> bool;
    fn evaluate(&self, script: &str) -> Result<String>;
    fn reset(&self);
}

#[derive(Debug, Deserialize)]
struct JsResult {
    state: String,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Clone)]
struct CachedMinterState {
    visitor_data: String,
    cookie_hash: String,
    expires_at: Instant,
}

#[derive(Clone)]
struct CachedToken {
    token: String,
    expires_at: Instant,
}

pub trait PoTokenProvider: Send + Sync {
    fn is_available(&self) -> bool {
        false
    }

    fn mint_token(&self, identifier: &str, client: &YouTubeClient) -> Option<String>;

    fn mint_pair(
        &self,
        video_id: &str,
        visitor_data: Option<&str>,
        _cookie: Option<&str>,
        client: &YouTubeClient,
    ) -> (Option<String>, Option<String>) {
        let player_id = visitor_data.filter(|s| !s.is_empty()).unwrap_or(video_id);
        let player_tok = self.mint_token(player_id, client);
        let stream_tok = if player_id == video_id {
            player_tok.clone()
        } else {
            self.mint_token(video_id, client)
        };
        (player_tok, stream_tok)
    }
}

pub struct NoopPoTokenProvider;

impl PoTokenProvider for NoopPoTokenProvider {
    fn mint_token(&self, _identifier: &str, _client: &YouTubeClient) -> Option<String> {
        None
    }
}

/// Real Windows/Desktop BotGuard WebPO minter matching `PageBoundPoTokenMinter.kt`.
pub struct PageBoundPoTokenProvider {
    http: Client,
    runtime: Arc<dyn BotGuardJsRuntime>,
    state: Mutex<MinterCache>,
}

#[derive(Default)]
struct MinterCache {
    active_minter: Option<CachedMinterState>,
    tokens: HashMap<String, CachedToken>,
    cooldown_until: Option<Instant>,
}

impl PageBoundPoTokenProvider {
    pub fn new(runtime: Arc<dyn BotGuardJsRuntime>) -> Result<Self> {
        let http = Client::builder()
            .http1_only()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self {
            http,
            runtime,
            state: Mutex::new(MinterCache::default()),
        })
    }

    fn ensure_minter(
        &self,
        video_id: &str,
        visitor_data: &str,
        cookie: Option<&str>,
    ) -> Result<()> {
        let cookie_str = cookie.unwrap_or("");
        {
            let guard = self.state.lock().expect("potoken cache");
            if let Some(until) = guard.cooldown_until
                && Instant::now() < until
            {
                return Err(InnerTubeError::Sabr("BotGuard minting in cooldown".into()));
            }
            if let Some(ref m) = guard.active_minter
                && m.visitor_data == visitor_data
                && m.cookie_hash == cookie_str
                && Instant::now() < m.expires_at
            {
                return Ok(());
            }
        }

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| InnerTubeError::Sabr(e.to_string()))?;
        let res = rt.block_on(self.create_minter_async(video_id, visitor_data, cookie));
        match res {
            Ok(expires_at) => {
                let mut guard = self.state.lock().expect("potoken cache");
                guard.active_minter = Some(CachedMinterState {
                    visitor_data: visitor_data.to_string(),
                    cookie_hash: cookie_str.to_string(),
                    expires_at,
                });
                guard.tokens.clear();
                guard.cooldown_until = None;
                Ok(())
            }
            Err(e) => {
                tracing::warn!("PageBoundPoTokenProvider init failed: {e}");
                self.runtime.reset();
                let mut guard = self.state.lock().expect("potoken cache");
                guard.active_minter = None;
                guard.cooldown_until = Some(Instant::now() + Duration::from_secs(60));
                Err(e)
            }
        }
    }

    async fn create_minter_async(
        &self,
        video_id: &str,
        visitor_data: &str,
        cookie: Option<&str>,
    ) -> Result<Instant> {
        let cookie_header = match cookie.filter(|c| !c.trim().is_empty()) {
            Some(c) => format!("{c}; {CONSENT_COOKIE}"),
            None => CONSENT_COOKIE.to_string(),
        };
        let watch_url = format!("https://www.youtube.com/watch?v={video_id}&app=desktop");
        let resp = self
            .http
            .get(&watch_url)
            .header("User-Agent", PAGE_BOUND_USER_AGENT)
            .header("Accept", "text/html")
            .header("X-Goog-Visitor-Id", visitor_data)
            .header("Cookie", &cookie_header)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(InnerTubeError::Sabr(format!(
                "BotGuard watch page HTTP {}",
                resp.status()
            )));
        }
        let html = resp.text().await?;
        if html.len() > WEB_PAGE_LIMIT {
            return Err(InnerTubeError::ResponseTooLarge {
                limit: WEB_PAGE_LIMIT,
            });
        }

        let (challenge, event_id) = extract_webpage_attestation_context(&html)?;
        let interpreter_url = parse_attestation_interpreter_url(&challenge)?;
        let interp_resp = self
            .http
            .get(&interpreter_url)
            .header("User-Agent", PAGE_BOUND_USER_AGENT)
            .send()
            .await?;
        if !interp_resp.status().is_success() {
            return Err(InnerTubeError::Sabr(format!(
                "BotGuard interpreter HTTP {}",
                interp_resp.status()
            )));
        }
        let interpreter_js = interp_resp.text().await?;
        if interpreter_js.len() > INTERPRETER_LIMIT {
            return Err(InnerTubeError::ResponseTooLarge {
                limit: INTERPRETER_LIMIT,
            });
        }

        let challenge_data = build_attestation_challenge_data(&challenge, &interpreter_js)?;
        let event_json = serde_json::to_string(&event_id)?;
        let run_script = format!(
            "globalThis.__metrolistPoSnapshot = {{ state: \"running\" }};\n\
             globalThis.yt = {{ config_: {{ EVENT_ID: {event_json} }} }};\n\
             globalThis.window.yt = globalThis.yt;\n\
             runBotGuard({challenge_data}).then(function(result) {{\n\
               globalThis.__metrolistWebPoSignalOutput = result.webPoSignalOutput;\n\
               globalThis.__metrolistPoSnapshot = {{ state: \"ready\", value: result.botguardResponse }};\n\
             }}).catch(function(error) {{\n\
               globalThis.__metrolistPoSnapshot = {{ state: \"error\", value: String(error) }};\n\
             }});\n\
             \"started\";"
        );
        self.runtime.evaluate(&run_script)?;
        let botguard_response = self.await_js_result("__metrolistPoSnapshot")?;

        let gen_body = serde_json::to_string(&json!([BOTGUARD_REQUEST_KEY, botguard_response]))?;
        let gen_resp = self
            .http
            .post("https://www.youtube.com/api/jnn/v1/GenerateIT")
            .header("Content-Type", "application/json+protobuf")
            .header("Accept", "application/json")
            .header("User-Agent", PAGE_BOUND_USER_AGENT)
            .header("x-goog-api-key", BOTGUARD_GOOGLE_API_KEY)
            .header("x-user-agent", "grpc-web-javascript/0.1")
            .body(gen_body)
            .send()
            .await?;
        if !gen_resp.status().is_success() {
            return Err(InnerTubeError::Sabr(format!(
                "BotGuard GenerateIT HTTP {}",
                gen_resp.status()
            )));
        }
        let gen_text = gen_resp.text().await?;
        if gen_text.len() > INTEGRITY_LIMIT {
            return Err(InnerTubeError::ResponseTooLarge {
                limit: INTEGRITY_LIMIT,
            });
        }
        let (integrity_js, lifetime_secs) = parse_integrity_token_data(&gen_text)?;
        let create_script = format!(
            "globalThis.__metrolistPoMinter = {{ state: \"running\" }};\n\
             createPoTokenMinter(globalThis.__metrolistWebPoSignalOutput, {integrity_js}).then(function() {{\n\
               globalThis.__metrolistPoMinter = {{ state: \"ready\", value: \"ready\" }};\n\
             }}).catch(function(error) {{\n\
               globalThis.__metrolistPoMinter = {{ state: \"error\", value: String(error) }};\n\
             }});\n\
             \"started\";"
        );
        self.runtime.evaluate(&create_script)?;
        self.await_js_result("__metrolistPoMinter")?;

        let valid_secs = lifetime_secs
            .saturating_sub(MINTER_EXPIRY_MARGIN_SECS)
            .max(60);
        Ok(Instant::now() + Duration::from_secs(valid_secs))
    }

    fn await_js_result(&self, global_name: &str) -> Result<String> {
        let deadline = Instant::now() + Duration::from_millis(JS_POLL_TIMEOUT_MS);
        let probe = format!("JSON.stringify(globalThis.{global_name} || null)");
        while Instant::now() < deadline {
            if let Ok(raw) = self.runtime.evaluate(&probe) {
                let clean = raw.trim();
                let parsed = serde_json::from_str::<JsResult>(clean).or_else(|_| {
                    serde_json::from_str::<String>(clean)
                        .ok()
                        .and_then(|s| serde_json::from_str::<JsResult>(&s).ok())
                        .ok_or_else(|| InnerTubeError::Sabr("bad js json".into()))
                });
                if let Ok(res) = parsed {
                    match res.state.as_str() {
                        "ready" => return Ok(res.value.unwrap_or_default()),
                        "error" => {
                            return Err(InnerTubeError::Sabr(
                                res.value.unwrap_or_else(|| "BotGuard JS failed".into()),
                            ));
                        }
                        _ => {}
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(JS_POLL_INTERVAL_MS));
        }
        Err(InnerTubeError::Sabr(format!(
            "BotGuard JS timed out waiting for {global_name}"
        )))
    }

    fn generate_for_identifier(&self, identifier: &str) -> Result<String> {
        if identifier.len() > IDENTIFIER_LIMIT {
            return Err(InnerTubeError::Sabr("identifier exceeds limit".into()));
        }
        {
            let guard = self.state.lock().expect("potoken cache");
            if let Some(entry) = guard.tokens.get(identifier)
                && Instant::now() < entry.expires_at
            {
                return Ok(entry.token.clone());
            }
        }
        let u8_expr = bytes_to_uint8array(identifier.as_bytes());
        let script = format!(
            "(function() {{\n\
               const result = {{ state: \"running\" }};\n\
               globalThis.__metrolistPoToken = result;\n\
               obtainPoToken({u8_expr}).then(function(token) {{\n\
                 result.value = Array.from(token).join(\",\");\n\
                 result.state = \"ready\";\n\
               }}).catch(function(error) {{\n\
                 result.value = String(error);\n\
                 result.state = \"error\";\n\
               }});\n\
             }})();\n\
             \"started\";"
        );
        self.runtime.evaluate(&script)?;
        let raw_bytes = self.await_js_result("__metrolistPoToken")?;
        let token = u8_list_to_base64(&raw_bytes)?;
        let mut guard = self.state.lock().expect("potoken cache");
        guard.tokens.insert(
            identifier.to_string(),
            CachedToken {
                token: token.clone(),
                expires_at: Instant::now() + Duration::from_secs(TOKEN_CACHE_TTL_SECS),
            },
        );
        Ok(token)
    }
}

impl PoTokenProvider for PageBoundPoTokenProvider {
    fn is_available(&self) -> bool {
        self.runtime.is_available()
    }

    fn mint_token(&self, identifier: &str, client: &YouTubeClient) -> Option<String> {
        if !self.runtime.is_available() {
            return None;
        }
        let _ = client;
        self.generate_for_identifier(identifier).ok()
    }

    fn mint_pair(
        &self,
        video_id: &str,
        visitor_data: Option<&str>,
        cookie: Option<&str>,
        _client: &YouTubeClient,
    ) -> (Option<String>, Option<String>) {
        if !self.runtime.is_available() {
            return (None, None);
        }
        let Some(visitor) = visitor_data.filter(|v| !v.is_empty()) else {
            return (None, None);
        };
        if self.ensure_minter(video_id, visitor, cookie).is_err() {
            return (None, None);
        }
        let player_tok = self.generate_for_identifier(visitor).ok();
        let stream_tok = self.generate_for_identifier(video_id).ok();
        (player_tok, stream_tok)
    }
}

pub fn decode_po_token_bytes(token: &str) -> Option<Vec<u8>> {
    let norm = token.trim().replace('-', "+").replace('_', "/");
    let clean = norm.trim_end_matches('=');
    let url_safe = clean.replace('+', "-").replace('/', "_");
    URL_SAFE_NO_PAD
        .decode(url_safe)
        .ok()
        .filter(|b| !b.is_empty() && b.len() <= 16 * 1024)
}

fn bytes_to_uint8array(bytes: &[u8]) -> String {
    let joined: Vec<String> = bytes.iter().map(|b| b.to_string()).collect();
    format!("new Uint8Array([{}])", joined.join(","))
}

fn u8_list_to_base64(csv: &str) -> Result<String> {
    let mut bytes = Vec::new();
    for part in csv.split(',').filter(|s| !s.is_empty()) {
        let val = part
            .trim()
            .parse::<u8>()
            .map_err(|_| InnerTubeError::Sabr("Invalid BotGuard token byte".into()))?;
        bytes.push(val);
    }
    if bytes.is_empty() {
        return Err(InnerTubeError::Sabr("Empty BotGuard token bytes".into()));
    }
    Ok(URL_SAFE_NO_PAD.encode(&bytes))
}

fn parse_integrity_token_data(raw: &str) -> Result<(String, u64)> {
    let val: Value = serde_json::from_str(raw)?;
    let arr = val
        .as_array()
        .filter(|a| (2..=3).contains(&a.len()))
        .ok_or_else(|| InnerTubeError::Sabr("Invalid BotGuard integrity JSON".into()))?;
    let b64 = arr[0]
        .as_str()
        .ok_or_else(|| InnerTubeError::Sabr("Missing integrity token string".into()))?;
    let lifetime = arr[1].as_u64().unwrap_or(3600);
    let normalized = b64.replace('+', "-").replace('/', "_").replace('.', "");
    let clean = normalized.trim_end_matches('=');
    let bytes = URL_SAFE_NO_PAD
        .decode(clean)
        .map_err(|_| InnerTubeError::Sabr("Invalid BotGuard base64 integrity token".into()))?;
    Ok((bytes_to_uint8array(&bytes), lifetime))
}

pub fn extract_webpage_attestation_context(html: &str) -> Result<(String, String)> {
    let challenge = extract_yt_at_n(html)
        .or_else(|| extract_yt_at_r(html))
        .and_then(|raw| validate_challenge(&raw))
        .ok_or_else(|| InnerTubeError::Sabr("No BotGuard challenge found on watch page".into()))?;
    let event_id = extract_yt_config_event_id(html)
        .ok_or_else(|| InnerTubeError::Sabr("No EVENT_ID found on watch page".into()))?;
    Ok((challenge, event_id))
}

fn validate_challenge(raw: &str) -> Option<String> {
    let root: Value = serde_json::from_str(raw).ok()?;
    let challenge = root.get("bgChallenge")?.clone();
    serde_json::to_string(&json!({ "bgChallenge": challenge })).ok()
}

fn extract_yt_config_event_id(html: &str) -> Option<String> {
    let re = Regex::new(r"ytcfg\s*\.\s*set").ok()?;
    for m in re.find_iter(html) {
        let after = &html[m.end()..];
        let open = after.find('(')?;
        if let Some((obj_str, _)) = extract_js_object(&after[open + 1..])
            && let Ok(val) = serde_json::from_str::<Value>(obj_str)
            && let Some(id) = val.get("EVENT_ID").and_then(Value::as_str)
            && !id.is_empty()
            && id.len() <= IDENTIFIER_LIMIT
        {
            return Some(id.to_string());
        }
    }
    None
}

fn extract_yt_at_n(html: &str) -> Option<String> {
    let re = Regex::new(r"window\s*\.\s*ytAtN").ok()?;
    let key_re = Regex::new(r#"(?:["']R["']|\bR)\s*:"#).ok()?;
    for m in re.find_iter(html) {
        let after = &html[m.end()..];
        let Some(open) = after.find('(') else {
            continue;
        };
        let args = &after[open + 1..];
        let Some(brace_pos) = find_first_unquoted_brace(args) else {
            continue;
        };
        if let Some((wrapper, _)) = extract_js_object(&args[brace_pos..])
            && let Some(km) = key_re.find(wrapper)
        {
            let rest = wrapper[km.end()..].trim_start();
            if rest.starts_with('{') {
                if let Some((obj, _)) = extract_js_object(rest)
                    && let Some(v) = validate_challenge(obj)
                {
                    return Some(v);
                }
            } else if (rest.starts_with('"') || rest.starts_with('\''))
                && let Some(s) = decode_js_string(rest)
                && let Some(v) = validate_challenge(&s)
            {
                return Some(v);
            }
        }
    }
    None
}

fn extract_yt_at_r(html: &str) -> Option<String> {
    let re = Regex::new(r"window\s*\.\s*ytAtR").ok()?;
    for m in re.find_iter(html) {
        let after = &html[m.end()..];
        let Some(eq) = after.find('=') else {
            continue;
        };
        let rest = after[eq + 1..].trim_start();
        if let Some(s) = decode_js_string(rest) {
            return Some(s);
        }
    }
    None
}

fn find_first_unquoted_brace(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
        } else {
            match b {
                b'\'' | b'"' => quote = Some(b),
                b'{' => return Some(i),
                b')' => return None,
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn extract_js_object(src: &str) -> Option<(&str, usize)> {
    let trimmed_offset = src.len() - src.trim_start().len();
    let bytes = src.as_bytes();
    let mut i = trimmed_offset;
    if i >= bytes.len() || bytes[i] != b'{' {
        return None;
    }
    let start = i;
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&src[start..i], i));
                }
            }
            _ => {}
        }
    }
    None
}

fn decode_js_string(src: &str) -> Option<String> {
    let mut chars = src.chars();
    let quote = chars.next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == quote {
            return Some(out);
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '\'' => out.push('\''),
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            '/' => out.push('/'),
            'b' => out.push('\u{0008}'),
            'f' => out.push('\u{000C}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'u' => {
                let hex: String = chars.by_ref().take(4).collect();
                let cp = u32::from_str_radix(&hex, 16).ok()?;
                out.push(char::from_u32(cp)?);
            }
            'x' => {
                let hex: String = chars.by_ref().take(2).collect();
                let cp = u32::from_str_radix(&hex, 16).ok()?;
                out.push(char::from_u32(cp)?);
            }
            '\n' => {}
            other => out.push(other),
        }
    }
    None
}

fn parse_attestation_interpreter_url(raw_challenge: &str) -> Result<String> {
    let root: Value = serde_json::from_str(raw_challenge)?;
    let raw_url = root
        .pointer(
            "/bgChallenge/interpreterUrl/privateDoNotAccessOrElseTrustedResourceUrlWrappedValue",
        )
        .and_then(Value::as_str)
        .ok_or_else(|| {
            InnerTubeError::Sabr("Attestation challenge missing interpreterUrl".into())
        })?;
    let normalized = if raw_url.starts_with("//") {
        format!("https:{raw_url}")
    } else {
        raw_url.to_string()
    };
    let parsed = reqwest::Url::parse(&normalized)
        .map_err(|_| InnerTubeError::Sabr("Invalid BotGuard interpreter URL".into()))?;
    let host = parsed.host_str().unwrap_or("");
    let path = parsed.path();
    let trusted_host = host == "www.google.com" || host == "www.gstatic.com";
    let path_re = Regex::new(r"^/js/th/[A-Za-z0-9_-]{20,256}\.js$").unwrap();
    let trusted_path =
        path == "/botguard.js" || (host == "www.google.com" && path_re.is_match(path));
    if parsed.scheme() != "https" || !trusted_host || !trusted_path {
        return Err(InnerTubeError::Sabr(
            "Untrusted BotGuard interpreter URL".into(),
        ));
    }
    Ok(parsed.to_string())
}

fn build_attestation_challenge_data(raw_challenge: &str, interpreter_js: &str) -> Result<String> {
    let root: Value = serde_json::from_str(raw_challenge)?;
    let challenge = root
        .get("bgChallenge")
        .and_then(Value::as_object)
        .ok_or_else(|| InnerTubeError::Sabr("Missing bgChallenge".into()))?;
    let interpreter_url = parse_attestation_interpreter_url(raw_challenge)?;
    let mut map = Map::new();
    map.insert(
        "interpreterJavascript".into(),
        json!({
            "privateDoNotAccessOrElseSafeScriptWrappedValue": interpreter_js,
            "privateDoNotAccessOrElseTrustedResourceUrlWrappedValue": interpreter_url,
        }),
    );
    map.insert(
        "interpreterHash".into(),
        challenge
            .get("interpreterHash")
            .cloned()
            .ok_or_else(|| InnerTubeError::Sabr("Challenge missing interpreterHash".into()))?,
    );
    map.insert(
        "program".into(),
        challenge
            .get("program")
            .cloned()
            .ok_or_else(|| InnerTubeError::Sabr("Challenge missing program".into()))?,
    );
    map.insert(
        "globalName".into(),
        challenge
            .get("globalName")
            .cloned()
            .ok_or_else(|| InnerTubeError::Sabr("Challenge missing globalName".into()))?,
    );
    Ok(serde_json::to_string(&Value::Object(map))?)
}
