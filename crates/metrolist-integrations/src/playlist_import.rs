use crate::error::{ImportErrorKey, IntegrationsError, Result};
use hmac::{Hmac, KeyInit, Mac};
use metrolist_innertube::{SearchFilter, SongItem, YouTubeRepository};
use quick_xml::Reader;
use quick_xml::events::Event;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::Sha1;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub const MAX_PLAYLIST_TRACKS: usize = 5_000;
pub const MAX_CSV_CHARACTERS: usize = 4 * 1024 * 1024;
pub const TIDAL_EMBED_TRACK_LIMIT: usize = 50;

pub const SPOTIFY_WEB_UA: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:153.0) Gecko/20100101 Firefox/153.0";
pub const SPOTIFY_APP_VERSION: &str = "1.2.96.390.gd46a85db";
pub const SPOTIFY_WEB_CLIENT_ID: &str = "d8a5ed958d274c2e8ee717e6a4b0971d";
pub const SPOTIFY_PATHFINDER_URL: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
pub const SPOTIFY_LIBRARY_V3_HASH: &str =
    "390c78e5b951029bad359785e69b07b536a509c581cbcd0aded5e5067f187455";
pub const SPOTIFY_PLAYLIST_CONTENTS_HASH: &str =
    "e4b2953f160e58e38ac025d79b5a9b3aceee5c4c716598e9830bfceb69faff5f";
pub const SPOTIFY_LIBRARY_TRACKS_HASH: &str =
    "087278b20b743578a6262c2b0b4bcd20d879c503cc359a2285baf083ef944240";
pub const SPOTIFY_PROFILE_ATTRIBUTES_HASH: &str =
    "08ffb4730af3746e04a8301396f20875dbbce10c75243803091a9274eacc8ac0";

pub const AMAZON_MARKETPLACE_HOSTS: &[&str] = &[
    "music.amazon.com",
    "music.amazon.co.uk",
    "music.amazon.de",
    "music.amazon.fr",
    "music.amazon.co.jp",
    "music.amazon.in",
    "music.amazon.ca",
    "music.amazon.com.au",
    "music.amazon.it",
    "music.amazon.es",
    "music.amazon.com.br",
    "music.amazon.com.mx",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedTrack {
    pub title: String,
    pub artist: String,
    pub video_id: Option<String>,
    pub direct_url: Option<String>,
    pub is_local_reference: bool,
    pub custom_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedPlaylist {
    pub title: String,
    pub source: String,
    pub cover_url: Option<String>,
    pub tracks: Vec<ImportedTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderPlaylistMeta {
    pub id: String,
    pub name: String,
    pub owner: Option<String>,
    pub image_url: Option<String>,
    pub track_count: usize,
    pub is_liked_songs: bool,
}

fn import_err(key: ImportErrorKey, message: impl Into<String>) -> IntegrationsError {
    IntegrationsError::Import {
        key,
        message: message.into(),
    }
}

/// Decodes UTF-8 / UTF-16LE / UTF-16BE / UTF-32 BOM-prefixed playlist files matching `decodePlaylistText`.
pub fn decode_playlist_text(bytes: &[u8], max_characters: usize) -> Result<String> {
    if (bytes.len() as u64) > (max_characters as u64) * 4 + 4 {
        return Err(import_err(
            ImportErrorKey::FileReadFailed,
            "Playlist file exceeds size limit",
        ));
    }
    let decoded = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(&bytes[3..]).into_owned()
    } else if bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
        decode_utf32(&bytes[4..], false)?
    } else if bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
        decode_utf32(&bytes[4..], true)?
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        decode_utf16(&bytes[2..], false)?
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        decode_utf16(&bytes[2..], true)?
    } else {
        std::str::from_utf8(bytes)
            .map(ToString::to_string)
            .unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned())
    };
    if decoded.chars().count() > max_characters {
        return Err(import_err(
            ImportErrorKey::FileReadFailed,
            "Decoded playlist exceeds character limit",
        ));
    }
    Ok(decoded)
}

fn decode_utf16(bytes: &[u8], big_endian: bool) -> Result<String> {
    if !bytes.len().is_multiple_of(2) {
        return Err(import_err(
            ImportErrorKey::FileReadFailed,
            "Invalid UTF-16 byte length",
        ));
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| {
            if big_endian {
                u16::from_be_bytes([c[0], c[1]])
            } else {
                u16::from_le_bytes([c[0], c[1]])
            }
        })
        .collect();
    String::from_utf16(&units)
        .map_err(|_| import_err(ImportErrorKey::FileReadFailed, "Malformed UTF-16 text"))
}

fn decode_utf32(bytes: &[u8], big_endian: bool) -> Result<String> {
    if !bytes.len().is_multiple_of(4) {
        return Err(import_err(
            ImportErrorKey::FileReadFailed,
            "Invalid UTF-32 byte length",
        ));
    }
    let mut out = String::new();
    for chunk in bytes.as_chunks::<4>().0 {
        let code = if big_endian {
            u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        } else {
            u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        };
        let ch = char::from_u32(code)
            .ok_or_else(|| import_err(ImportErrorKey::FileReadFailed, "Invalid UTF-32 char"))?;
        out.push(ch);
    }
    Ok(out)
}

fn bare_yt_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_-]{11}$").expect("yt id regex"))
}

