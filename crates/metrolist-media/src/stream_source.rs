use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use metrolist_innertube::sabr::{SabrBootstrap, SabrPrefetch, SabrStreamSession};
use metrolist_innertube::{ExtractedStream, StreamTransport};
use reqwest::Client;
use symphonia::core::io::MediaSource;

use crate::error::{MediaError, Result};

/// Normalized playback resource abstraction matching `PlaybackResource` in Metrolist.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackResource {
    pub video_id: String,
    pub url: String,
    pub itag: Option<i32>,
    pub mime_type: Option<String>,
    pub codecs: Option<String>,
    pub content_length_bytes: Option<i64>,
    pub is_direct_file: bool,
    pub is_sabr: bool,
    pub is_hls: bool,
    pub loudness_db: Option<f64>,
    pub perceptual_loudness_db: Option<f64>,
    pub expires_in_seconds: Option<i64>,
    pub request_headers: Vec<(String, String)>,
}

impl PlaybackResource {
    pub fn from_extracted(video_id: impl Into<String>, stream: &ExtractedStream) -> Self {
        let (url, is_direct, is_sabr, is_hls) = match &stream.transport {
            StreamTransport::DirectUrl { url } => (url.clone(), true, false, false),
            StreamTransport::Sabr { server_abr_url, .. } => {
                (server_abr_url.clone(), false, true, false)
            }
            StreamTransport::Hls { manifest_url } => (manifest_url.clone(), false, false, true),
        };
        let codecs = stream
            .format
            .mime_type
            .split("codecs=\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .map(str::to_string);
        Self {
            video_id: video_id.into(),
            url,
            itag: Some(stream.format.itag),
            mime_type: Some(stream.format.mime_type.clone()),
            codecs,
            content_length_bytes: stream
                .format
                .content_length
                .as_deref()
                .and_then(|s| s.parse::<i64>().ok()),
            is_direct_file: is_direct,
            is_sabr,
            is_hls,
            loudness_db: stream.loudness_db,
            perceptual_loudness_db: stream.perceptual_loudness_db,
            expires_in_seconds: stream.expires_in_seconds,
            request_headers: vec![("User-Agent".into(), stream.user_agent.clone())],
        }
    }
}

const MAX_CAPTURES: usize = 4;
const MAX_CAPTURE_BYTES: u64 = 512 * 1024 * 1024;
const STARTUP_PROBE_CHUNK_SIZE: usize = 65_536;
const DEFAULT_CHUNK_SIZE: usize = 1024 * 1024;
const MAX_CACHED_CHUNKS: usize = 8;

pub fn can_reuse_cached_audio(
    resource: &PlaybackResource,
    itag: Option<i32>,
    mime_type: Option<&str>,
    codecs: Option<&str>,
    file_size: i64,
) -> bool {
    let res_base = resource
        .mime_type
        .as_deref()
        .map(|m| m.split(';').next().unwrap_or(m).trim());
    let cmp_base = mime_type.map(|m| m.split(';').next().unwrap_or(m).trim());
    resource.is_direct_file
        && resource.itag.is_some()
        && resource.itag == itag
        && res_base.is_some()
        && res_base == cmp_base
        && resource.codecs.as_deref() == codecs
        && file_size >= 1024
        && resource.content_length_bytes == Some(file_size)
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
struct CacheKey {
    video_id: String,
    itag: Option<i32>,
    mime_type: Option<String>,
    codecs: Option<String>,
    size: u64,
}

impl CacheKey {
    fn from_resource(res: &PlaybackResource, size: u64) -> Self {
        Self {
            video_id: res.video_id.clone(),
            itag: res.itag,
            mime_type: res
                .mime_type
                .as_deref()
                .map(|m| m.split(';').next().unwrap_or(m).trim().to_ascii_lowercase()),
            codecs: res.codecs.clone(),
            size,
        }
    }
}

pub struct CacheCapture {
    pub size: u64,
    inner: Arc<Mutex<CaptureInner>>,
}

struct CaptureInner {
    file_path: PathBuf,
    size: u64,
    ranges: Vec<(u64, u64)>,
    attachments: usize,
    complete: bool,
    discarded: bool,
}

impl CacheCapture {
    pub fn record_range(&self, start: u64, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let mut inner = self.inner.lock().expect("capture lock");
        if inner.discarded || start >= inner.size {
            return;
        }
        let writable = ((inner.size - start) as usize).min(data.len());
        if writable == 0 {
            return;
        }
        if let Some(parent) = inner.file_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&inner.file_path)
        {
            let _ = f.seek(SeekFrom::Start(start));
            let _ = f.write_all(&data[..writable]);
            let end = start + writable as u64 - 1;
            merge_range(&mut inner.ranges, (start, end));
            if inner.ranges.len() == 1 && inner.ranges[0] == (0, inner.size - 1) {
                inner.complete = true;
            }
        }
    }

    pub fn read_cached(&self, start: u64, len: usize) -> Option<Vec<u8>> {
        let inner = self.inner.lock().expect("capture lock");
        if inner.discarded || len == 0 || start + (len as u64) > inner.size {
            return None;
        }
        let end = start + len as u64 - 1;
        if !inner.ranges.iter().any(|&(s, e)| s <= start && e >= end) {
            return None;
        }
        let mut f = File::open(&inner.file_path).ok()?;
        f.seek(SeekFrom::Start(start)).ok()?;
        let mut buf = vec![0u8; len];
        f.read_exact(&mut buf).ok()?;
        Some(buf)
    }

    pub fn is_complete(&self) -> bool {
        let inner = self.inner.lock().expect("capture lock");
        inner.complete && !inner.discarded
    }

    pub fn coverage(&self) -> f32 {
        let inner = self.inner.lock().expect("capture lock");
        if inner.size == 0 || inner.discarded {
            return 0.0;
        }
        let covered: u64 = inner.ranges.iter().map(|&(s, e)| e - s + 1).sum();
        (covered as f64 / inner.size as f64).clamp(0.0, 1.0) as f32
    }

    pub fn copy_to(&self, destination: &Path) -> Result<bool> {
        let inner = self.inner.lock().expect("capture lock");
        if !inner.complete || inner.discarded || !inner.file_path.is_file() {
            return Ok(false);
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&inner.file_path, destination)?;
        Ok(true)
    }

    pub fn detach(&self) {
        let mut inner = self.inner.lock().expect("capture lock");
        inner.attachments = inner.attachments.saturating_sub(1);
    }

    pub fn discard(&self) {
        let mut inner = self.inner.lock().expect("capture lock");
        inner.discarded = true;
        let _ = fs::remove_file(&inner.file_path);
    }
}

fn merge_range(ranges: &mut Vec<(u64, u64)>, new_range: (u64, u64)) {
    ranges.push(new_range);
    ranges.sort_by_key(|r| r.0);
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(ranges.len());
    for (s, e) in ranges.drain(..) {
        if let Some(last) = merged.last_mut()
            && s <= last.1.saturating_add(1)
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }
    *ranges = merged;
}

#[derive(Default)]
pub struct DirectPlaybackCache {
    captures: Mutex<Vec<(CacheKey, Arc<CacheCapture>)>>,
}

impl DirectPlaybackCache {
    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<DirectPlaybackCache> = OnceLock::new();
        INSTANCE.get_or_init(Self::default)
    }

