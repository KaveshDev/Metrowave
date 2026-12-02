use metrolist_innertube::{InnerTubeClient, YouTubeClient};
use metrolist_settings::LyricsProvider;
use regex::Regex;
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::Value;

use crate::error::Result;
use crate::models::{LyricsTimingKind, LyricsWithProvider};
use crate::parser::{MlxBuilder, MlxParser, lrc_to_mlx, lyrics_timing_kind, parse_ttml_to_mlx};

const MAX_LYRICS_RESPONSE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct LyricsRequest<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub duration_ms: Option<i64>,
    pub album: Option<&'a str>,
    pub video_id: Option<&'a str>,
    pub provider: LyricsProvider,
    pub is_video_context: bool,
}

/// Multi-provider lyrics client supporting BetterLyrics, Unison, LrcLib, lrc.red,
/// SimpMusic, KuGou, Paxsenix, YouTube Music, and YouTube Subtitles.
pub struct LyricsClient {
    http: Client,
    innertube: Option<InnerTubeClient>,
}

impl LyricsClient {
    pub fn new(http: Client, innertube: Option<InnerTubeClient>) -> Self {
        Self { http, innertube }
    }

    pub async fn get_lyrics(
        &self,
        req: &LyricsRequest<'_>,
        provider_order: &[LyricsProvider],
        prefer_word_synced: bool,
    ) -> Result<Option<LyricsWithProvider>> {
        if req.provider != LyricsProvider::AUTO {
            return self.fetch_single(req, req.provider).await;
        }
        let target_timing = if prefer_word_synced {
            LyricsTimingKind::WordSynced
        } else {
            LyricsTimingKind::LineSynced
        };

        let mut best: Option<LyricsWithProvider> = None;
        let mut best_timing = LyricsTimingKind::Plain;

        for &candidate in provider_order {
            if matches!(
                candidate,
                LyricsProvider::AUTO | LyricsProvider::USER | LyricsProvider::LYPRIO
            ) {
                continue;
            }
            if let Ok(Some(res)) = self.fetch_single(req, candidate).await {
                let doc = MlxParser::parse(&res.lyrics);
                if doc.lines.is_empty() {
                    continue;
                }
                let kind = lyrics_timing_kind(&doc.lines);
                if best.is_none() || kind > best_timing {
                    best = Some(res);
                    best_timing = kind;
                }
                if kind >= target_timing {
                    break;
                }
            }
        }
        Ok(best)
    }

    async fn fetch_single(
        &self,
        req: &LyricsRequest<'_>,
        provider: LyricsProvider,
    ) -> Result<Option<LyricsWithProvider>> {
        let name = provider.as_str();
        let raw = match provider {
            LyricsProvider::BETTERLYRICS => {
                fetch_better_lyrics(
                    &self.http,
                    req.title,
                    req.artist,
                    req.duration_ms,
                    req.album,
                )
                .await
            }
            LyricsProvider::UNISON => {
                fetch_unison_lyrics(
                    &self.http,
                    req.title,
                    req.artist,
                    req.duration_ms,
                    req.album,
                    req.video_id,
                    req.is_video_context,
                )
                .await
            }
            LyricsProvider::LRCLIB => {
                fetch_lrclib_lyrics(
                    &self.http,
                    req.title,
                    req.artist,
                    req.duration_ms,
                    req.album,
                )
                .await
            }
            LyricsProvider::LRCRED => {
                fetch_lrcred_lyrics(
                    &self.http,
                    req.title,
                    req.artist,
                    req.duration_ms,
                    req.album,
                    req.video_id,
                )
                .await
            }
            LyricsProvider::SIMPMUSIC => {
                if let Some(vid) = req.video_id {
                    fetch_simpmusic_lyrics(&self.http, vid, req.duration_ms).await
                } else {
                    Ok(None)
                }
            }
            LyricsProvider::KUGOU => {
                fetch_kugou_lyrics(
                    &self.http,
                    req.title,
                    req.artist,
                    req.duration_ms,
                    req.album,
                )
                .await
            }
            LyricsProvider::PAXSENIX => {
                fetch_paxsenix_lyrics(
                    &self.http,
                    req.title,
                    req.artist,
                    req.duration_ms,
                    req.album,
                )
                .await
            }
            LyricsProvider::YOUTUBE => {
                if let (Some(it), Some(vid)) = (&self.innertube, req.video_id) {
                    fetch_youtube_music_lyrics(it, vid).await
                } else {
                    Ok(None)
                }
            }
            LyricsProvider::YOUTUBESUBTITLE => {
                if let (Some(it), Some(vid)) = (&self.innertube, req.video_id) {
                    fetch_youtube_subtitle_lyrics(&self.http, it, vid).await
                } else {
                    Ok(None)
                }
            }
            LyricsProvider::AUTO | LyricsProvider::USER | LyricsProvider::LYPRIO => Ok(None),
        }?;

        Ok(raw.map(|lyrics| LyricsWithProvider {
            lyrics,
            provider: name.to_string(),
            is_complete: true,
        }))
    }
}

