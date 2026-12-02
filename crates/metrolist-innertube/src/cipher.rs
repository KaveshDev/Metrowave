use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use boa_engine::{Context as JsContext, Source};
use regex::Regex;
use reqwest::Client;

use crate::client::read_bounded_bytes;
use crate::error::{InnerTubeError, Result};
use crate::models::Format;

const MAX_PLAYER_SCRIPT_BYTES: usize = 8 * 1024 * 1024;
const COMPILE_FAILURE_COOLDOWN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
struct CachedPlayerProgram {
    _player_url: String,
    js_code: String,
    signature_timestamp: Option<i64>,
    sig_fn_name: Option<String>,
    n_fn_name: Option<String>,
}

/// Pure-Rust `boa_engine` solver for YouTube `sts`, signature cipher (`s`), and `n` throttle transform.
pub struct YouTubeCipherService {
    http: Client,
    programs: Arc<Mutex<HashMap<String, CachedPlayerProgram>>>,
    failed_urls: Arc<Mutex<HashMap<String, Instant>>>,
}

impl YouTubeCipherService {
    pub fn new(http: Client) -> Self {
        Self {
            http,
            programs: Arc::new(Mutex::new(HashMap::new())),
            failed_urls: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn extract_signature_timestamp(&self, player_url: &str) -> Result<Option<i64>> {
        let prog = self.load_program(player_url).await?;
        Ok(prog.signature_timestamp)
    }

    /// Processes adaptive & progressive formats in-place, solving `signatureCipher` and `n` parameters.
    pub async fn process_formats(
        &self,
        player_url: Option<&str>,
        formats: Vec<Format>,
    ) -> Result<Vec<Format>> {
        let needs_work = formats.iter().any(|f| {
            f.signature_cipher.as_deref().is_some_and(|s| !s.is_empty())
                || f.cipher.as_deref().is_some_and(|s| !s.is_empty())
                || f.url.as_deref().is_some_and(|u| find_n_param(u).is_some())
        });
        if !needs_work {
            return Ok(formats);
        }
        let Some(p_url) = player_url else {
            return Ok(formats);
        };

        let prog = self.load_program(p_url).await?;
        let mut sig_cache: HashMap<String, Option<String>> = HashMap::new();
        let mut n_cache: HashMap<String, Option<String>> = HashMap::new();

        let mut out = Vec::with_capacity(formats.len());
        for mut fmt in formats {
            let cipher_raw = fmt
                .signature_cipher
                .take()
                .or_else(|| fmt.cipher.take())
                .filter(|s| !s.is_empty());

            if let Some(cipher) = cipher_raw {
                let params = parse_query_params(&cipher);
                let Some(url) = params
                    .get("url")
                    .filter(|u| is_approved_media_url(u))
                    .cloned()
                else {
                    fmt.url = None;
                    out.push(fmt);
                    continue;
                };
                let Some(sig) = params.get("s").cloned() else {
                    fmt.url = None;
                    out.push(fmt);
                    continue;
                };
                let sp = params.get("sp").map(String::as_str).unwrap_or("signature");

                let decoded = if let Some(cached) = sig_cache.get(&sig) {
                    cached.clone()
                } else {
                    let solved = prog.sig_fn_name.as_deref().and_then(|fn_name| {
                        eval_unary_string_fn(&prog.js_code, fn_name, &sig).ok()
                    });
                    sig_cache.insert(sig, solved.clone());
                    solved
                };

                if let Some(solved_sig) = decoded {
                    fmt.url = Some(append_query_param(&url, sp, &solved_sig));
                } else {
                    fmt.url = None;
                    out.push(fmt);
                    continue;
                }
            }

            if let Some(url) = fmt.url.clone()
                && is_approved_media_url(&url)
                && let Some((range_start, range_end, challenge)) = find_n_param(&url)
            {
                let solved_n = if let Some(cached) = n_cache.get(&challenge) {
                    cached.clone()
                } else {
                    let solved = prog.n_fn_name.as_deref().and_then(|fn_name| {
                        eval_unary_string_fn(&prog.js_code, fn_name, &challenge).ok()
                    });
                    n_cache.insert(challenge, solved.clone());
                    solved
                };
                if let Some(n_val) = solved_n {
                    fmt.url = Some(replace_query_range(&url, range_start, range_end, &n_val));
                }
            }

            out.push(fmt);
        }

        Ok(out)
    }

    async fn load_program(&self, raw_player_url: &str) -> Result<CachedPlayerProgram> {
        let canonical = canonical_player_url(raw_player_url)?;
        if let Some(hit) = self
            .programs
            .lock()
            .expect("prog lock")
            .get(&canonical)
            .cloned()
        {
            return Ok(hit);
        }
        if let Some(failed_at) = self
            .failed_urls
            .lock()
            .expect("fail lock")
            .get(&canonical)
            .copied()
            && failed_at.elapsed() < COMPILE_FAILURE_COOLDOWN
        {
            return Err(InnerTubeError::Cipher(format!(
                "Player script {canonical} is in cooldown after recent parse failure"
            )));
        }

        let resp = self.http.get(&canonical).send().await?;
        if !resp.status().is_success() {
            self.failed_urls
                .lock()
                .expect("fail lock")
                .insert(canonical.clone(), Instant::now());
            return Err(InnerTubeError::Cipher(format!(
                "Player script HTTP {} from {canonical}",
                resp.status()
            )));
        }
        let bytes = read_bounded_bytes(resp, MAX_PLAYER_SCRIPT_BYTES).await?;
        let js_code = String::from_utf8_lossy(&bytes).into_owned();
        let signature_timestamp = extract_sts(&js_code);
        let sig_fn_name = find_signature_fn_name(&js_code);
        let n_fn_name = find_n_fn_name(&js_code);

        let prog = CachedPlayerProgram {
            _player_url: canonical.clone(),
            js_code,
            signature_timestamp,
            sig_fn_name,
            n_fn_name,
        };
        let mut map = self.programs.lock().expect("prog lock");
        if map.len() >= 4
            && let Some(first_key) = map.keys().next().cloned()
        {
            map.remove(&first_key);
        }
        map.insert(canonical, prog.clone());
        Ok(prog)
    }
}

pub fn canonical_player_url(url: &str) -> Result<String> {
    let trimmed = url.trim();
    let full = if trimmed.starts_with('/') {
        format!("https://www.youtube.com{trimmed}")
    } else {
        trimmed.to_string()
    };
    if !full.starts_with("https://www.youtube.com/s/player/") {
        return Err(InnerTubeError::Cipher(format!(
            "Untrusted player URL rejected: {full}"
        )));
    }
    Ok(full)
}

pub fn is_approved_media_url(url: &str) -> bool {
    url.starts_with("https://") && url.contains("googlevideo.com/")
}

pub fn extract_sts(js: &str) -> Option<i64> {
    let re = Regex::new(r"(?:signatureTimestamp|sts)\s*:\s*(\d{5,6})").unwrap();
    re.captures(js)?.get(1)?.as_str().parse().ok()
}

fn find_signature_fn_name(js: &str) -> Option<String> {
    let patterns = [
        r#"\b([a-zA-Z0-9_$]+)\s*=\s*function\(a\)\s*\{\s*a\s*=\s*a\.split\(["']{2}\)"#,
        r#"\.set\(["']signature["'],[^)]*?\b([a-zA-Z0-9_$]+)\("#,
    ];
    for p in patterns {
        let re = Regex::new(p).unwrap();
        if let Some(cap) = re.captures(js)
            && let Some(name) = cap.get(1)
        {
            return Some(name.as_str().to_string());
        }
    }
    None
}

fn find_n_fn_name(js: &str) -> Option<String> {
    let patterns = [
        r#"\.get\(["']n["']\)\)&&\([a-zA-Z0-9_$]+=([a-zA-Z0-9_$]+)(?:\[\d+\])?\("#,
        r#"\b([a-zA-Z0-9_$]+)\s*=\s*function\([a-zA-Z]\)\s*\{\s*var\s+[a-zA-Z]=\s*[a-zA-Z]\.split\(["']{2}\)"#,
    ];
    for p in patterns {
        let re = Regex::new(p).unwrap();
        if let Some(cap) = re.captures(js)
            && let Some(name) = cap.get(1)
        {
            return Some(name.as_str().to_string());
        }
    }
    None
}

/// Evaluates an extracted single-argument string helper inside an isolated `boa_engine` VM.
pub fn eval_unary_string_fn(js_program: &str, fn_name: &str, arg: &str) -> Result<String> {
    let mut ctx = JsContext::default();
    let wrapped = format!(
        "var window = {{}}; var self = window; var document = {{}}; var location = {{ href: 'https://www.youtube.com/', hostname: 'www.youtube.com' }};\n\
         {js_program}\n\
         {fn_name}({});",
        serde_json::to_string(arg).map_err(|e| InnerTubeError::Cipher(e.to_string()))?
    );
    let val = ctx
        .eval(Source::from_bytes(wrapped.as_bytes()))
        .map_err(|e| InnerTubeError::Cipher(format!("Boa eval failed: {e}")))?;
    let s = val
        .to_string(&mut ctx)
        .map_err(|e| InnerTubeError::Cipher(format!("Boa result convert failed: {e}")))?;
    Ok(s.to_std_string_escaped())
}

fn parse_query_params(raw: &str) -> HashMap<String, String> {
    raw.split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            let dk = urlencoding::decode(k).ok()?.into_owned();
            let dv = urlencoding::decode(&v.replace('+', " ")).ok()?.into_owned();
            Some((dk, dv))
        })
        .collect()
}

fn find_n_param(url: &str) -> Option<(usize, usize, String)> {
    let re = Regex::new(r"[&?](?:n|%6[eE])=([^&#]+)").unwrap();
    let m = re.captures(url)?.get(1)?;
    let decoded = urlencoding::decode(m.as_str()).ok()?.into_owned();
    Some((m.start(), m.end(), decoded))
}

fn append_query_param(url: &str, key: &str, val: &str) -> String {
    let sep = if url.contains('?') { '&' } else { '?' };
    format!(
        "{url}{sep}{}={}",
        urlencoding::encode(key),
        urlencoding::encode(val)
    )
}

fn replace_query_range(url: &str, start: usize, end: usize, val: &str) -> String {
    format!(
        "{}{}{}",
        &url[..start],
        urlencoding::encode(val),
        &url[end..]
    )
}