    pub fn reconcile_directory(&self, dir: &Path) {
        let _ = fs::create_dir_all(dir);
        if let Ok(rd) = fs::read_dir(dir) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("playback-") && name.ends_with(".part") {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }

    pub fn begin(
        &self,
        resource: &PlaybackResource,
        dir: &Path,
        budget_bytes: u64,
    ) -> Option<Arc<CacheCapture>> {
        let size = resource.content_length_bytes.filter(|&s| s >= 1024)? as u64;
        if !resource.is_direct_file
            || !resource.url.starts_with("https://")
            || budget_bytes < 1024
            || size > budget_bytes.min(MAX_CAPTURE_BYTES)
        {
            return None;
        }
        let key = CacheKey::from_resource(resource, size);
        let mut list = self.captures.lock().expect("cache list");
        if let Some((_, existing)) = list.iter().find(|(k, _)| k == &key) {
            let mut inner = existing.inner.lock().expect("capture lock");
            if !inner.discarded && inner.size == size {
                inner.attachments += 1;
                drop(inner);
                return Some(Arc::clone(existing));
            }
        }

        while list.len() >= MAX_CAPTURES
            || list.iter().map(|(_, c)| c.size).sum::<u64>() + size > budget_bytes
        {
            let evict_idx = list
                .iter()
                .position(|(_, c)| {
                    let g = c.inner.lock().expect("lock");
                    g.attachments == 0 && !g.complete
                })
                .or_else(|| {
                    list.iter()
                        .position(|(_, c)| c.inner.lock().expect("lock").attachments == 0)
                });
            let idx = evict_idx?;
            let (_, removed) = list.remove(idx);
            removed.discard();
        }

        let _ = fs::create_dir_all(dir);
        let file_name = format!(
            "playback-{}-{}.part",
            resource.video_id,
            resource.itag.unwrap_or_default()
        );
        let capture = Arc::new(CacheCapture {
            size,
            inner: Arc::new(Mutex::new(CaptureInner {
                file_path: dir.join(file_name),
                size,
                ranges: Vec::new(),
                attachments: 1,
                complete: false,
                discarded: false,
            })),
        });
        list.push((key, Arc::clone(&capture)));
        Some(capture)
    }

    pub fn retain_within(&self, budget_bytes: u64) {
        let mut list = self.captures.lock().expect("cache list");
        let mut i = 0;
        while i < list.len() {
            if list[i].1.size > budget_bytes.min(MAX_CAPTURE_BYTES) {
                let (_, c) = list.remove(i);
                c.discard();
            } else {
                i += 1;
            }
        }
        while list.iter().map(|(_, c)| c.size).sum::<u64>() > budget_bytes && !list.is_empty() {
            let idx = list
                .iter()
                .position(|(_, c)| c.inner.lock().expect("lock").attachments == 0)
                .unwrap_or(0);
            let (_, c) = list.remove(idx);
            c.discard();
        }
    }

    pub fn clear(&self, dir: Option<&Path>) {
        let mut list = self.captures.lock().expect("cache list");
        for (_, c) in list.drain(..) {
            c.discard();
        }
        if let Some(d) = dir {
            self.reconcile_directory(d);
        }
    }
}

/// Chunked HTTP Range reader implementing `symphonia::core::io::MediaSource` for pure-Rust streaming.
pub struct HttpRangeMediaSource {
    client: Client,
    url: String,
    headers: Vec<(String, String)>,
    total_size: Option<u64>,
    pos: u64,
    chunk_size: usize,
    next_demand_size: usize,
    chunks: HashMap<u64, Vec<u8>>,
    lru: VecDeque<u64>,
    capture: Option<Arc<CacheCapture>>,
    rt: tokio::runtime::Runtime,
}

impl HttpRangeMediaSource {
    pub fn new(
        url: impl Into<String>,
        headers: Vec<(String, String)>,
        known_size: Option<u64>,
        capture: Option<Arc<CacheCapture>>,
    ) -> Result<Self> {
        let client = metrolist_innertube::configure_http_builder(Client::builder(), false)
            .timeout(std::time::Duration::from_secs(20))
            .connect_timeout(std::time::Duration::from_secs(15))
            .build()?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| MediaError::Stream(e.to_string()))?;
        let url = url.into();
        let size_from_url = extract_clen_from_url(&url);
        Ok(Self {
            client,
            url,
            headers,
            total_size: known_size.or(size_from_url),
            pos: 0,
            chunk_size: DEFAULT_CHUNK_SIZE,
            next_demand_size: STARTUP_PROBE_CHUNK_SIZE,
            chunks: HashMap::new(),
            lru: VecDeque::new(),
            capture,
            rt,
        })
    }