pub fn extract_youtube_video_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if bare_yt_id_regex().is_match(trimmed) {
        return Some(trimmed.to_string());
    }
    let url = reqwest::Url::parse(trimmed).ok()?;
    let scheme = url.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    if let Some(port) = url.port()
        && port != 80
        && port != 443
    {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let allowed = matches!(
        host.as_str(),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtu.be"
    );
    if !allowed {
        return None;
    }
    if host == "youtu.be" {
        let seg = url.path().trim_start_matches('/').split('/').next()?;
        return bare_yt_id_regex().is_match(seg).then(|| seg.to_string());
    }
    if url.path() != "/watch" {
        return None;
    }
    for (k, v) in url.query_pairs() {
        if k == "v" && bare_yt_id_regex().is_match(&v) {
            return Some(v.into_owned());
        }
    }
    None
}

fn looks_like_direct_ref(value: &str) -> bool {
    let v = value.trim();
    if v.is_empty() {
        return false;
    }
    v.contains("://")
        || v.starts_with('.')
        || v.starts_with('/')
        || v.starts_with('\\')
        || v.contains('/')
        || v.contains('\\')
}

fn reference_title(value: &str) -> String {
    let before_q = value.split(['?', '#']).next().unwrap_or(value);
    let leaf = before_q.rsplit(['/', '\\']).next().unwrap_or(before_q);
    let stem = leaf.rsplit_once('.').map(|(s, _)| s).unwrap_or(leaf);
    if stem.trim().is_empty() {
        value.to_string()
    } else {
        stem.to_string()
    }
}

fn split_artist_and_title_on(line: &str, sep: &str) -> Option<(String, String)> {
    let idx = line.find(sep)?;
    if idx == 0 || idx + sep.len() >= line.len() {
        return None;
    }
    let trim_quotes = |s: &str| {
        s.trim()
            .trim_matches(['"', '\'', '\u{201C}', '\u{201D}'])
            .to_string()
    };
    Some((
        trim_quotes(&line[..idx]),
        trim_quotes(&line[idx + sep.len()..]),
    ))
}

