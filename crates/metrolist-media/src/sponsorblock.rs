use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use metrolist_innertube::{MUSIC_VIDEO_TYPE_PODCAST_EPISODE, SongItem};
use reqwest::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const SPONSORBLOCK_CATEGORIES: &[&str] = &["sponsor", "selfpromo", "interaction"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SponsorBlockSegment {
    pub start_ms: i64,
    pub end_ms: i64,
}

pub fn can_skip_podcast_segments(song: Option<&SongItem>, enabled: bool) -> bool {
    let Some(s) = song else {
        return false;
    };
    enabled
        && !s.is_local
        && !s.is_uploaded
        && !s.id.starts_with("local_")
        && s.music_video_type.as_deref() == Some(MUSIC_VIDEO_TYPE_PODCAST_EPISODE)
}

pub fn parse_sponsorblock_segments(body: &str, video_id: &str) -> Vec<SponsorBlockSegment> {
    let Ok(Value::Array(videos)) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(video) = videos
        .iter()
        .find(|v| v.get("videoID").and_then(Value::as_str) == Some(video_id))
    else {
        return Vec::new();
    };
    let Some(segments) = video.get("segments").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut valid: Vec<SponsorBlockSegment> = segments
        .iter()
        .filter_map(|seg| {
            let cat = seg.get("category").and_then(Value::as_str)?;
            let action = seg.get("actionType").and_then(Value::as_str)?;
            if !SPONSORBLOCK_CATEGORIES.contains(&cat) || action != "skip" {
                return None;
            }
            let range = seg.get("segment").and_then(Value::as_array)?;
            if range.len() != 2 {
                return None;
            }
            let start = range[0].as_f64()?;
            let end = range[1].as_f64()?;
            if !start.is_finite() || !end.is_finite() || start < 0.0 || end <= start {
                return None;
            }
            let start_ms = (start * 1000.0) as i64;
            let end_ms = (end * 1000.0) as i64;
            (end_ms > start_ms).then_some(SponsorBlockSegment { start_ms, end_ms })
        })
        .collect();

    valid.sort_by_key(|s| s.start_ms);

    let mut merged: Vec<SponsorBlockSegment> = Vec::new();
    for seg in valid {
        if let Some(prev) = merged.last_mut()
            && seg.start_ms <= prev.end_ms
        {
            prev.end_ms = prev.end_ms.max(seg.end_ms);
        } else {
            merged.push(seg);
        }
    }
    merged
}

pub fn skip_target_ms(
    segments: &[SponsorBlockSegment],
    position_ms: i64,
    duration_ms: i64,
) -> Option<i64> {
    segments
        .iter()
        .find(|s| {
            position_ms >= s.start_ms
                && position_ms < s.end_ms
                && (duration_ms <= 0 || s.end_ms <= duration_ms)
        })
        .map(|s| s.end_ms)
}

type SponsorBlockCache = Arc<Mutex<HashMap<String, (Instant, Vec<SponsorBlockSegment>)>>>;

#[derive(Clone)]
pub struct SponsorBlockClient {
    http: Client,
    cache: SponsorBlockCache,
}

impl Default for SponsorBlockClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SponsorBlockClient {
    pub fn new() -> Self {
        let http = metrolist_innertube::configure_http_builder(Client::builder(), false)
            .timeout(Duration::from_secs(5))
            .build()
            .expect("sponsorblock http client");
        Self {
            http,
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn segments(
        &self,
        song: Option<&SongItem>,
        enabled: bool,
    ) -> Vec<SponsorBlockSegment> {
        if !can_skip_podcast_segments(song, enabled) {
            return Vec::new();
        }
        let video_id = song.expect("checked").id.clone();
        {
            let mut guard = self.cache.lock().expect("sb cache");
            if let Some((at, segs)) = guard.get(&video_id) {
                let ttl = if segs.is_empty() {
                    Duration::from_secs(300)
                } else {
                    Duration::from_secs(3600)
                };
                if at.elapsed() < ttl {
                    return segs.clone();
                }
                guard.remove(&video_id);
            }
        }

        let mut hasher = Sha256::new();
        hasher.update(video_id.as_bytes());
        let digest = hasher.finalize();
        let prefix = format!("{:02x}{:02x}", digest[0], digest[1]);
        let url = format!(
            "https://sponsor.ajay.app/api/skipSegments/{prefix}?category=sponsor&category=selfpromo&category=interaction&actionType=skip"
        );
        let segs = match self.http.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(text) => parse_sponsorblock_segments(&text, &video_id),
                Err(_) => Vec::new(),
            },
            _ => Vec::new(),
        };

        let mut guard = self.cache.lock().expect("sb cache");
        if guard.len() >= 64
            && let Some(first_k) = guard.keys().next().cloned()
        {
            guard.remove(&first_k);
        }
        guard.insert(video_id, (Instant::now(), segs.clone()));
        segs
    }
}