    fn fetch_range(&mut self, start: u64, len: usize) -> std::io::Result<Vec<u8>> {
        if let Some(ref cap) = self.capture
            && let Some(cached) = cap.read_cached(start, len)
        {
            return Ok(cached);
        }

        let end = if let Some(total) = self.total_size {
            if start >= total {
                return Ok(Vec::new());
            }
            (start + len as u64 - 1).min(total - 1)
        } else {
            start + len as u64 - 1
        };

        let mut req = self
            .client
            .get(&self.url)
            .header("Range", format!("bytes={start}-{end}"));
        for (k, v) in &self.headers {
            if !k.eq_ignore_ascii_case("range") {
                req = req.header(k, v);
            }
        }

        let (bytes, content_range, content_len) = self.rt.block_on(async {
            let resp = req.send().await.map_err(std::io::Error::other)?;
            let status = resp.status().as_u16();
            if status != 200 && status != 206 {
                return Err(std::io::Error::other(format!("Media HTTP {status}")));
            }
            let cr = resp
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let cl = resp.content_length();
            let data = resp.bytes().await.map_err(std::io::Error::other)?;
            Ok::<_, std::io::Error>((data.to_vec(), cr, cl))
        })?;

        if let Some(cr) = content_range
            && let Some(total_str) = cr.rsplit('/').next()
            && let Ok(total) = total_str.parse::<u64>()
        {
            self.total_size = Some(total);
        } else if self.total_size.is_none()
            && let Some(cl) = content_len
            && start == 0
        {
            self.total_size = Some(cl);
        }

        if let Some(ref cap) = self.capture {
            cap.record_range(start, &bytes);
        }
        Ok(bytes)
    }
}