fn split_artist_and_title(line: &str) -> (String, String) {
    static BY_RE: OnceLock<Regex> = OnceLock::new();
    let by_re = BY_RE.get_or_init(|| {
        Regex::new(r#"(?i)^(?:["'\u{201C}](.+?)["'\u{201D}]|(.+?))\s+by\s+(.+)$"#)
            .expect("by regex")
    });
    let trimmed = line.trim();
    if let Some(caps) = by_re.captures(trimmed) {
        let title = caps
            .get(1)
            .or_else(|| caps.get(2))
            .map(|m| m.as_str().trim())
            .unwrap_or("");
        let artist = caps.get(3).map(|m| m.as_str().trim()).unwrap_or("");
        if !title.is_empty() && !artist.is_empty() {
            return (artist.to_string(), title.to_string());
        }
    }
    for sep in [" - ", " \u{2013} ", " \u{2014} ", " : ", " | "] {
        if let Some(pair) = split_artist_and_title_on(trimmed, sep) {
            return pair;
        }
    }
    (
        String::new(),
        trimmed
            .trim_matches(['"', '\'', '\u{201C}', '\u{201D}'])
            .to_string(),
    )
}

/// RFC-4180 CSV parser supporting quoted commas, doubled quotes, and multi-line fields.
pub fn parse_csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_quotes {
            if c == '"' {
                if chars.get(i + 1) == Some(&'"') {
                    cell.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = false;
            } else {
                cell.push(c);
            }
        } else if c == '"' && cell.is_empty() {
            in_quotes = true;
        } else if c == ',' {
            row.push(cell.trim().to_string());
            cell.clear();
        } else if c == '\r' || c == '\n' {
            if c == '\r' && chars.get(i + 1) == Some(&'\n') {
                i += 1;
            }
            row.push(cell.trim().to_string());
            cell.clear();
            if row.iter().any(|s| !s.is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else {
            cell.push(c);
        }
        i += 1;
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell.trim().to_string());
        if row.iter().any(|s| !s.is_empty()) {
            rows.push(row);
        }
    }
    rows
}

/// Parses CSV playlist text matching `CsvPlaylist` & `UniversalPlaylistParser`.
pub fn parse_csv_tracks(text: &str) -> Option<Vec<ImportedTrack>> {
    let rows = parse_csv_rows(text);
    if rows.is_empty() {
        return None;
    }
    let header_lower: Vec<String> = rows[0].iter().map(|s| s.to_ascii_lowercase()).collect();
    let find_col = |names: &[&str]| -> Option<usize> {
        header_lower
            .iter()
            .position(|h| names.iter().any(|n| h == n))
    };
    let title_col = find_col(&["title", "name", "track name", "track", "song"]);
    let artist_col = find_col(&["artist", "artists", "artist name", "creator"]);
    let url_col = find_col(&["url", "uri", "link", "video id", "videoid", "video_id"]);
    if title_col.is_none() && artist_col.is_none() && url_col.is_none() {
        return None;
    }
    let mut out = Vec::new();
    for row in rows.into_iter().skip(1) {
        let title = title_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let artist = artist_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let raw_ref = url_col
            .and_then(|i| row.get(i))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let video_id = raw_ref.as_deref().and_then(extract_youtube_video_id);
        let direct_url = raw_ref
            .as_deref()
            .filter(|r| video_id.is_none() && looks_like_direct_ref(r))
            .map(ToString::to_string);
        if title.is_none() && video_id.is_none() && direct_url.is_none() {
            continue;
        }
        out.push(ImportedTrack {
            title: title.clone().unwrap_or_else(|| {
                direct_url
                    .as_deref()
                    .map(reference_title)
                    .unwrap_or_default()
            }),
            artist,
            video_id,
            is_local_reference: direct_url
                .as_deref()
                .is_some_and(|u| !u.starts_with("http://") && !u.starts_with("https://")),
            direct_url,
            custom_title: title,
        });
        if out.len() > MAX_PLAYLIST_TRACKS {
            break;
        }
    }
    Some(out)
}

/// Parses JSON / M3U / CSV / plain-text playlist inputs 1:1 with `UniversalPlaylistParser`.
pub struct UniversalPlaylistParser;

impl UniversalPlaylistParser {
    pub fn parse(text: &str) -> Result<Vec<ImportedTrack>> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        if let Some(tracks) = Self::parse_json(trimmed) {
            return Self::check_limit(tracks);
        }

        if trimmed
            .lines()
            .any(|l| l.trim().starts_with("#EXTM3U") || l.trim().starts_with("#EXTINF:"))
        {
            return Self::check_limit(Self::parse_m3u(trimmed));
        }

        if let Some(tracks) = parse_csv_tracks(trimmed) {
            return Self::check_limit(tracks);
        }

        let mut plain = Vec::new();
        for line in trimmed.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            if let Some(vid) = extract_youtube_video_id(l) {
                plain.push(ImportedTrack {
                    title: String::new(),
                    artist: String::new(),
                    video_id: Some(vid),
                    direct_url: None,
                    is_local_reference: false,
                    custom_title: None,
                });
            } else if looks_like_direct_ref(l) {
                plain.push(ImportedTrack {
                    title: reference_title(l),
                    artist: String::new(),
                    video_id: None,
                    is_local_reference: !l.starts_with("http://") && !l.starts_with("https://"),
                    direct_url: Some(l.to_string()),
                    custom_title: None,
                });
            } else {
                let (artist, title) = split_artist_and_title(l);
                if !title.is_empty() {
                    plain.push(ImportedTrack {
                        title: title.clone(),
                        artist,
                        video_id: None,
                        direct_url: None,
                        is_local_reference: false,
                        custom_title: Some(title),
                    });
                }
            }
        }
        Self::check_limit(plain)
    }

    fn check_limit(tracks: Vec<ImportedTrack>) -> Result<Vec<ImportedTrack>> {
        if tracks.len() > MAX_PLAYLIST_TRACKS {
            return Err(import_err(
                ImportErrorKey::TooManyTracks,
                format!("Playlist exceeds maximum of {MAX_PLAYLIST_TRACKS} tracks"),
            ));
        }
        Ok(tracks)
    }

    fn parse_json(text: &str) -> Option<Vec<ImportedTrack>> {
        let root: Value = serde_json::from_str(text).ok()?;
        let items = match &root {
            Value::Array(arr) => arr.as_slice(),
            Value::Object(obj) => obj
                .get("tracks")
                .or_else(|| obj.get("songs"))
                .or_else(|| obj.get("items"))
                .or_else(|| obj.get("data"))
                .and_then(|v| v.as_array())
                .map(Vec::as_slice)?,
            _ => return None,
        };
        let mut tracks = Vec::new();
        for el in items {
            let Some(obj) = el.as_object() else {
                if !el.is_null() && tracks.is_empty() {
                    return None;
                }
                continue;
            };
            let title = [
                "title",
                "name",
                "trackName",
                "track_name",
                "song",
                "songTitle",
            ]
            .iter()
            .find_map(|k| {
                obj.get(*k)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
            });
            let artist = [
                "artist",
                "artistName",
                "artist_name",
                "artists",
                "creator",
                "author",
            ]
            .iter()
            .find_map(|k| match obj.get(*k)? {
                Value::Array(arr) => {
                    let names: Vec<String> = arr
                        .iter()
                        .filter_map(|item| {
                            item.get("name")
                                .and_then(|v| v.as_str())
                                .or_else(|| item.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(ToString::to_string)
                        })
                        .collect();
                    (!names.is_empty()).then(|| names.join(", "))
                }
                Value::String(s) => {
                    let t = s.trim();
                    (!t.is_empty()).then(|| t.to_string())
                }
                _ => None,
            })
            .unwrap_or_default();
            let raw_ref = [
                "videoId",
                "video_id",
                "youtubeId",
                "youtube_id",
                "url",
                "uri",
                "link",
            ]
            .iter()
            .find_map(|k| {
                obj.get(*k)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            });
            let video_id = raw_ref.and_then(extract_youtube_video_id);
            let direct_url = raw_ref
                .filter(|r| video_id.is_none() && looks_like_direct_ref(r))
                .map(ToString::to_string);
            if title.is_none() && video_id.is_none() && direct_url.is_none() {
                continue;
            }
            tracks.push(ImportedTrack {
                title: title.clone().unwrap_or_default(),
                artist,
                video_id,
                is_local_reference: direct_url
                    .as_deref()
                    .is_some_and(|u| !u.starts_with("http://") && !u.starts_with("https://")),
                direct_url,
                custom_title: title,
            });
        }
        Some(tracks)
    }

    fn parse_m3u(text: &str) -> Vec<ImportedTrack> {
        let mut results = Vec::new();
        let mut pending: Option<(String, String)> = None;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(after) = line.strip_prefix("#EXTINF:") {
                let label = after.split_once(',').map(|(_, l)| l).unwrap_or("").trim();
                if !label.is_empty() {
                    pending = Some(
                        split_artist_and_title_on(label, " - ")
                            .unwrap_or_else(|| split_artist_and_title(label)),
                    );
                }
                continue;
            }
            if line.starts_with('#') {
                continue;
            }
            let video_id = extract_youtube_video_id(line);
            let is_direct = video_id.is_none();
            let (artist, title, custom_title) = if let Some((pa, pt)) = pending.take() {
                (pa, pt.clone(), Some(pt))
            } else if video_id.is_some() {
                (String::new(), String::new(), None)
            } else {
                (String::new(), reference_title(line), None)
            };
            results.push(ImportedTrack {
                title,
                artist,
                video_id,
                direct_url: is_direct.then(|| line.to_string()),
                is_local_reference: is_direct
                    && !line.starts_with("http://")
                    && !line.starts_with("https://"),
                custom_title,
            });
        }
        results
    }
}

