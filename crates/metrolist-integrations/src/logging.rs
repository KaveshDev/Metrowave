use crate::error::{IntegrationsError, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::Ipv6Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/KaveshDev/Metrowave/releases/latest";

const MAX_STACK_TRACE_CHARS: usize = 256 * 1024;
const MAX_CRASH_REPORTS: usize = 50;
const R8_MAP_ID_PREFIX: &str = "r8-map-id-";

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn random_u64() -> u64 {
    let mut buf = [0u8; 8];
    let _ = getrandom::fill(&mut buf);
    u64::from_ne_bytes(buf)
}

/// Redacts sensitive URLs, headers, IP addresses, and long tokens from diagnostics.
pub fn redact_diagnostic_text(text: &str) -> String {
    static COOKIE_RE: OnceLock<Regex> = OnceLock::new();
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    static AUTH_RE: OnceLock<Regex> = OnceLock::new();
    static SECRET_RE: OnceLock<Regex> = OnceLock::new();
    static OPAQUE_TOKEN_RE: OnceLock<Regex> = OnceLock::new();
    static IPV4_RE: OnceLock<Regex> = OnceLock::new();

    let cookie_re = COOKIE_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)\b(cookie|set-cookie)\b["']?\s*[:=]\s*(?:"(?:\\.|[^"\\\r\n])*"|'(?:\\.|[^'\\\r\n])*'|[^\r\n]+)"#,
        )
        .expect("cookie regex")
    });
    let url_re = URL_RE
        .get_or_init(|| Regex::new(r#"(?i)\b(?:https?|wss?)://[^\s"'<>]+"#).expect("url regex"));
    let auth_re = AUTH_RE.get_or_init(|| {
        Regex::new(r#"(?i)\b(Bearer|Basic|SAPISIDHASH|SAPISID1PHASH|SAPISID3PHASH)\s+[^\s,;\"']+"#)
            .expect("auth regex")
    });
    let secret_re = SECRET_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)\b(auth[_-]?token|auth|access[_-]?token|refresh[_-]?token|id[_-]?token|po[_-]?token|token|cookie|set-cookie|authorization|password|secret|api[_-]?key|key|session|sapisid|sid|signature|sig)\b["']?\s*[:=]\s*["']?[^\s,;\"']+"#,
        )
        .expect("secret regex")
    });
    let opaque_re = OPAQUE_TOKEN_RE
        .get_or_init(|| Regex::new(r"[A-Za-z0-9_\-+/=%]{40,}").expect("opaque regex"));
    let ipv4_re = IPV4_RE.get_or_init(|| {
        Regex::new(r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b")
            .expect("ipv4 regex")
    });

    let step1 = cookie_re.replace_all(text, "$1=<redacted>");
    let step2 = url_re.replace_all(&step1, |caps: &regex::Captures<'_>| {
        redact_diagnostic_url(&caps[0])
    });
    let step3 = auth_re.replace_all(&step2, "$1 <redacted>");
    let step4 = secret_re.replace_all(&step3, "$1=<redacted>");
    let step5 = opaque_re.replace_all(&step4, |caps: &regex::Captures<'_>| {
        let m = &caps[0];
        if m.starts_with(R8_MAP_ID_PREFIX) {
            m.to_string()
        } else {
            "<redacted>".to_string()
        }
    });
    let step6 = redact_ipv6_addresses(&step5);
    ipv4_re.replace_all(&step6, "<redacted-ip>").into_owned()
}