impl Read for HttpRangeMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(total) = self.total_size
            && self.pos >= total
        {
            return Ok(0);
        }

        // Fast hit in LRU cached chunks
        for (&chunk_start, data) in &self.chunks {
            let chunk_end = chunk_start + data.len() as u64;
            if self.pos >= chunk_start && self.pos < chunk_end {
                let offset = (self.pos - chunk_start) as usize;
                let n = (data.len() - offset).min(buf.len());
                buf[..n].copy_from_slice(&data[offset..offset + n]);
                self.pos += n as u64;
                return Ok(n);
            }
        }

        let aligned_size = self.next_demand_size.min(self.chunk_size);
        let chunk = self.fetch_range(self.pos, aligned_size)?;
        self.next_demand_size = (self.next_demand_size * 2).min(self.chunk_size);
        if chunk.is_empty() {
            return Ok(0);
        }
        let n = chunk.len().min(buf.len());
        buf[..n].copy_from_slice(&chunk[..n]);
        let start = self.pos;
        self.pos += n as u64;

        if self.lru.len() >= MAX_CACHED_CHUNKS
            && let Some(old_start) = self.lru.pop_front()
        {
            self.chunks.remove(&old_start);
        }
        self.chunks.insert(start, chunk);
        self.lru.push_back(start);
        Ok(n)
    }
}

impl Seek for HttpRangeMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let new_pos = match pos {
            SeekFrom::Start(p) => p,
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek underflow")
            })?,
            SeekFrom::End(delta) => {
                let len = self.total_size.ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::Unsupported, "unknown stream length")
                })?;
                len.checked_add_signed(delta).ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek underflow")
                })?
            }
        };
        self.pos = new_pos;
        Ok(self.pos)
    }
}

impl MediaSource for HttpRangeMediaSource {
    fn is_seekable(&self) -> bool {
        self.total_size.is_some()
    }

    fn byte_len(&self) -> Option<u64> {
        self.total_size
    }
}

impl Drop for HttpRangeMediaSource {
    fn drop(&mut self) {
        if let Some(ref cap) = self.capture {
            cap.detach();
        }
    }
}

const MAX_SABR_BUFFER_BYTES: usize = 96 * 1024 * 1024;

/// Streaming, seekable `MediaSource` backed by YouTube's UMP/SABR protocol.
pub struct SabrMediaSource {
    client: Client,
    rt: tokio::runtime::Runtime,
    session: SabrStreamSession,
    buffer: Vec<u8>,
    pos: u64,
}