/// Generates Spotify's WebPlayer TOTP (v61, 30-second window) matching `meow.nyx.spotlib.Totp`.
pub fn generate_spotify_totp(now_epoch_ms: u64) -> String {
    const SECRET: &str = ",7/*F(\"rLJ2oxaKL^f+E1xvP@N";
    const PERIOD_MS: u64 = 30_000;
    let raw: String = SECRET
        .bytes()
        .enumerate()
        .map(|(i, b)| char::from(b ^ ((i % 33 + 9) as u8)))
        .map(|c| (c as u8).to_string())
        .collect();
    let counter = (now_epoch_ms / PERIOD_MS).to_be_bytes();
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(raw.as_bytes()).expect("hmac key");
    mac.update(&counter);
    let digest = mac.finalize().into_bytes();
    let offset = usize::from(digest[19] & 0x0f);
    let binary = ((u32::from(digest[offset]) & 0x7f) << 24)
        | (u32::from(digest[offset + 1]) << 16)
        | (u32::from(digest[offset + 2]) << 8)
        | u32::from(digest[offset + 3]);
    format!("{:06}", binary % 1_000_000)
}

#[derive(Clone)]
pub struct SpotifyImporter {
    http: reqwest::Client,
    sp_dc: Option<String>,
    access_token: Option<String>,
    client_token: Option<String>,
}

impl SpotifyImporter {
    pub fn new(http: reqwest::Client, sp_dc: Option<String>) -> Self {
        Self {
            http,
            sp_dc,
            access_token: None,
            client_token: None,
        }
    }

    pub async fn ensure_auth(&mut self) -> Result<()> {
        if self.access_token.is_none() {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let code = generate_spotify_totp(now_ms);
            let url = format!(
                "https://open.spotify.com/api/token?reason=init&productType=web-player&totp={code}&totpServer={code}&totpVer=61"
            );
            let mut req = self
                .http
                .get(&url)
                .header(reqwest::header::USER_AGENT, SPOTIFY_WEB_UA)
                .header(reqwest::header::REFERER, "https://open.spotify.com/");
            if let Some(sp_dc) = &self.sp_dc {
                req = req.header(reqwest::header::COOKIE, format!("sp_dc={sp_dc}"));
            }
            let resp = req.send().await?;
            if !resp.status().is_success() {
                return Err(IntegrationsError::Auth(format!(
                    "Spotify /api/token HTTP {}",
                    resp.status()
                )));
            }
            let root: Value = resp.json().await?;
            let token = root
                .get("accessToken")
                .and_then(|v| v.as_str())
                .ok_or_else(|| IntegrationsError::Auth("Missing Spotify accessToken".into()))?;
            self.access_token = Some(token.to_string());
        }
        if self.client_token.is_none() {
            let body = json!({
                "client_data": {
                    "client_version": SPOTIFY_APP_VERSION,
                    "client_id": SPOTIFY_WEB_CLIENT_ID,
                    "js_sdk_data": {
                        "device_brand": "unknown",
                        "device_model": "unknown",
                        "os": "windows",
                        "os_version": "unknown",
                        "device_id": "00000000-0000-0000-0000-000000000001",
                        "device_type": "computer",
                    }
                }
            });
            let resp = self
                .http
                .post("https://clienttoken.spotify.com/v1/clienttoken")
                .header(reqwest::header::USER_AGENT, SPOTIFY_WEB_UA)
                .json(&body)
                .send()
                .await?;
            if resp.status().is_success() {
                let root: Value = resp.json().await?;
                if let Some(tok) = root
                    .pointer("/granted_token/token")
                    .and_then(|v| v.as_str())
                {
                    self.client_token = Some(tok.to_string());
                }
            }
        }
        Ok(())
    }