pub fn redact_diagnostic_url(url: &str) -> String {
    static URL_PARTS_RE: OnceLock<Regex> = OnceLock::new();
    static OPAQUE_SEG_RE: OnceLock<Regex> = OnceLock::new();
    static IPV4_RE: OnceLock<Regex> = OnceLock::new();

    let parts_re = URL_PARTS_RE.get_or_init(|| {
        Regex::new(r"(?i)^(https?|wss?)://(?:[^@/?#]*@)?([^/?#]+)([^?#]*)(\?[^#]*)?(?:#.*)?$")
            .expect("url parts regex")
    });
    let seg_re = OPAQUE_SEG_RE
        .get_or_init(|| Regex::new(r"^[A-Za-z0-9_\-+=%.]{24,}$").expect("opaque seg regex"));
    let ipv4_re = IPV4_RE.get_or_init(|| {
        Regex::new(r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b")
            .expect("ipv4 regex")
    });

    let Some(caps) = parts_re.captures(url) else {
        return "<redacted-url>".to_string();
    };
    let scheme = caps.get(1).map(|m| m.as_str()).unwrap_or("https");
    let host = caps.get(2).map(|m| m.as_str()).unwrap_or("");
    let path = caps.get(3).map(|m| m.as_str()).unwrap_or("");
    let query = caps.get(4).map(|m| m.as_str()).unwrap_or("");

    let safe_path = path
        .split('/')
        .map(|seg| {
            if seg_re.is_match(seg) {
                "<redacted>"
            } else {
                seg
            }
        })
        .collect::<Vec<_>>()
        .join("/");
    let host_no_v6 = redact_ipv6_addresses(host);
    let safe_host = ipv4_re.replace_all(&host_no_v6, "<redacted-ip>");
    let safe_query = if query.is_empty() { "" } else { "?<redacted>" };
    format!("{scheme}://{safe_host}{safe_path}{safe_query}")
}

fn is_ipv6_literal_char(b: u8) -> bool {
    b.is_ascii_hexdigit() || b == b':' || b == b'.'
}

fn is_ipv6_scope_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.'
}

fn is_ipv6_addr_candidate(s: &str) -> bool {
    let core = match s.find('%') {
        Some(idx) => {
            if idx + 1 >= s.len() || s[idx + 1..].contains('%') {
                return false;
            }
            &s[..idx]
        }
        None => s,
    };
    core.contains(':') && core.parse::<Ipv6Addr>().is_ok()
}

fn redact_ipv6_addresses(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i];
        let is_token_start = is_ipv6_literal_char(ch)
            && (i == 0
                || !(is_ipv6_literal_char(bytes[i - 1])
                    || is_ipv6_scope_char(bytes[i - 1])
                    || bytes[i - 1] == b'%'));
        if !is_token_start {
            let next = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            out.push_str(&text[i..i + next]);
            i += next;
            continue;
        }
        let mut end = i;
        while end < bytes.len() && is_ipv6_literal_char(bytes[end]) {
            end += 1;
        }
        if end < bytes.len() && bytes[end] == b'%' {
            end += 1;
            while end < bytes.len() && is_ipv6_scope_char(bytes[end]) {
                end += 1;
            }
        }
        let mut cand_end = end;
        while cand_end > i && bytes[cand_end - 1] == b'.' {
            cand_end -= 1;
        }
        if cand_end == end
            && cand_end > i
            && bytes[cand_end - 1] == b':'
            && is_ipv6_addr_candidate(&text[i..cand_end - 1])
        {
            cand_end -= 1;
        }
        if !is_ipv6_addr_candidate(&text[i..cand_end])
            && let Some(colon_rel) = text[i..cand_end].rfind(':')
        {
            let colon = i + colon_rel;
            if colon > i
                && bytes[colon + 1..cand_end]
                    .iter()
                    .all(|b| b.is_ascii_digit())
                && is_ipv6_addr_candidate(&text[i..colon])
            {
                cand_end = colon;
            }
        }
        if is_ipv6_addr_candidate(&text[i..cand_end]) {
            out.push_str("<redacted-ip>");
            i = cand_end;
        } else {
            let next = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            out.push_str(&text[i..i + next]);
            i += next;
        }
    }
    out
}