impl SabrMediaSource {
    pub fn new(bootstrap: SabrBootstrap, prefetched: Option<SabrPrefetch>) -> Result<Self> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| MediaError::Stream(e.to_string()))?;
        let client = metrolist_innertube::build_http_client(
            std::time::Duration::from_secs(30),
            std::time::Duration::from_secs(10),
            false,
        )
        .map_err(|e| MediaError::Stream(metrolist_innertube::format_reqwest_error(&e)))?;

        let (session, buffer) = if let Some(pre) = prefetched {
            (pre.session, pre.initial_bytes)
        } else {
            (
                SabrStreamSession::new(bootstrap),
                Vec::with_capacity(256 * 1024),
            )
        };

        let mut src = Self {
            client,
            rt,
            session,
            buffer,
            pos: 0,
        };
        if src.buffer.is_empty() {
            src.pull_next_turn()
                .map_err(|e| MediaError::Stream(e.to_string()))?;
        }
        if src.buffer.is_empty() {
            return Err(MediaError::Stream(
                "SABR initial turn yielded zero audio bytes".into(),
            ));
        }
        Ok(src)
    }

    fn pull_next_turn(&mut self) -> std::io::Result<usize> {
        if self.session.is_ended() {
            return Ok(0);
        }
        let chunk = self
            .rt
            .block_on(self.session.fetch_next_bytes(&self.client))
            .map_err(std::io::Error::other)?;
        if chunk.is_empty() {
            return Ok(0);
        }
        if self.buffer.len().saturating_add(chunk.len()) > MAX_SABR_BUFFER_BYTES {
            return Err(std::io::Error::other("SABR buffer memory limit exceeded"));
        }
        let added = chunk.len();
        self.buffer.extend_from_slice(&chunk);
        Ok(added)
    }

    fn ensure_buffered_until(&mut self, target_len: usize) -> std::io::Result<()> {
        while self.buffer.len() < target_len && !self.session.is_ended() {
            if self.pull_next_turn()? == 0 {
                break;
            }
        }
        Ok(())
    }
}

impl Read for SabrMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let wanted_pos = self.pos as usize;
        if wanted_pos >= self.buffer.len() {
            self.ensure_buffered_until(wanted_pos + 1)?;
        }
        if wanted_pos >= self.buffer.len() {
            return Ok(0);
        }
        let avail = self.buffer.len() - wanted_pos;
        let n = avail.min(buf.len());
        buf[..n].copy_from_slice(&self.buffer[wanted_pos..wanted_pos + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for SabrMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let new_pos = match pos {
            SeekFrom::Start(p) => p,
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek underflow")
            })?,
            SeekFrom::End(delta) => {
                while !self.session.is_ended() {
                    if self.pull_next_turn()? == 0 {
                        break;
                    }
                }
                let len = self.buffer.len() as u64;
                len.checked_add_signed(delta).ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek underflow")
                })?
            }
        };
        if new_pos as usize > self.buffer.len() {
            self.ensure_buffered_until(new_pos as usize)?;
        }
        self.pos = new_pos.min(self.buffer.len() as u64);
        Ok(self.pos)
    }
}

impl MediaSource for SabrMediaSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.session.is_ended().then_some(self.buffer.len() as u64)
    }
}

fn extract_clen_from_url(url: &str) -> Option<u64> {
    url.split(['?', '&'])
        .find_map(|p| p.strip_prefix("clen=")?.parse::<u64>().ok())
}

#[derive(Debug, Clone)]
pub struct HlsPlaylist {
    pub init_map_uri: Option<String>,
    pub segment_uris: Vec<String>,
    pub variant_uris: Vec<(u64, String)>,
}

pub fn parse_m3u8_playlist(content: &str, base_url_or_dir: &str) -> HlsPlaylist {
    let mut init_map_uri = None;
    let mut segment_uris = Vec::new();
    let mut variant_uris = Vec::new();
    let mut next_is_segment = false;
    let mut pending_bandwidth: Option<u64> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXT-X-MAP:") {
            if let Some(uri_part) = line.split("URI=\"").nth(1)
                && let Some(uri) = uri_part.split('"').next()
            {
                init_map_uri = Some(resolve_hls_ref(base_url_or_dir, uri));
            }
        } else if line.starts_with("#EXTINF:") {
            next_is_segment = true;
        } else if line.starts_with("#EXT-X-STREAM-INF:") {
            let bw = line
                .split("BANDWIDTH=")
                .nth(1)
                .and_then(|s| s.split(',').next())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            pending_bandwidth = Some(bw);
        } else if !line.starts_with('#') {
            let resolved = resolve_hls_ref(base_url_or_dir, line);
            if let Some(bw) = pending_bandwidth.take() {
                variant_uris.push((bw, resolved));
            } else {
                let _ = next_is_segment;
                segment_uris.push(resolved);
                next_is_segment = false;
            }
        }
    }

    HlsPlaylist {
        init_map_uri,
        segment_uris,
        variant_uris,
    }
}