    async fn pathfinder_query(
        &mut self,
        operation: &str,
        hash: &str,
        variables: Value,
    ) -> Result<Value> {
        self.ensure_auth().await?;
        let access = self
            .access_token
            .as_deref()
            .ok_or_else(|| IntegrationsError::Auth("Spotify access token unavailable".into()))?;
        let body = json!({
            "variables": variables,
            "operationName": operation,
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": hash,
                }
            }
        });
        let mut req = self
            .http
            .post(SPOTIFY_PATHFINDER_URL)
            .header(reqwest::header::AUTHORIZATION, format!("Bearer {access}"))
            .header(reqwest::header::ACCEPT, "application/json")
            .header(reqwest::header::ORIGIN, "https://open.spotify.com")
            .header(reqwest::header::REFERER, "https://open.spotify.com/")
            .header("app-platform", "WebPlayer")
            .header("spotify-app-version", SPOTIFY_APP_VERSION)
            .header(reqwest::header::USER_AGENT, SPOTIFY_WEB_UA);
        if let Some(ct) = &self.client_token {
            req = req.header("client-token", ct);
        }
        let resp = req.json(&body).send().await?;
        if !resp.status().is_success() {
            return Err(IntegrationsError::Auth(format!(
                "Spotify Pathfinder {operation} HTTP {}",
                resp.status()
            )));
        }
        Ok(resp.json().await?)
    }

    pub async fn fetch_playlist_tracks(&mut self, playlist_id: &str) -> Result<ImportedPlaylist> {
        let mut tracks = Vec::new();
        let mut title = "Spotify Playlist".to_string();
        let mut cover_url = None;
        let mut offset = 0usize;
        loop {
            let page = self
                .pathfinder_query(
                    "fetchPlaylistContents",
                    SPOTIFY_PLAYLIST_CONTENTS_HASH,
                    json!({
                        "uri": format!("spotify:playlist:{playlist_id}"),
                        "offset": offset,
                        "limit": 50,
                        "includeEpisodeContentRatingsV2": true,
                    }),
                )
                .await?;
            if offset == 0 {
                if let Some(name) = page
                    .pointer("/data/playlistV2/name")
                    .and_then(|v| v.as_str())
                {
                    title = name.to_string();
                }
                cover_url = page
                    .pointer("/data/playlistV2/images/items/0/sources/0/url")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string);
            }
            let items = page
                .pointer("/data/playlistV2/content/items")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let total = page
                .pointer("/data/playlistV2/content/totalCount")
                .and_then(|v| v.as_u64())
                .unwrap_or(items.len() as u64) as usize;
            if items.is_empty() {
                break;
            }
            for item in &items {
                if let Some(track) = parse_spotify_track_item(item) {
                    tracks.push(track);
                }
            }
            offset += 50;
            if tracks.len() >= total || tracks.len() >= MAX_PLAYLIST_TRACKS {
                break;
            }
        }
        Ok(ImportedPlaylist {
            title,
            source: "Spotify".to_string(),
            cover_url,
            tracks,
        })
    }
}

fn parse_spotify_track_item(entry: &Value) -> Option<ImportedTrack> {
    let node = entry
        .pointer("/itemV2/data")
        .or_else(|| entry.pointer("/track/data"))
        .or_else(|| entry.get("data"))?;
    let name = node.get("name")?.as_str()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let artists: Vec<String> = node
        .pointer("/artists/items")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a.pointer("/profile/name").and_then(|n| n.as_str()))
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some(ImportedTrack {
        title: name,
        artist: artists.join(", "),
        video_id: None,
        direct_url: None,
        is_local_reference: false,
        custom_title: None,
    })
}

/// Parses Tidal embed/album/playlist HTML matching `TidalPlaylistImporter` verbatim.
pub fn parse_tidal_html(html: &str) -> Result<ImportedPlaylist> {
    if let Some(collection) = try_parse_tidal_collection_html(html)? {
        return Ok(collection);
    }

    static NEXT_DATA_RE: OnceLock<Regex> = OnceLock::new();
    let next_re = NEXT_DATA_RE.get_or_init(|| {
        Regex::new(r#"(?s)<script id="__NEXT_DATA__"[^>]*>(.*?)</script>"#)
            .expect("next data regex")
    });
    if let Some(caps) = next_re.captures(html) {
        let root: Value = serde_json::from_str(&caps[1])?;
        let track_arr = root
            .pointer("/props/pageProps/album/tracks")
            .or_else(|| root.pointer("/props/pageProps/tracks"))
            .or_else(|| root.pointer("/props/pageProps/playlist/tracks"))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut tracks = Vec::new();
        for obj in track_arr {
            let Some(title) = obj.get("title").and_then(|v| v.as_str()).map(str::trim) else {
                continue;
            };
            let artist = obj
                .pointer("/artists/0/name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            tracks.push(ImportedTrack {
                title: title.to_string(),
                artist: artist.to_string(),
                video_id: None,
                direct_url: None,
                is_local_reference: false,
                custom_title: None,
            });
        }
        if !tracks.is_empty() {
            return Ok(ImportedPlaylist {
                title: extract_og_title(html).unwrap_or_else(|| "Tidal".to_string()),
                source: "Tidal".to_string(),
                cover_url: None,
                tracks,
            });
        }
    }

    Err(import_err(
        ImportErrorKey::NoTracksRecognized,
        "No recognizable Tidal collection in HTML",
    ))
}