pub fn redact_crash_report(value: &str) -> String {
    static HEADER_RE: OnceLock<Regex> = OnceLock::new();
    let header_re = HEADER_RE.get_or_init(|| {
        Regex::new(r#"(?im)(\b(?:authorization|cookie|set-cookie|client-token|x-csrf-token)["']?\s*[:=]).*$"#)
            .expect("header regex")
    });
    let redacted_headers = header_re.replace_all(value, "$1 <redacted>");
    redact_diagnostic_text(&redacted_headers)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashReport {
    pub timestamp: i64,
    pub version: String,
    pub platform: String,
    pub stack_trace: String,
    pub id: String,
}

impl CrashReport {
    pub fn new(
        version: impl Into<String>,
        platform: impl Into<String>,
        stack_trace: impl Into<String>,
    ) -> Self {
        let timestamp = now_epoch_ms();
        let id = format!("{timestamp}-{}", random_u64());
        Self {
            timestamp,
            version: version.into(),
            platform: platform.into(),
            stack_trace: stack_trace.into(),
            id,
        }
        .redacted()
    }

    pub fn redacted(&self) -> Self {
        let trace = redact_crash_report(&self.stack_trace);
        let truncated_trace: String = trace.chars().take(MAX_STACK_TRACE_CHARS).collect();
        Self {
            timestamp: self.timestamp,
            version: redact_crash_report(&self.version),
            platform: redact_crash_report(&self.platform),
            stack_trace: truncated_trace,
            id: self.id.clone(),
        }
    }

    pub fn formatted_text(&self) -> String {
        format!(
            "{}\n{}\n{}\n\n{}",
            self.timestamp, self.version, self.platform, self.stack_trace
        )
    }
}

/// Atomic file-backed store for crash reports with redaction and pending recovery markers.
pub struct FileCrashStore {
    directory: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl FileCrashStore {
    pub fn new(directory: impl AsRef<Path>) -> Self {
        Self {
            directory: directory.as_ref().to_path_buf(),
            lock: Arc::new(Mutex::new(())),
        }
    }

    fn ensure_dir(&self) -> Result<()> {
        fs::create_dir_all(&self.directory)?;
        Ok(())
    }

    fn is_valid_id(id: &str) -> bool {
        let Some((ts, rnd)) = id.split_once('-') else {
            return false;
        };
        !ts.is_empty()
            && !rnd.is_empty()
            && ts.bytes().all(|b| b.is_ascii_digit())
            && rnd.bytes().all(|b| b.is_ascii_digit())
    }

    fn read_reports_locked(&self) -> Vec<CrashReport> {
        let Ok(entries) = fs::read_dir(&self.directory) else {
            return Vec::new();
        };
        let mut reports = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(text) = fs::read_to_string(&path)
                && let Ok(report) = serde_json::from_str::<CrashReport>(&text)
            {
                reports.push(report.redacted());
            }
        }
        reports.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.id.cmp(&a.id)));
        reports
    }

    pub fn save(&self, report: &CrashReport) -> Result<()> {
        if !Self::is_valid_id(&report.id) {
            return Err(IntegrationsError::Protocol(format!(
                "Invalid crash report id '{}'",
                report.id
            )));
        }
        let _guard = self.lock.lock().expect("crash store lock poisoned");
        self.ensure_dir()?;

        let sanitized = report.redacted();
        let bytes = serde_json::to_vec_pretty(&sanitized)?;
        let tmp_path = self.directory.join(format!("{}.tmp", sanitized.id));
        let dst_path = self.directory.join(format!("{}.json", sanitized.id));

        {
            let mut file = File::create(&tmp_path)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        fs::rename(&tmp_path, &dst_path)?;

        let all = self.read_reports_locked();
        for stale in all.into_iter().skip(MAX_CRASH_REPORTS) {
            let _ = fs::remove_file(self.directory.join(format!("{}.json", stale.id)));
        }

        let pending_tmp = self.directory.join("pending.tmp");
        let pending = self.directory.join("pending");
        {
            let mut f = File::create(&pending_tmp)?;
            f.write_all(sanitized.id.as_bytes())?;
            f.sync_all()?;
        }
        fs::rename(&pending_tmp, &pending)?;
        Ok(())
    }

    pub fn list(&self) -> Vec<CrashReport> {
        let _guard = self.lock.lock().expect("crash store lock poisoned");
        self.read_reports_locked()
    }

    pub fn pending_report_id(&self) -> Option<String> {
        let _guard = self.lock.lock().expect("crash store lock poisoned");
        let marker = self.directory.join("pending");
        let id = fs::read_to_string(marker).ok()?;
        let id = id.trim().to_string();
        if self.read_reports_locked().iter().any(|r| r.id == id) {
            Some(id)
        } else {
            None
        }
    }

    pub fn acknowledge(&self, id: &str) -> Result<()> {
        let _guard = self.lock.lock().expect("crash store lock poisoned");
        let marker = self.directory.join("pending");
        if marker.is_file()
            && let Ok(current) = fs::read_to_string(&marker)
            && current.trim() == id
        {
            fs::remove_file(&marker)?;
        }
        Ok(())
    }

    pub fn clear(&self) -> Result<()> {
        let _guard = self.lock.lock().expect("crash store lock poisoned");
        if !self.directory.is_dir() {
            return Ok(());
        }
        for entry in fs::read_dir(&self.directory)?.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext == "json" || ext == "tmp" || name == "pending" {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }
}

/// Sentinel file `session-running.txt` used to detect unclean previous shutdowns.
pub struct SessionSentinel {
    path: PathBuf,
}

impl SessionSentinel {
    pub fn new(logs_dir: impl AsRef<Path>) -> Self {
        Self {
            path: logs_dir.as_ref().join("session-running.txt"),
        }
    }

    pub fn mark_started(&self) -> Result<bool> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let was_unclean = self.path.exists();
        let mut f = File::create(&self.path)?;
        writeln!(
            f,
            "pid={} started_ms={}",
            std::process::id(),
            now_epoch_ms()
        )?;
        f.sync_all()?;
        Ok(was_unclean)
    }

    pub fn mark_clean_exit(&self) -> Result<()> {
        if self.path.exists() {
            fs::remove_file(&self.path)?;
        }
        Ok(())
    }
}

/// Size-capped rotating log writer for `app.log` (default 2 MiB, 3 rotations).
pub struct AppLogWriter {
    path: PathBuf,
    max_bytes: u64,
    max_files: usize,
    lock: Mutex<()>,
}

impl AppLogWriter {
    pub fn new(path: impl AsRef<Path>, max_bytes: u64, max_files: usize) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            max_bytes: max_bytes.max(1024),
            max_files: max_files.max(1),
            lock: Mutex::new(()),
        }
    }

    pub fn append_line(&self, level: &str, tag: &str, message: &str) -> Result<()> {
        let _guard = self.lock.lock().expect("app log mutex poisoned");
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Ok(meta) = fs::metadata(&self.path)
            && meta.len() >= self.max_bytes
        {
            self.rotate_locked()?;
        }
        let redacted = redact_diagnostic_text(message);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(
            file,
            "[{}] [{}] [{}] {}",
            now_epoch_ms(),
            level,
            tag,
            redacted
        )?;
        Ok(())
    }

    fn rotate_locked(&self) -> Result<()> {
        for idx in (1..self.max_files).rev() {
            let src = self.path.with_extension(format!("log.{idx}"));
            let dst = self.path.with_extension(format!("log.{}", idx + 1));
            if src.exists() {
                let _ = fs::rename(&src, &dst);
            }
        }
        if self.path.exists() {
            let rotated = self.path.with_extension("log.1");
            fs::rename(&self.path, &rotated)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Vec<String>,
}

impl ReleaseVersion {
    pub fn parse(value: &str) -> Option<Self> {
        static VERSION_RE: OnceLock<Regex> = OnceLock::new();
        static PRE_RE: OnceLock<Regex> = OnceLock::new();
        let version_re = VERSION_RE.get_or_init(|| {
            Regex::new(r"^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$")
                .expect("version regex")
        });
        let pre_re = PRE_RE.get_or_init(|| {
            Regex::new(r"(?i)^(alpha|beta|rc)([0-9]+)(?:\.(.*))?$").expect("prerelease regex")
        });

        let caps = version_re.captures(value)?;
        let major = caps.get(1)?.as_str().parse().ok()?;
        let minor = caps.get(2)?.as_str().parse().ok()?;
        let patch = caps.get(3)?.as_str().parse().ok()?;
        let prerelease = match caps.get(4) {
            Some(m) if !m.as_str().is_empty() => {
                let raw = m.as_str();
                let normalized = if let Some(pc) = pre_re.captures(raw) {
                    let kind = pc.get(1).map(|x| x.as_str()).unwrap_or("");
                    let num = pc.get(2).map(|x| x.as_str()).unwrap_or("");
                    match pc.get(3) {
                        Some(rest) => format!("{kind}.{num}.{}", rest.as_str()),
                        None => format!("{kind}.{num}"),
                    }
                } else {
                    raw.to_string()
                };
                normalized.split('.').map(|s| s.to_string()).collect()
            }
            _ => Vec::new(),
        };
        Some(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }
}

impl Ord for ReleaseVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(
                || match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                    (true, true) => Ordering::Equal,
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    (false, false) => {
                        let max_len = self.prerelease.len().max(other.prerelease.len());
                        for idx in 0..max_len {
                            let left = match self.prerelease.get(idx) {
                                Some(v) => v,
                                None => return Ordering::Less,
                            };
                            let right = match other.prerelease.get(idx) {
                                Some(v) => v,
                                None => return Ordering::Greater,
                            };
                            let ord = match (left.parse::<u64>(), right.parse::<u64>()) {
                                (Ok(l), Ok(r)) => l.cmp(&r),
                                (Ok(_), Err(_)) => Ordering::Less,
                                (Err(_), Ok(_)) => Ordering::Greater,
                                (Err(_), Err(_)) => left.cmp(right),
                            };
                            if ord != Ordering::Equal {
                                return ord;
                            }
                        }
                        Ordering::Equal
                    }
                },
            )
    }
}