async fn get_bounded_text(
    http: &Client,
    url: &str,
    query: &[(&str, String)],
    headers: &[(&str, &str)],
) -> Result<Option<String>> {
    let full_url = if query.is_empty() {
        url.to_string()
    } else {
        let sep = if url.contains('?') { '&' } else { '?' };
        let qs: Vec<String> = query
            .iter()
            .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
            .collect();
        format!("{url}{sep}{}", qs.join("&"))
    };
    let mut builder = http.get(&full_url);
    for &(k, v) in headers {
        builder = builder.header(k, v);
    }
    let resp = builder.send().await?;
    if matches!(
        resp.status(),
        StatusCode::NOT_FOUND | StatusCode::NO_CONTENT | StatusCode::BAD_REQUEST
    ) {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Ok(None);
    }
    if let Some(len) = resp.content_length()
        && len as usize > MAX_LYRICS_RESPONSE_BYTES
    {
        return Ok(None);
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_LYRICS_RESPONSE_BYTES {
        return Ok(None);
    }
    Ok(String::from_utf8(bytes.to_vec()).ok())
}

#[derive(Deserialize)]
struct BetterLyricsResp {
    ttml: String,
}

pub async fn fetch_better_lyrics(
    http: &Client,
    title: &str,
    artist: &str,
    duration_ms: Option<i64>,
    album: Option<&str>,
) -> Result<Option<String>> {
    for al in [album.filter(|s| !s.trim().is_empty()), None] {
        let mut q = vec![("s", title.to_string()), ("a", artist.to_string())];
        if let Some(d) = duration_ms.filter(|&d| d > 0) {
            q.push(("d", (d / 1000).to_string()));
        }
        if let Some(al_val) = al {
            q.push(("al", al_val.to_string()));
        }
        if let Some(body) = get_bounded_text(
            http,
            "https://lyrics-api.boidu.dev/getLyrics",
            &q,
            &[("Accept", "application/json")],
        )
        .await?
            && let Ok(parsed) = serde_json::from_str::<BetterLyricsResp>(&body)
            && !parsed.ttml.trim().is_empty()
        {
            return parse_ttml_to_mlx(
                &parsed.ttml,
                Some(title),
                Some(artist),
                "BetterLyrics",
                false,
                None,
                None,
                None,
            )
            .map(Some);
        }
        if al.is_none() {
            break;
        }
    }
    Ok(None)
}

#[derive(Deserialize)]
struct UnisonResp {
    success: bool,
    data: Option<UnisonData>,
    submitter: Option<UnisonSubmitter>,
    #[serde(rename = "videoId")]
    video_id: Option<String>,
}

#[derive(Deserialize)]
struct UnisonData {
    lyrics: Option<String>,
    format: Option<String>,
    submitter: Option<UnisonSubmitter>,
    #[serde(rename = "videoId")]
    video_id: Option<String>,
}

#[derive(Deserialize)]
struct UnisonSubmitter {
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    #[serde(rename = "keyId")]
    key_id: Option<String>,
}

pub async fn fetch_unison_lyrics(
    http: &Client,
    title: &str,
    artist: &str,
    duration_ms: Option<i64>,
    album: Option<&str>,
    video_id: Option<&str>,
    is_video_context: bool,
) -> Result<Option<String>> {
    let mut queries = Vec::new();
    if let Some(vid) = video_id.filter(|v| !v.is_empty()) {
        queries.push((vec![("v", vid.to_string())], is_video_context));
    }
    if !title.is_empty() {
        let mut q = vec![("song", title.to_string())];
        if !artist.is_empty() {
            q.push(("artist", artist.to_string()));
        }
        if let Some(al) = album.filter(|a| !a.is_empty()) {
            q.push(("album", al.to_string()));
        }
        if let Some(d) = duration_ms.filter(|&d| d > 0) {
            q.push(("duration", (d / 1000).to_string()));
        }
        queries.push((q, false));
    }

    for (q, ignore_retime) in queries {
        if let Some(body) = get_bounded_text(
            http,
            "https://unison.boidu.dev/lyrics",
            &q,
            &[("Accept", "application/json")],
        )
        .await?
            && let Ok(parsed) = serde_json::from_str::<UnisonResp>(&body)
            && parsed.success
            && let Some(data) = parsed.data
            && let Some(raw) = data.lyrics.filter(|l| !l.trim().is_empty())
        {
            let sub = data.submitter.as_ref().or(parsed.submitter.as_ref());
            let src_id = data
                .video_id
                .or(parsed.video_id)
                .or_else(|| video_id.map(str::to_string));
            let fmt = data.format.as_deref().unwrap_or("").to_ascii_lowercase();
            let mlx = match fmt.as_str() {
                "ttml" => parse_ttml_to_mlx(
                    &raw,
                    Some(title),
                    Some(artist),
                    "Unison",
                    ignore_retime,
                    src_id.as_deref(),
                    sub.and_then(|s| s.display_name.as_deref()),
                    sub.and_then(|s| s.key_id.as_deref()),
                )?,
                "lrc" => lrc_to_mlx(&raw, Some(title), Some(artist), "Unison"),
                _ => raw,
            };
            return Ok(Some(mlx));
        }
    }
    Ok(None)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibItem {
    id: i64,
    #[allow(dead_code)]
    name: String,
    #[allow(dead_code)]
    artist_name: String,
    duration: f32,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

pub async fn fetch_lrclib_lyrics(
    http: &Client,
    title: &str,
    artist: &str,
    duration_ms: Option<i64>,
    album: Option<&str>,
) -> Result<Option<String>> {
    let mut q = vec![("track_name", title.to_string())];
    if !artist.is_empty() {
        q.push(("artist_name", artist.to_string()));
    }
    if let Some(al) = album.filter(|a| !a.trim().is_empty()) {
        q.push(("album_name", al.trim().to_string()));
    }
    if let Some(d) = duration_ms.filter(|&d| d > 0) {
        q.push(("duration", (d / 1000).to_string()));
    }
    let Some(body) = get_bounded_text(http, "https://lrclib.net/api/search", &q, &[]).await? else {
        return Ok(None);
    };
    let Ok(mut candidates) = serde_json::from_str::<Vec<LrcLibItem>>(&body) else {
        return Ok(None);
    };
    if let Some(d) = duration_ms.filter(|&d| d > 0) {
        let target_s = d as f32 / 1000.0;
        candidates.retain(|c| (c.duration - target_s).abs() <= 10.0 || c.duration <= 0.0);
        candidates.sort_by(|a, b| {
            (a.duration - target_s)
                .abs()
                .total_cmp(&(b.duration - target_s).abs())
        });
    }
    for cand in candidates {
        if let Some(synced) = cand.synced_lyrics.filter(|s| !s.trim().is_empty()) {
            return Ok(Some(lrc_to_mlx(
                &synced,
                Some(title),
                Some(artist),
                "LrcLib",
            )));
        }
        if let Some(plain) = cand.plain_lyrics.filter(|s| !s.trim().is_empty()) {
            let mut b = MlxBuilder::new()
                .meta("LrcLib", false, Some(&cand.id.to_string()), None, None)
                .song(Some(title), Some(artist), None, &[]);
            for line in plain.lines().filter(|l| !l.trim().is_empty()) {
                b = b.unsynced_line(line.trim());
            }
            return Ok(Some(b.build()));
        }
    }
    Ok(None)
}

#[derive(Deserialize)]
struct LrcredSearchResp {
    #[serde(default)]
    results: Vec<LrcredItem>,
}

#[derive(Deserialize)]
struct LrcredItem {
    #[serde(rename = "lyricsUrl")]
    lyrics_url: Option<String>,
    duration: Option<f64>,
}

pub async fn fetch_lrcred_lyrics(
    http: &Client,
    title: &str,
    artist: &str,
    duration_ms: Option<i64>,
    album: Option<&str>,
    video_id: Option<&str>,
) -> Result<Option<String>> {
    let mut q = vec![("track", title.to_string()), ("artist", artist.to_string())];
    if let Some(al) = album.filter(|a| !a.is_empty()) {
        q.push(("album", al.to_string()));
    }
    if let Some(vid) = video_id {
        q.push(("videoId", vid.to_string()));
    }
    if let Some(d) = duration_ms.filter(|&d| d > 0) {
        q.push(("duration", (d / 1000).to_string()));
    }
    let Some(body) = get_bounded_text(http, "https://lrc.red/api/v1/search", &q, &[]).await? else {
        return Ok(None);
    };
    let Ok(mut resp) = serde_json::from_str::<LrcredSearchResp>(&body) else {
        return Ok(None);
    };
    if let Some(d) = duration_ms.filter(|&d| d > 0) {
        let target = d as f64 / 1000.0;
        resp.results.sort_by(|a, b| {
            (a.duration.unwrap_or(0.0) - target)
                .abs()
                .total_cmp(&(b.duration.unwrap_or(0.0) - target).abs())
        });
    }
    for r in resp.results {
        if let Some(url) = r.lyrics_url
            && let Some(raw) = get_bounded_text(http, &url, &[], &[]).await?
            && !raw.trim().is_empty()
        {
            return Ok(Some(lrc_to_mlx(&raw, Some(title), Some(artist), "lrc.red")));
        }
    }
    Ok(None)
}

pub async fn fetch_simpmusic_lyrics(
    http: &Client,
    video_id: &str,
    duration_ms: Option<i64>,
) -> Result<Option<String>> {
    let url = format!("https://api-lyrics.simpmusic.org/v1/{video_id}");
    let Some(body) = get_bounded_text(
        http,
        &url,
        &[],
        &[
            ("User-Agent", "SimpMusicLyrics/1.0"),
            ("Accept", "application/json"),
        ],
    )
    .await?
    else {
        return Ok(None);
    };
    let Ok(root) = serde_json::from_str::<Value>(&body) else {
        return Ok(None);
    };
    if root.get("type").and_then(Value::as_str) != Some("success") {
        return Ok(None);
    }
    let Some(arr) = root.get("data").and_then(Value::as_array) else {
        return Ok(None);
    };
    let best = if let Some(d) = duration_ms.filter(|&d| d > 0) {
        let d_sec = d / 1000;
        arr.iter().min_by_key(|item| {
            let item_d = item
                .get("durationSeconds")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            (item_d - d_sec).abs()
        })
    } else {
        arr.first()
    };
    let Some(obj) = best else {
        return Ok(None);
    };
    let raw = obj
        .get("richSyncLyrics")
        .or_else(|| obj.get("syncedLyrics"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());
    Ok(raw.map(|l| lrc_to_mlx(l, None, None, "SimpMusic")))
}

pub async fn fetch_kugou_lyrics(
    http: &Client,
    title: &str,
    artist: &str,
    duration_ms: Option<i64>,
    album: Option<&str>,
) -> Result<Option<String>> {
    let mut keyword = title.trim().to_string();
    if !artist.trim().is_empty() {
        keyword.push_str(" - ");
        keyword.push_str(artist.trim());
    }
    if let Some(al) = album.filter(|s| !s.trim().is_empty()) {
        keyword.push(' ');
        keyword.push_str(al.trim());
    }
    let mut q = vec![
        ("ver", "1".into()),
        ("man", "yes".into()),
        ("client", "pc".into()),
        ("keyword", keyword),
    ];
    if let Some(d) = duration_ms.filter(|&d| d > 0) {
        q.push(("duration", d.to_string()));
    }
    let Some(search_body) =
        get_bounded_text(http, "https://lyrics.kugou.com/search", &q, &[]).await?
    else {
        return Ok(None);
    };
    let Ok(root) = serde_json::from_str::<Value>(&search_body) else {
        return Ok(None);
    };
    let Some(cands) = root.get("candidates").and_then(Value::as_array) else {
        return Ok(None);
    };
    let Some(best) = cands.first() else {
        return Ok(None);
    };
    let Some(id) = best.get("id").and_then(Value::as_i64) else {
        return Ok(None);
    };
    let Some(access_key) = best.get("accesskey").and_then(Value::as_str) else {
        return Ok(None);
    };
    let dl_q = [
        ("fmt", "lrc".into()),
        ("charset", "utf8".into()),
        ("client", "pc".into()),
        ("ver", "1".into()),
        ("id", id.to_string()),
        ("accesskey", access_key.to_string()),
    ];
    let Some(dl_body) =
        get_bounded_text(http, "https://lyrics.kugou.com/download", &dl_q, &[]).await?
    else {
        return Ok(None);
    };
    let Ok(dl_root) = serde_json::from_str::<Value>(&dl_body) else {
        return Ok(None);
    };
    let Some(content_b64) = dl_root.get("content").and_then(Value::as_str) else {
        return Ok(None);
    };
    let Some(decoded) = decode_base64_std(content_b64) else {
        return Ok(None);
    };
    let raw = String::from_utf8_lossy(&decoded).into_owned();
    Ok(Some(lrc_to_mlx(&raw, Some(title), Some(artist), "KuGou")))
}

pub async fn fetch_paxsenix_lyrics(
    http: &Client,
    title: &str,
    artist: &str,
    _duration_ms: Option<i64>,
    _album: Option<&str>,
) -> Result<Option<String>> {
    let query = format!("{title} {artist}").trim().to_string();
    if query.is_empty() {
        return Ok(None);
    }
    let Some(body) = get_bounded_text(
        http,
        "https://lyrics.paxsenix.org/apple-music/search",
        &[("q", query)],
        &[("Accept", "application/json")],
    )
    .await?
    else {
        return Ok(None);
    };
    let Ok(arr) = serde_json::from_str::<Vec<Value>>(&body) else {
        return Ok(None);
    };
    let Some(id) = arr
        .first()
        .and_then(|v| v.get("id"))
        .and_then(Value::as_str)
    else {
        return Ok(None);
    };
    let Some(lyr_body) = get_bounded_text(
        http,
        "https://lyrics.paxsenix.org/apple-music/lyrics",
        &[("id", id.to_string())],
        &[("Accept", "application/json")],
    )
    .await?
    else {
        return Ok(None);
    };
    let Ok(lyr_val) = serde_json::from_str::<Value>(&lyr_body) else {
        return Ok(None);
    };
    if let Some(ttml) = lyr_val.get("ttmlContent").and_then(Value::as_str) {
        return parse_ttml_to_mlx(
            ttml,
            Some(title),
            Some(artist),
            "Paxsenix",
            false,
            Some(id),
            None,
            None,
        )
        .map(Some);
    }
    Ok(None)
}

pub async fn fetch_youtube_music_lyrics(
    it: &InnerTubeClient,
    video_id: &str,
) -> Result<Option<String>> {
    let next_val = it
        .next(
            &YouTubeClient::WEB_REMIX,
            Some(video_id),
            None,
            None,
            None,
            None,
            None,
        )
        .await?;
    let browse_id = metrolist_innertube::parsers::find_all_objects(&next_val, "tabRenderer")
        .into_iter()
        .find_map(|tab| {
            let endpoint = tab.get("endpoint")?;
            let pt = endpoint
                .pointer("/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
                .and_then(Value::as_str)?;
            if pt == "MUSIC_PAGE_TYPE_TRACK_LYRICS" {
                endpoint.pointer("/browseEndpoint/browseId").and_then(Value::as_str).map(str::to_string)
            } else {
                None
            }
        });
    let Some(bid) = browse_id else {
        return Ok(None);
    };
    let browse = it
        .browse(&YouTubeClient::WEB_REMIX, Some(&bid), None, None, false)
        .await?;
    let text = browse
        .pointer("/contents/sectionListRenderer/contents/0/musicDescriptionShelfRenderer/description/runs/0/text")
        .and_then(Value::as_str);
    let Some(plain) = text.filter(|s| !s.trim().is_empty()) else {
        return Ok(None);
    };
    let mut b = MlxBuilder::new().meta("YouTube Music", false, Some(video_id), None, None);
    for l in plain.lines().filter(|l| !l.trim().is_empty()) {
        b = b.unsynced_line(l.trim());
    }
    Ok(Some(b.build()))
}

pub async fn fetch_youtube_subtitle_lyrics(
    http: &Client,
    it: &InnerTubeClient,
    video_id: &str,
) -> Result<Option<String>> {
    let player_val = it
        .player(
            &YouTubeClient::WEB_REMIX,
            video_id,
            None,
            None,
            None,
            None,
            false,
        )
        .await?;
    let Some(tracks) = player_val
        .pointer("/captions/playerCaptionsTracklistRenderer/captionTracks")
        .and_then(Value::as_array)
    else {
        return Ok(None);
    };
    let Some(base_url) = tracks
        .first()
        .and_then(|t| t.get("baseUrl"))
        .and_then(Value::as_str)
    else {
        return Ok(None);
    };
    let json_url = if base_url.contains("fmt=") {
        base_url.to_string()
    } else {
        format!("{base_url}&fmt=json3")
    };
    let Some(body) = get_bounded_text(http, &json_url, &[], &[]).await? else {
        return Ok(None);
    };
    let Ok(val) = serde_json::from_str::<Value>(&body) else {
        return Ok(None);
    };
    let Some(events) = val.get("events").and_then(Value::as_array) else {
        return Ok(None);
    };
    let mut b = MlxBuilder::new().meta("YouTube Subtitle", false, Some(video_id), None, None);
    let nl_re = Regex::new(r"\s+").unwrap();
    for ev in events {
        let Some(t_ms) = ev.get("tStartMs").and_then(Value::as_i64) else {
            continue;
        };
        let Some(segs) = ev.get("segs").and_then(Value::as_array) else {
            continue;
        };
        let line: String = segs
            .iter()
            .filter_map(|s| s.get("utf8").and_then(Value::as_str))
            .collect::<String>();
        let clean = nl_re.replace_all(line.trim(), " ").into_owned();
        if !clean.is_empty() {
            let dur = ev.get("dDurationMs").and_then(Value::as_i64);
            b = b.line(t_ms, dur.map(|d| t_ms + d), None, &clean);
        }
    }
    Ok(Some(b.build()))
}

fn decode_base64_std(input: &str) -> Option<Vec<u8>> {
    let table = |c: u8| -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    };
    let clean: Vec<u8> = input
        .bytes()
        .filter(|&b| b != b'=' && !b.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    for chunk in clean.chunks(4) {
        let vals: Vec<u8> = chunk.iter().copied().map(table).collect::<Option<_>>()?;
        if vals.len() >= 2 {
            out.push((vals[0] << 2) | (vals[1] >> 4));
        }
        if vals.len() >= 3 {
            out.push((vals[1] << 4) | (vals[2] >> 2));
        }
        if vals.len() == 4 {
            out.push((vals[2] << 6) | vals[3]);
        }
    }
    Some(out)
}