fn extract_og_title(html: &str) -> Option<String> {
    static OG_RE: OnceLock<Regex> = OnceLock::new();
    let re = OG_RE.get_or_init(|| {
        Regex::new(r#"(?i)<meta\s+property="og:title"\s+content="([^"]+)""#).expect("og regex")
    });
    re.captures(html)
        .map(|c| c[1].trim().to_string())
        .filter(|s| !s.is_empty())
}

fn extract_tidal_embed_metadata(html: &str) -> Result<Option<Value>> {
    static ASSIGN_RE: OnceLock<Regex> = OnceLock::new();
    let re = ASSIGN_RE.get_or_init(|| {
        Regex::new(r"window\.tidalMediaSessionMetadata\s*=\s*").expect("assign regex")
    });
    let Some(mat) = re.find(html) else {
        return Ok(None);
    };
    let rest = &html[mat.end()..];
    if !rest.starts_with('{') {
        return Err(import_err(
            ImportErrorKey::NoTracksRecognized,
            "Invalid tidalMediaSessionMetadata object",
        ));
    }
    let mut depth = 0i32;
    let mut quoted = false;
    let mut escaped = false;
    for (idx, ch) in rest.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
        } else {
            match ch {
                '"' => quoted = true,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let json_str = &rest[..=idx];
                        let parsed: Value = serde_json::from_str(json_str)?;
                        return Ok(Some(parsed));
                    }
                }
                _ => {}
            }
        }
    }
    Err(import_err(
        ImportErrorKey::NoTracksRecognized,
        "Unterminated tidalMediaSessionMetadata JSON",
    ))
}

fn try_parse_tidal_collection_html(html: &str) -> Result<Option<ImportedPlaylist>> {
    let Some(metadata) = extract_tidal_embed_metadata(html)? else {
        return Ok(None);
    };
    let Some(meta_obj) = metadata.as_object() else {
        return Err(import_err(
            ImportErrorKey::NoTracksRecognized,
            "Metadata is not a JSON object",
        ));
    };
    static LIST_RE: OnceLock<Regex> = OnceLock::new();
    static ENTRY_RE: OnceLock<Regex> = OnceLock::new();
    static CLOSE_RE: OnceLock<Regex> = OnceLock::new();
    static H1_RE: OnceLock<Regex> = OnceLock::new();

    let list_re = LIST_RE.get_or_init(|| {
        Regex::new(r"(?s)<media-item-list\b[^>]*>(.*?)</media-item-list\s*>").expect("list regex")
    });
    let entry_re = ENTRY_RE.get_or_init(|| Regex::new(r"<list-item\b([^>]*)>").expect("item re"));
    let close_re = CLOSE_RE.get_or_init(|| Regex::new(r"</list-item\s*>").expect("close re"));
    let h1_re = H1_RE.get_or_init(|| Regex::new(r"(?s)<h1\b[^>]*>(.*?)</h1\s*>").expect("h1 re"));

    let mut list_matches = list_re.captures_iter(html);
    let Some(first_list) = list_matches.next() else {
        return Err(import_err(
            ImportErrorKey::NoTracksRecognized,
            "Missing <media-item-list>",
        ));
    };
    if list_matches.next().is_some() {
        return Err(import_err(
            ImportErrorKey::NoTracksRecognized,
            "Ambiguous multiple <media-item-list> elements",
        ));
    }
    let list_body = &first_list[1];
    let entries: Vec<_> = entry_re.captures_iter(list_body).collect();
    if entries.len() >= TIDAL_EMBED_TRACK_LIMIT {
        return Err(import_err(
            ImportErrorKey::IncompleteSource,
            "Tidal embed hit 50-track truncation limit",
        ));
    }
    let close_count = close_re.find_iter(list_body).count();
    if entries.is_empty() || close_count != entries.len() {
        return Err(import_err(
            ImportErrorKey::IncompleteSource,
            "Malformed or empty <list-item> sequence",
        ));
    }

    let mut ids = Vec::with_capacity(entries.len());
    for caps in &entries {
        let fragment = format!("<entry {}/>", &caps[1]);
        let (product_type, product_id) = parse_list_item_attrs(&fragment)?;
        if product_type.as_deref() != Some("track") {
            return Err(import_err(
                ImportErrorKey::UnsupportedPlaylistEntries,
                "Non-track item inside Tidal playlist",
            ));
        }
        let pid = product_id
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            .ok_or_else(|| import_err(ImportErrorKey::IncompleteSource, "Invalid product-id"))?;
        ids.push(pid);
    }

    let meta_keys: HashSet<&str> = meta_obj.keys().map(String::as_str).collect();
    let id_set: HashSet<&str> = ids.iter().map(String::as_str).collect();
    if meta_keys != id_set {
        return Err(import_err(
            ImportErrorKey::IncompleteSource,
            "Tidal embed metadata keys do not match visible tracks",
        ));
    }

    let mut tracks = Vec::with_capacity(ids.len());
    for id in &ids {
        let item = meta_obj
            .get(id)
            .and_then(|v| v.as_object())
            .ok_or_else(|| import_err(ImportErrorKey::IncompleteSource, "Missing track meta"))?;
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| import_err(ImportErrorKey::IncompleteSource, "Missing track title"))?
            .to_string();
        let artist = item
            .get("artist")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        tracks.push(ImportedTrack {
            title,
            artist,
            video_id: None,
            direct_url: None,
            is_local_reference: false,
            custom_title: None,
        });
    }

    let mut h1_iter = h1_re.captures_iter(html);
    let Some(h1_cap) = h1_iter.next() else {
        return Err(import_err(
            ImportErrorKey::NoTracksRecognized,
            "Missing collection heading",
        ));
    };
    if h1_iter.next().is_some() {
        return Err(import_err(
            ImportErrorKey::NoTracksRecognized,
            "Multiple <h1> headings",
        ));
    }
    let heading_xml = format!("<h1>{}</h1>", &h1_cap[1]);
    let title = extract_xml_text(&heading_xml)?.trim().to_string();
    if title.is_empty() {
        return Err(import_err(
            ImportErrorKey::NoTracksRecognized,
            "Empty Tidal heading",
        ));
    }
    Ok(Some(ImportedPlaylist {
        title,
        source: "Tidal".to_string(),
        cover_url: None,
        tracks,
    }))
}