impl PartialOrd for ReleaseVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestRelease {
    pub tag_name: String,
    pub html_url: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

impl LatestRelease {
    pub fn version(&self) -> &str {
        self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name)
    }

    /// Selects the best Windows installer or portable `.exe` asset from the release.
    pub fn preferred_windows_asset(&self) -> Option<&ReleaseAsset> {
        self.assets
            .iter()
            .find(|a| {
                let lower = a.name.to_ascii_lowercase();
                lower.ends_with(".exe") && lower.contains("setup")
            })
            .or_else(|| {
                self.assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
            })
    }
}

pub fn newer_latest_release(
    response_json: &str,
    current_version: &str,
) -> Result<Option<LatestRelease>> {
    let release: LatestRelease = serde_json::from_str(response_json)?;
    let Some(latest) = ReleaseVersion::parse(release.version()) else {
        return Ok(None);
    };
    let Some(current) = ReleaseVersion::parse(current_version) else {
        return Ok(None);
    };
    if latest > current {
        Ok(Some(release))
    } else {
        Ok(None)
    }
}

pub struct UpdateChecker {
    http: reqwest::Client,
}

impl UpdateChecker {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn check_latest(&self, current_version: &str) -> Result<Option<LatestRelease>> {
        let resp = self
            .http
            .get(LATEST_RELEASE_URL)
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "Metrowave-Desktop-Rust")
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(IntegrationsError::Protocol(format!(
                "Release check HTTP {}",
                resp.status()
            )));
        }
        let body = resp.text().await?;
        newer_latest_release(&body, current_version)
    }

    /// Downloads a Windows installer/executable asset to `dest` and verifies its PE `MZ` header.
    pub async fn download_windows_asset(&self, url: &str, dest: &Path) -> Result<u64> {
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let resp = self
            .http
            .get(url)
            .header("User-Agent", "Metrowave-Desktop-Rust")
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(IntegrationsError::Protocol(format!(
                "Update asset download HTTP {}",
                resp.status()
            )));
        }
        let bytes = resp.bytes().await?;
        if bytes.len() < 1024 || &bytes[0..2] != b"MZ" {
            return Err(IntegrationsError::Protocol(
                "Downloaded file is not a valid Windows executable".into(),
            ));
        }
        let tmp = dest.with_extension("download.tmp");
        {
            let mut file = File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.flush()?;
        }
        fs::rename(&tmp, dest)?;
        Ok(bytes.len() as u64)
    }
}

#[cfg(test)]
mod release_tests {
    use super::*;

    #[test]
    fn picks_windows_setup_asset_over_portable() {
        let json = r#"{
            "tag_name": "v0.3.0",
            "html_url": "https://github.com/KaveshDev/Metrowave/releases/tag/v0.3.0",
            "name": "Metrowave 0.3.0",
            "body": "Bugfixes and polish",
            "assets": [
                {"name": "Metrowave-v0.3.0.exe", "browser_download_url": "https://example.com/app.exe", "size": 30000000},
                {"name": "Metrowave-Setup-0.3.0.exe", "browser_download_url": "https://example.com/setup.exe", "size": 12000000}
            ]
        }"#;
        let rel = newer_latest_release(json, "0.2.0")
            .expect("json")
            .expect("newer");
        let chosen = rel.preferred_windows_asset().expect("asset");
        assert_eq!(chosen.name, "Metrowave-Setup-0.3.0.exe");
    }
}