fn resolve_hls_ref(base: &str, rel: &str) -> String {
    if rel.starts_with("http://") || rel.starts_with("https://") || Path::new(rel).is_absolute() {
        return rel.to_string();
    }
    if base.starts_with("http://") || base.starts_with("https://") {
        if rel.starts_with('/')
            && let Some(scheme_end) = base.find("://")
        {
            let rest = &base[scheme_end + 3..];
            let host = rest.split('/').next().unwrap_or(rest);
            return format!("{}{host}{rel}", &base[..scheme_end + 3]);
        }
        let prefix = match base.rfind('/') {
            Some(idx) => &base[..=idx],
            None => base,
        };
        format!("{prefix}{rel}")
    } else {
        let p = Path::new(base);
        let dir = if p.is_dir() {
            p
        } else {
            p.parent().unwrap_or(Path::new("."))
        };
        dir.join(rel).to_string_lossy().into_owned()
    }
}

/// Demuxes MPEG-TS (`.ts`) 188-byte packets extracting elementary audio PES frames (ADTS AAC or MPEG Layer 1-3).
pub fn extract_audio_from_mpeg_ts(ts_bytes: &[u8]) -> Result<(Vec<u8>, &'static str)> {
    // Locate first sync byte 0x47
    let start = ts_bytes
        .windows(189)
        .position(|w| w[0] == 0x47 && w[188] == 0x47)
        .unwrap_or(0);

    let mut pmt_pid: Option<u16> = None;
    let mut audio_pid: Option<u16> = None;
    let mut audio_ext: &'static str = "aac";
    let mut elementary = Vec::new();
    let mut in_pes = false;

    for pkt in ts_bytes[start..].as_chunks::<188>().0 {
        if pkt[0] != 0x47 {
            continue;
        }
        let pusi = (pkt[1] & 0x40) != 0;
        let pid = (((pkt[1] & 0x1f) as u16) << 8) | u16::from(pkt[2]);
        let afc = (pkt[3] >> 4) & 0x03;
        if afc == 0 || afc == 2 {
            continue;
        }
        let mut payload_off = 4usize;
        if afc == 3 {
            let adap_len = usize::from(pkt[4]);
            payload_off = 5 + adap_len;
        }
        if payload_off >= 188 {
            continue;
        }
        let payload = &pkt[payload_off..];

        if pid == 0x0000 {
            let table_start = if pusi { 1 + usize::from(payload[0]) } else { 0 };
            if table_start + 12 <= payload.len() && payload[table_start] == 0x00 {
                let sec_len = usize::from(payload[table_start + 1] & 0x0f) << 8
                    | usize::from(payload[table_start + 2]);
                let end = (table_start + 3 + sec_len)
                    .saturating_sub(4)
                    .min(payload.len());
                let mut pos = table_start + 8;
                while pos + 4 <= end {
                    let prog_num = u16::from_be_bytes([payload[pos], payload[pos + 1]]);
                    let pid_val = u16::from_be_bytes([payload[pos + 2], payload[pos + 3]]) & 0x1fff;
                    if prog_num != 0 {
                        pmt_pid = Some(pid_val);
                        break;
                    }
                    pos += 4;
                }
            }
        } else if Some(pid) == pmt_pid {
            let table_start = if pusi { 1 + usize::from(payload[0]) } else { 0 };
            if table_start + 12 <= payload.len() && payload[table_start] == 0x02 {
                let sec_len = usize::from(payload[table_start + 1] & 0x0f) << 8
                    | usize::from(payload[table_start + 2]);
                let info_len = usize::from(payload[table_start + 10] & 0x0f) << 8
                    | usize::from(payload[table_start + 11]);
                let end = (table_start + 3 + sec_len)
                    .saturating_sub(4)
                    .min(payload.len());
                let mut pos = table_start + 12 + info_len;
                while pos + 5 <= end {
                    let stream_type = payload[pos];
                    let es_pid = u16::from_be_bytes([payload[pos + 1], payload[pos + 2]]) & 0x1fff;
                    let es_info_len =
                        usize::from(payload[pos + 3] & 0x0f) << 8 | usize::from(payload[pos + 4]);
                    match stream_type {
                        0x0F | 0x11 => {
                            audio_pid = Some(es_pid);
                            audio_ext = "aac";
                            break;
                        }
                        0x03 | 0x04 => {
                            audio_pid = Some(es_pid);
                            audio_ext = "mp3";
                            break;
                        }
                        _ => {}
                    }
                    pos += 5 + es_info_len;
                }
            }
        } else if Some(pid) == audio_pid
            || (audio_pid.is_none() && (pid == 0x101 || pid == 0x100 || pid == 0xC0))
        {
            let slice = if pusi
                && payload.len() >= 9
                && payload[0] == 0
                && payload[1] == 0
                && payload[2] == 1
            {
                in_pes = true;
                let hdr_len = usize::from(payload[8]);
                let start_off = 9 + hdr_len;
                if start_off < payload.len() {
                    &payload[start_off..]
                } else {
                    &[]
                }
            } else if in_pes {
                payload
            } else {
                &[]
            };
            elementary.extend_from_slice(slice);
        }
    }

    if elementary.is_empty() {
        return Err(MediaError::Stream(
            "No elementary audio found in MPEG-TS".into(),
        ));
    }
    Ok((elementary, audio_ext))
}