fn parse_list_item_attrs(fragment: &str) -> Result<(Option<String>, Option<String>)> {
    let mut reader = Reader::from_str(fragment);
    let mut buf = Vec::new();
    let mut ptype = None;
    let mut pid = None;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                for attr in e.attributes().flatten() {
                    let key = attr.key.as_ref();
                    let val = attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(|e| import_err(ImportErrorKey::IncompleteSource, e.to_string()))?
                        .into_owned();
                    if key == "product-type" {
                        ptype = Some(val);
                    } else if key == "product-id" {
                        pid = Some(val);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(import_err(ImportErrorKey::IncompleteSource, e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok((ptype, pid))
}

fn extract_xml_text(xml: &str) -> Result<String> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut out = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Text(t)) => {
                out.push_str(
                    &quick_xml::escape::unescape(&t).map_err(|e| {
                        import_err(ImportErrorKey::NoTracksRecognized, e.to_string())
                    })?,
                );
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(import_err(
                    ImportErrorKey::NoTracksRecognized,
                    e.to_string(),
                ));
            }
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

#[derive(Clone)]
pub struct DeezerImporter {
    http: reqwest::Client,
    access_token: Option<String>,
}

impl DeezerImporter {
    pub fn new(http: reqwest::Client, access_token: Option<String>) -> Self {
        Self { http, access_token }
    }

    pub async fn fetch_public_playlist(&self, playlist_id: &str) -> Result<ImportedPlaylist> {
        let url = format!("https://api.deezer.com/playlist/{playlist_id}");
        let resp = self.http.get(&url).send().await?;
        if !resp.status().is_success() {
            return Err(import_err(
                ImportErrorKey::Generic,
                format!("Deezer API HTTP {}", resp.status()),
            ));
        }
        let root: Value = resp.json().await?;
        let title = root
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Deezer Playlist")
            .to_string();
        let cover_url = root
            .get("picture_medium")
            .or_else(|| root.get("picture"))
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let tracks = root
            .pointer("/tracks/data")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| {
                        let name = t.get("title")?.as_str()?.trim().to_string();
                        let artist = t
                            .pointer("/artist/name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        Some(ImportedTrack {
                            title: name,
                            artist,
                            video_id: None,
                            direct_url: None,
                            is_local_reference: false,
                            custom_title: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(ImportedPlaylist {
            title,
            source: "Deezer".to_string(),
            cover_url,
            tracks,
        })
    }

    pub async fn list_user_playlists(&self) -> Result<Vec<ProviderPlaylistMeta>> {
        let token = self
            .access_token
            .as_deref()
            .ok_or_else(|| import_err(ImportErrorKey::AuthRequired, "Sign in to Deezer first"))?;
        let url = format!(
            "https://api.deezer.com/user/me/playlists?access_token={}",
            urlencoding::encode(token)
        );
        let root: Value = self.http.get(&url).send().await?.json().await?;
        let mut out = vec![ProviderPlaylistMeta {
            id: "liked".to_string(),
            name: "Liked Songs".to_string(),
            owner: None,
            image_url: None,
            track_count: 0,
            is_liked_songs: true,
        }];
        if let Some(arr) = root.get("data").and_then(|v| v.as_array()) {
            for item in arr {
                let Some(id) = item
                    .get("id")
                    .and_then(|v| v.as_str().or_else(|| v.as_i64().map(|_| "")))
                    .map(|_| {
                        item.get("id")
                            .map(|v| match v {
                                Value::String(s) => s.clone(),
                                other => other.to_string(),
                            })
                            .unwrap_or_default()
                    })
                else {
                    continue;
                };
                if let Some(name) = item.get("title").and_then(|v| v.as_str()) {
                    out.push(ProviderPlaylistMeta {
                        id,
                        name: name.to_string(),
                        owner: None,
                        image_url: item
                            .get("picture_medium")
                            .and_then(|v| v.as_str())
                            .map(ToString::to_string),
                        track_count: item.get("nb_tracks").and_then(|v| v.as_u64()).unwrap_or(0)
                            as usize,
                        is_liked_songs: false,
                    });
                }
            }
        }
        Ok(out)
    }
}

#[derive(Clone)]
pub struct AppleMusicImporter {
    http: reqwest::Client,
}

impl AppleMusicImporter {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn fetch_public_playlist(&self, url: &str) -> Result<ImportedPlaylist> {
        let html = self.http.get(url).send().await?.text().await?;
        parse_apple_music_html(&html)
    }
}

pub fn parse_apple_music_html(html: &str) -> Result<ImportedPlaylist> {
    static SERIALIZED_RE: OnceLock<Regex> = OnceLock::new();
    let re = SERIALIZED_RE.get_or_init(|| {
        Regex::new(r#"(?s)<script[^>]*id="serialized-server-data"[^>]*>(.*?)</script>"#)
            .expect("apple serialized regex")
    });
    let title = extract_og_title(html).unwrap_or_else(|| "Apple Music Playlist".to_string());
    let mut tracks = Vec::new();
    if let Some(caps) = re.captures(html)
        && let Ok(val) = serde_json::from_str::<Value>(&caps[1])
    {
        collect_apple_tracks(&val, &mut tracks);
    }
    if tracks.is_empty() {
        return Err(import_err(
            ImportErrorKey::NoTracksRecognized,
            "No tracks found in Apple Music page",
        ));
    }
    Ok(ImportedPlaylist {
        title,
        source: "Apple Music".to_string(),
        cover_url: None,
        tracks,
    })
}

fn collect_apple_tracks(val: &Value, out: &mut Vec<ImportedTrack>) {
    match val {
        Value::Object(obj) => {
            if let (Some(t), Some(a)) = (
                obj.get("title").and_then(|v| v.as_str()),
                obj.get("artistName").and_then(|v| v.as_str()),
            ) {
                out.push(ImportedTrack {
                    title: t.trim().to_string(),
                    artist: a.trim().to_string(),
                    video_id: None,
                    direct_url: None,
                    is_local_reference: false,
                    custom_title: None,
                });
            } else {
                for v in obj.values() {
                    collect_apple_tracks(v, out);
                }
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_apple_tracks(v, out);
            }
        }
        _ => {}
    }
}

#[derive(Clone)]
pub struct AmazonMusicImporter {
    http: reqwest::Client,
    cookies: Option<String>,
    marketplace_host: String,
}

impl AmazonMusicImporter {
    pub fn new(http: reqwest::Client, cookies: Option<String>, host: &str) -> Result<Self> {
        if !AMAZON_MARKETPLACE_HOSTS.contains(&host) {
            return Err(import_err(
                ImportErrorKey::UnsupportedUrl,
                "Unsupported Amazon Music marketplace host",
            ));
        }
        Ok(Self {
            http,
            cookies,
            marketplace_host: host.to_string(),
        })
    }

    pub async fn list_playlists(&self) -> Result<Vec<ProviderPlaylistMeta>> {
        let cookies = self
            .cookies
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                import_err(
                    ImportErrorKey::AuthRequired,
                    "Sign in to Amazon Music first",
                )
            })?;
        let url = format!(
            "https://{}/api/library/playlists?adjustedTracks=true&maxResults=500&sortColumn=default&sortDirection=ASC",
            self.marketplace_host
        );
        let resp = self
            .http
            .get(&url)
            .header(reqwest::header::COOKIE, cookies)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(import_err(
                ImportErrorKey::Generic,
                format!("Amazon Music HTTP {}", resp.status()),
            ));
        }
        let root: Value = resp.json().await?;
        let mut out = vec![ProviderPlaylistMeta {
            id: "liked".to_string(),
            name: "Liked Songs".to_string(),
            owner: None,
            image_url: None,
            track_count: 0,
            is_liked_songs: true,
        }];
        if let Some(arr) = root.get("playlists").and_then(|v| v.as_array()) {
            for item in arr {
                if let (Some(id), Some(title)) = (
                    item.get("playlistId").and_then(|v| v.as_str()),
                    item.get("title").and_then(|v| v.as_str()),
                ) {
                    out.push(ProviderPlaylistMeta {
                        id: id.to_string(),
                        name: title.to_string(),
                        owner: None,
                        image_url: item
                            .get("imageUrl")
                            .and_then(|v| v.as_str())
                            .map(ToString::to_string),
                        track_count: item.get("trackCount").and_then(|v| v.as_u64()).unwrap_or(0)
                            as usize,
                        is_liked_songs: false,
                    });
                }
            }
        }
        Ok(out)
    }
}

/// Resolves imported track metadata into concrete YouTube `video_id` matches using `YouTubeRepository`.
pub async fn resolve_tracks_to_youtube(
    repo: &YouTubeRepository,
    tracks: &[ImportedTrack],
) -> Vec<(ImportedTrack, Option<SongItem>)> {
    let mut out = Vec::with_capacity(tracks.len());
    let mut cache: HashMap<String, Option<SongItem>> = HashMap::new();
    for track in tracks {
        if track.video_id.is_some() {
            out.push((track.clone(), None));
            continue;
        }
        let query = if track.artist.is_empty() {
            track.title.clone()
        } else {
            format!("{} {}", track.artist, track.title)
        };
        if query.trim().is_empty() {
            out.push((track.clone(), None));
            continue;
        }
        if let Some(cached) = cache.get(&query) {
            out.push((track.clone(), cached.clone()));
            continue;
        }
        let matched = repo
            .search_filtered(&query, SearchFilter::Song)
            .await
            .ok()
            .and_then(|page| {
                page.sections
                    .into_iter()
                    .flat_map(|s| s.items)
                    .find_map(|item| match item {
                        metrolist_innertube::YTItem::Song(song) => Some(song),
                        _ => None,
                    })
            });
        cache.insert(query, matched.clone());
        out.push((track.clone(), matched));
    }
    out
}