/// Resolves an `.m3u8` file or HTTP playlist into a `MediaSource` (concatenated fMP4 or TS-extracted ADTS/MP3).
pub async fn load_hls_audio_source(
    http: &Client,
    playlist_url_or_path: &str,
    headers: &[(String, String)],
) -> Result<(Box<dyn MediaSource>, &'static str)> {
    let mut current = playlist_url_or_path.to_string();
    let mut raw_text = read_text_location(http, &current, headers).await?;
    let mut parsed = parse_m3u8_playlist(&raw_text, &current);
    if !parsed.variant_uris.is_empty() {
        parsed.variant_uris.sort_by_key(|v| std::cmp::Reverse(v.0));
        current = parsed.variant_uris[0].1.clone();
        raw_text = read_text_location(http, &current, headers).await?;
        parsed = parse_m3u8_playlist(&raw_text, &current);
    }

    if let Some(init_uri) = parsed.init_map_uri {
        let mut combined = read_bytes_location(http, &init_uri, headers).await?;
        for seg in &parsed.segment_uris {
            let chunk = read_bytes_location(http, seg, headers).await?;
            combined.extend_from_slice(&chunk);
        }
        return Ok((Box::new(Cursor::new(combined)), "m4a"));
    }

    let mut ts_all = Vec::new();
    for seg in &parsed.segment_uris {
        let chunk = read_bytes_location(http, seg, headers).await?;
        ts_all.extend_from_slice(&chunk);
    }
    let (elementary, ext) = extract_audio_from_mpeg_ts(&ts_all)?;
    Ok((Box::new(Cursor::new(elementary)), ext))
}

async fn read_text_location(
    http: &Client,
    loc: &str,
    headers: &[(String, String)],
) -> Result<String> {
    let bytes = read_bytes_location(http, loc, headers).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn read_bytes_location(
    http: &Client,
    loc: &str,
    headers: &[(String, String)],
) -> Result<Vec<u8>> {
    if loc.starts_with("http://") || loc.starts_with("https://") {
        let mut req = http.get(loc);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            return Err(MediaError::Stream(format!(
                "HLS fetch HTTP {}",
                resp.status()
            )));
        }
        Ok(resp.bytes().await?.to_vec())
    } else {
        Ok(fs::read(loc)?)
    }
}
