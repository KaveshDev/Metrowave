use std::collections::{BTreeMap, HashSet};

use regex::Regex;
use serde_json::{Map, Value};

use crate::models::{
    AccountInfo, AlbumItem, AlbumTiny, ArtistItem, ArtistTiny, BrowseItem, BrowsePageData, Chip,
    EpisodeItem, HomePageData, HomeSection, MUSIC_VIDEO_TYPE_UNSPECIFIED_VIDEO, PlaylistItem,
    PodcastItem, SearchSummary, SearchSummaryPage, SongItem, YTItem, YouTubeHistoryEntry,
};

trait MapPointerExt {
    fn pointer(&self, pointer: &str) -> Option<&Value>;
}

impl MapPointerExt for Map<String, Value> {
    fn pointer(&self, pointer: &str) -> Option<&Value> {
        let rest = pointer.strip_prefix('/')?;
        let mut parts = rest.split('/');
        let first = parts.next()?.replace("~1", "/").replace("~0", "~");
        let mut cur = self.get(&first)?;
        for seg in parts {
            let s = seg.replace("~1", "/").replace("~0", "~");
            cur = match cur {
                Value::Object(m) => m.get(&s)?,
                Value::Array(a) => a.get(s.parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        Some(cur)
    }
}

fn is_album_browse_id(id: &str) -> bool {
    id.starts_with("MPREb")
        || id.starts_with("FEmusic_library_privately_owned_release")
        || id.contains("release_detail")
}

fn is_editable_playlist_id(id: &str) -> bool {
    id.starts_with("PL") || id.starts_with("VLPL") || id == "LM" || id == "VLLM"
}

fn is_mix_playlist_id(id: &str) -> bool {
    let norm = id.strip_prefix("VL").unwrap_or(id);
    norm.starts_with("RD") || norm.starts_with("RDAT")
}

pub fn run_text(obj: Option<&Value>) -> Option<String> {
    let o = obj?.as_object()?;
    if let Some(simple) = o.get("simpleText").and_then(Value::as_str) {
        return Some(simple.to_string());
    }
    let runs = o.get("runs")?.as_array()?;
    let mut out = String::new();
    for run in runs {
        if let Some(t) = run.get("text").and_then(Value::as_str) {
            out.push_str(t);
        }
    }
    (!out.is_empty()).then_some(out)
}

pub fn first_run_text(val: Option<&Value>) -> Option<String> {
    let v = val?;
    if let Some(s) = v.as_str() {
        return Some(s.to_string());
    }
    let o = v.as_object()?;
    if let Some(simple) = o.get("simpleText").and_then(Value::as_str) {
        return Some(simple.to_string());
    }
    o.get("runs")?
        .as_array()?
        .first()?
        .get("text")?
        .as_str()
        .map(str::to_string)
}

pub fn text_content(val: Option<&Value>) -> Option<String> {
    let v = val?;
    if let Some(s) = v.as_str() {
        return Some(s.to_string());
    }
    run_text(Some(v))
}

fn music_thumbnail(item: &Map<String, Value>) -> Option<String> {
    for key in ["thumbnail", "thumbnailRenderer", "foregroundThumbnail"] {
        if let Some(t) = item.get(key)
            && let Some(url) = extract_last_thumbnail_url(t)
        {
            return Some(url);
        }
    }
    None
}

fn extract_music_video_type(
    item: &Map<String, Value>,
    primary_ep: Option<&Value>,
    first_col_ep: Option<&Value>,
    type_hint: Option<&str>,
) -> Option<String> {
    let overlay_ep = item
        .pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint")
        .or_else(|| {
            item.pointer("/thumbnailOverlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint")
        });
    for ep in [primary_ep, overlay_ep, first_col_ep].into_iter().flatten() {
        if let Some(mvt) = ep
            .pointer("/watchEndpoint/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType")
            .and_then(Value::as_str)
        {
            return Some(mvt.to_string());
        }
    }
    let crop = item
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnailCrop")
        .or_else(|| item.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnailCrop"))
        .and_then(Value::as_str);
    let aspect = item.get("aspectRatio").and_then(Value::as_str);
    if crop == Some("MUSIC_THUMBNAIL_CROP_RECTANGLE")
        || aspect == Some("MUSIC_TWO_ROW_ITEM_THUMBNAIL_ASPECT_RATIO_RECTANGLE_16_9")
        || type_hint.is_some_and(|t| t.eq_ignore_ascii_case("Video"))
    {
        return Some(MUSIC_VIDEO_TYPE_UNSPECIFIED_VIDEO.to_string());
    }
    None
}

fn extract_last_thumbnail_url(v: &Value) -> Option<String> {
    let thumbs = v
        .pointer("/musicThumbnailRenderer/thumbnail/thumbnails")
        .or_else(|| v.pointer("/croppedSquareThumbnailRenderer/thumbnail/thumbnails"))
        .or_else(|| v.pointer("/thumbnail/thumbnails"))
        .or_else(|| v.get("thumbnails"))
        .and_then(Value::as_array)?;
    thumbs
        .last()
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

pub fn best_channel_thumbnail_url(v: &Value) -> Option<String> {
    fn from_thumbs(el: &Value) -> Option<String> {
        el.get("thumbnails")
            .or_else(|| el.get("sources"))
            .and_then(Value::as_array)
            .and_then(|arr| arr.last())
            .and_then(|t| t.get("url"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| el.get("url").and_then(Value::as_str).map(str::to_string))
    }

    fn from_avatar_obj(el: &Value) -> Option<String> {
        from_thumbs(el)
            .or_else(|| el.get("thumbnail").and_then(from_thumbs))
            .or_else(|| el.get("musicThumbnailRenderer").and_then(from_avatar_obj))
            .or_else(|| {
                el.get("croppedSquareThumbnailRenderer")
                    .and_then(from_thumbs)
            })
            .or_else(|| el.get("avatar").and_then(from_thumbs))
            .or_else(|| el.get("image").and_then(from_thumbs))
            .or_else(|| el.get("avatarViewModel").and_then(from_thumbs))
            .or_else(|| el.get("channelAvatarViewModel").and_then(from_thumbs))
    }

    for key in [
        "channelAvatarViewModel",
        "avatarViewModel",
        "thumbnail",
        "foregroundThumbnail",
        "musicThumbnailRenderer",
        "backgroundImage",
    ] {
        if let Some(sub) = v.get(key)
            && let Some(u) = from_avatar_obj(sub)
        {
            return Some(upgrade_thumbnail_s0(&u));
        }
    }
    None
}

fn upgrade_thumbnail_s0(url: &str) -> String {
    let re = Regex::new(r"=w\d+-h\d+.*$").unwrap();
    re.replace(url, "=s0").into_owned()
}

pub fn find_all_objects<'a>(root: &'a Value, key: &str) -> Vec<&'a Map<String, Value>> {
    let mut out = Vec::new();
    fn visit<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Map<String, Value>>) {
        match v {
            Value::Object(map) => {
                if let Some(Value::Object(inner)) = map.get(key) {
                    out.push(inner);
                }
                for val in map.values() {
                    visit(val, key, out);
                }
            }
            Value::Array(arr) => {
                for val in arr {
                    visit(val, key, out);
                }
            }
            _ => {}
        }
    }
    visit(root, key, &mut out);
    out
}

pub fn find_first_object<'a>(root: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    match root {
        Value::Object(map) => {
            if let Some(Value::Object(inner)) = map.get(key) {
                return Some(inner);
            }
            for val in map.values() {
                if let Some(hit) = find_first_object(val, key) {
                    return Some(hit);
                }
            }
            None
        }
        Value::Array(arr) => {
            for val in arr {
                if let Some(hit) = find_first_object(val, key) {
                    return Some(hit);
                }
            }
            None
        }
        _ => None,
    }
}

/// Parses exact integer counts while rejecting compact metrics such as `"1.2K"`.
pub fn parse_display_count(text: Option<&str>) -> Option<i32> {
    let value = text?.trim();
    let start = value.find(|c: char| c.is_ascii_digit())?;
    let numeric: String = value[start..]
        .chars()
        .take_while(|&c| {
            c.is_ascii_digit()
                || matches!(
                    c,
                    ',' | '.' | '\'' | ' ' | '\u{00a0}' | '\u{202f}' | '\u{066c}' | '\u{2019}'
                )
        })
        .collect::<String>()
        .trim()
        .to_string();
    let suffix = &value[start + numeric.len()..];
    if !suffix.is_empty() && !suffix.chars().next().is_some_and(char::is_whitespace) {
        return None;
    }
    let unit: String = suffix
        .trim_start()
        .chars()
        .take_while(|c| !c.is_whitespace())
        .collect();
    if matches!(unit.as_str(), "K" | "k" | "M" | "m" | "B" | "b") || unit.ends_with('.') {
        return None;
    }
    let groups: Vec<&str> = numeric
        .split([
            ',', '.', '\'', ' ', '\u{00a0}', '\u{202f}', '\u{066c}', '\u{2019}',
        ])
        .filter(|g| !g.is_empty())
        .collect();
    if groups.len() > 1 {
        let standard =
            (1..=3).contains(&groups[0].len()) && groups[1..].iter().all(|g| g.len() == 3);
        let indian = (1..=2).contains(&groups[0].len())
            && groups.last().is_some_and(|g| g.len() == 3)
            && groups[1..groups.len() - 1].iter().all(|g| g.len() == 2);
        if !standard && !indian {
            return None;
        }
    }
    let digits: String = numeric.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// Extracts compact multi-locale subscriber/listener counts from display strings.
pub fn parse_audience_count(raw: Option<&str>) -> Option<String> {
    let raw_trimmed = raw?.trim();
    if raw_trimmed.is_empty() {
        return None;
    }
    let cleaned: String = raw_trimmed
        .chars()
        .filter(
            |c| !matches!(*c as u32, 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF),
        )
        .collect();
    let cleaned = cleaned.trim();
    let num_re = Regex::new(r"\d+(?:[\s.,٬٫'’]\d+)*").unwrap();
    let matches: Vec<_> = num_re.find_iter(cleaned).collect();
    if matches.len() != 1 {
        return Some(raw_trimmed.to_string());
    }
    let m = matches[0];
    let before = cleaned[..m.start()].trim_end();
    let trailing = &cleaned[m.end()..];
    let after = trailing.trim_start();
    let unit_re = Regex::new(
        r"(?i)^(?:[kmbt]|mln|mio|mil|mrd|mi|mn|milj|jt|rb|tr|тыс|млн|млрд|трлн|ألف|مليون|مليار|هزار|میلیون|میلیارد|কো|লাখ|কোটি|क॰|लाख|करोड़|ล้าน|พัน)(?:\.)?(?:$|\s|[^\p{L}\p{M}])|^[万萬亿億兆만억조](?:[人位명]|$|[^\p{L}\p{M}])",
    ).unwrap();
    let prefix_re = Regex::new(
        r"(?i)(?:mln|mio|mil|mrd|тыс|млн|млрд|трлн|ألف|مليون|مليار|هزار|میلیون|میلیارد|লাখ|কোটি|लाख|करोड़|ล้าน|พัน)$",
    ).unwrap();

    if let Some(um) = unit_re.find(after) {
        let unit = um
            .as_str()
            .trim_end_matches(|c: char| !c.is_alphanumeric() && c != '.' && c != '॰')
            .to_string();
        let ws: String = trailing.chars().take_while(|c| c.is_whitespace()).collect();
        return Some(format!("{}{}{}", m.as_str(), ws, unit));
    }
    if let Some(pm) = prefix_re.find(before) {
        return Some(cleaned[pm.start()..m.end()].to_string());
    }
    if before.is_empty() && after.is_empty() {
        return Some(m.as_str().to_string());
    }
    Some(raw_trimmed.to_string())
}

pub fn parse_duration_seconds(text: Option<&str>) -> Option<i64> {
    let raw = text?.trim();
    if raw.is_empty() || !raw.contains(':') {
        return None;
    }
    let parts: Vec<&str> = raw.split(':').collect();
    match parts.len() {
        2 => {
            let m: i64 = parts[0].trim().parse().ok()?;
            let s: i64 = parts[1].trim().parse().ok()?;
            Some(m * 60 + s)
        }
        3 => {
            let h: i64 = parts[0].trim().parse().ok()?;
            let m: i64 = parts[1].trim().parse().ok()?;
            let s: i64 = parts[2].trim().parse().ok()?;
            Some(h * 3600 + m * 60 + s)
        }
        _ => None,
    }
}

fn endpoint_browse_info(
    endpoint: Option<&Value>,
) -> (Option<String>, Option<String>, Option<String>) {
    let Some(be) = endpoint.and_then(|e| e.get("browseEndpoint")) else {
        return (None, None, None);
    };
    let browse_id = be
        .get("browseId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let params = be.get("params").and_then(Value::as_str).map(str::to_string);
    let page_type = be
        .pointer("/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
        .and_then(Value::as_str)
        .map(str::to_string);
    (browse_id, params, page_type)
}

fn watch_endpoint(endpoint: Option<&Value>) -> Option<&Map<String, Value>> {
    let e = endpoint?;
    e.get("watchEndpoint")
        .or_else(|| e.get("watchPlaylistEndpoint"))
        .and_then(Value::as_object)
}

fn is_explicit_badges(badges: Option<&Value>) -> bool {
    let Some(arr) = badges.and_then(Value::as_array) else {
        return false;
    };
    arr.iter().any(|b| {
        b.pointer("/musicInlineBadgeRenderer/icon/iconType")
            .and_then(Value::as_str)
            == Some("MUSIC_EXPLICIT_BADGE")
    })
}

fn has_podcast_episode_marker(item: &Map<String, Value>) -> bool {
    let s = serde_json::Value::Object(item.clone());
    s.pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
        .and_then(Value::as_str)
        .is_some_and(|p| p.contains("PODCAST_EPISODE") || p == "MUSIC_PAGE_TYPE_NON_MUSIC_AUDIO_TRACK_PAGE")
        || item.contains_key("playbackProgress")
}

struct ExtractedMetadata {
    artists: Vec<ArtistTiny>,
    album: Option<AlbumTiny>,
    duration: Option<i64>,
    play_count_text: Option<String>,
    podcast_id: Option<String>,
    year: Option<i32>,
    subtitle_text: String,
    count_text: Option<String>,
}

fn extract_metadata(runs: &[Value]) -> ExtractedMetadata {
    let mut artists = Vec::new();
    let mut album: Option<AlbumTiny> = None;
    let mut duration: Option<i64> = None;
    let mut play_count_text: Option<String> = None;
    let mut podcast_id: Option<String> = None;
    let mut year: Option<i32> = None;
    let mut count_text: Option<String> = None;
    let mut subtitle_parts = Vec::new();
    let mut seen_artist_ids = HashSet::new();

    for run in runs {
        let Some(txt) = run.get("text").and_then(Value::as_str) else {
            continue;
        };
        let t = txt.trim().trim_start_matches(['•', '·', ',']).trim();
        if t.is_empty() || t == "&" {
            continue;
        }
        subtitle_parts.push(t);
        if let Some(ep) = run.get("navigationEndpoint") {
            let (bid, _, pt) = endpoint_browse_info(Some(ep));
            if let Some(id) = bid {
                let pt_str = pt.as_deref().unwrap_or("");
                if pt_str == "MUSIC_PAGE_TYPE_ALBUM" || is_album_browse_id(&id) {
                    album.get_or_insert_with(|| AlbumTiny {
                        id: Some(id),
                        name: t.to_string(),
                    });
                } else if pt_str == "MUSIC_PAGE_TYPE_PODCAST_SHOW_DETAIL_PAGE"
                    || id.starts_with("MPSP")
                {
                    podcast_id = Some(id);
                } else if (pt_str == "MUSIC_PAGE_TYPE_ARTIST" || id.starts_with("UC"))
                    && seen_artist_ids.insert(format!("{id}:{t}"))
                {
                    artists.push(ArtistTiny {
                        id: Some(id),
                        name: t.to_string(),
                        thumbnail: None,
                    });
                }
            }
            continue;
        }

        if let Some(secs) = parse_duration_seconds(Some(t)) {
            duration = Some(secs);
            continue;
        }
        let low = t.to_ascii_lowercase();
        if low.contains("play") || low.contains("view") || low.contains("listen") {
            play_count_text = Some(t.to_string());
            continue;
        }
        if t.len() == 4 && t.chars().all(|c| c.is_ascii_digit()) {
            year = t.parse().ok();
            continue;
        }
        if low.contains("song") || low.contains("track") {
            count_text = Some(t.to_string());
            continue;
        }
        if artists.is_empty()
            && !matches!(
                low.as_str(),
                "song" | "video" | "album" | "single" | "ep" | "playlist" | "artist" | "podcast"
            )
        {
            artists.push(ArtistTiny {
                id: None,
                name: t.to_string(),
                thumbnail: None,
            });
        }
    }

    ExtractedMetadata {
        artists,
        album,
        duration,
        play_count_text,
        podcast_id,
        year,
        subtitle_text: subtitle_parts.join(" • "),
        count_text,
    }
}

fn check_unavailable(item: &Map<String, Value>, title: &str, duration: Option<i64>) -> bool {
    if item
        .get("musicItemRendererDisplayPolicy")
        .and_then(Value::as_str)
        != Some("MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT")
    {
        return false;
    }
    if title.trim().is_empty() {
        return true;
    }
    if duration.is_some_and(|d| d > 0) {
        return false;
    }
    let has_watch = item
        .get("onTap")
        .and_then(|e| watch_endpoint(Some(e)))
        .is_some()
        || item
            .get("navigationEndpoint")
            .and_then(|e| watch_endpoint(Some(e)))
            .is_some()
        || item
            .get("playNavigationEndpoint")
            .and_then(|e| watch_endpoint(Some(e)))
            .is_some()
        || item
            .get("overlay")
            .and_then(|o| find_first_object(o, "musicPlayButtonRenderer"))
            .and_then(|b| b.get("playNavigationEndpoint"))
            .and_then(|e| watch_endpoint(Some(e)))
            .is_some();
    !has_watch
}

pub fn parse_item(val: &Value) -> Option<YTItem> {
    let obj = val.as_object()?;
    if let Some(cat) = obj
        .get("musicCategoryListItemRenderer")
        .or_else(|| obj.get("musicNavigationButtonRenderer"))
        .and_then(Value::as_object)
    {
        let title = run_text(cat.get("buttonText"))
            .or_else(|| run_text(cat.get("text")))
            .or_else(|| run_text(cat.get("title")))?;
        let ep = cat
            .get("clickCommand")
            .or_else(|| cat.get("navigationEndpoint"))
            .or_else(|| cat.get("onTap"));
        let (bid, params, _) = endpoint_browse_info(ep);
        return bid.map(|id| {
            YTItem::Browse(BrowseItem {
                id,
                title,
                params,
                thumbnail: None,
            })
        });
    }

    let inner = obj
        .get("musicResponsiveListItemRenderer")
        .or_else(|| obj.get("musicTwoRowItemRenderer"))
        .or_else(|| obj.get("musicMultiRowListItemRenderer"))
        .and_then(Value::as_object)
        .unwrap_or(obj);

    if inner.contains_key("flexColumns") || inner.contains_key("playlistItemData") {
        parse_responsive_item(inner)
    } else {
        parse_two_row_or_multi_row_item(inner)
    }
}

fn parse_responsive_item(item: &Map<String, Value>) -> Option<YTItem> {
    let flex = item.get("flexColumns").and_then(Value::as_array);
    let title = flex
        .and_then(|cols| cols.first())
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text"))
        .and_then(|t| first_run_text(Some(t)))
        .or_else(|| {
            if item.contains_key("playlistItemData") {
                Some(String::new())
            } else {
                None
            }
        })?;

    let endpoint = item.get("navigationEndpoint").or_else(|| item.get("onTap"));
    let (browse_id, browse_params, page_type) = endpoint_browse_info(endpoint);

    let video_id = item
        .pointer("/playlistItemData/videoId")
        .and_then(Value::as_str)
        .or_else(|| watch_endpoint(endpoint).and_then(|w| w.get("videoId")).and_then(Value::as_str))
        .or_else(|| {
            item.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint")
                .and_then(|e| watch_endpoint(Some(e)))
                .and_then(|w| w.get("videoId"))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            flex.and_then(|cols| cols.first())
                .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint"))
                .and_then(|e| watch_endpoint(Some(e)))
                .and_then(|w| w.get("videoId"))
                .and_then(Value::as_str)
        })
        .map(str::to_string);

    let set_video_id = item
        .pointer("/playlistItemData/playlistSetVideoId")
        .and_then(Value::as_str)
        .or_else(|| item.get("playlistSetVideoId").and_then(Value::as_str))
        .or_else(|| {
            watch_endpoint(endpoint)
                .and_then(|w| w.get("playlistSetVideoId"))
                .and_then(Value::as_str)
        })
        .map(str::to_string);

    let thumbnail = music_thumbnail(item);
    let is_album = browse_id.as_deref().is_some_and(|id| {
        page_type.as_deref() == Some("MUSIC_PAGE_TYPE_ALBUM") || is_album_browse_id(id)
    });

    let fixed_dur = item
        .get("fixedColumns")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.pointer("/musicResponsiveListItemFixedColumnRenderer/text"))
        .and_then(|t| text_content(Some(t)))
        .and_then(|s| parse_duration_seconds(Some(&s)));

    if let Some(vid) = video_id
        && !is_album
    {
        let mut runs = Vec::new();
        if let Some(cols) = flex {
            for c in cols.iter().skip(1) {
                if let Some(arr) = c
                    .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
                    .and_then(Value::as_array)
                {
                    runs.extend(arr.iter().cloned());
                }
            }
        }
        let meta = extract_metadata(&runs);
        let duration = meta.duration.or(fixed_dur);
        let explicit = is_explicit_badges(item.get("badges"));
        let first_col_ep = flex.and_then(|cols| cols.first()).and_then(|c| {
            c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint")
        });
        let type_hint = flex
            .and_then(|cols| cols.get(1))
            .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text"))
            .and_then(Value::as_str);
        let music_video_type = extract_music_video_type(item, endpoint, first_col_ep, type_hint);

        if has_podcast_episode_marker(item) {
            return Some(YTItem::Episode(EpisodeItem {
                id: vid,
                title: title.clone(),
                thumbnail,
                author: meta.artists.into_iter().next(),
                podcast_id: meta.podcast_id,
                publish_date_text: None,
                duration,
                view_count_text: meta.play_count_text,
                description: None,
                playlist_set_video_id: set_video_id,
                subtitle: (!meta.subtitle_text.is_empty()).then_some(meta.subtitle_text),
                duration_text: None,
                playback_progress_percent: item
                    .pointer("/playbackProgress/musicPlaybackProgressRenderer/playbackProgressPercentage")
                    .and_then(Value::as_i64)
                    .map(|p| p as i32),
                playback_position_ms: watch_endpoint(endpoint)
                    .and_then(|w| w.get("startTimeSeconds"))
                    .and_then(Value::as_i64)
                    .map(|s| s * 1000),
                is_unavailable: check_unavailable(item, &title, duration),
            }));
        }

        return Some(YTItem::Song(SongItem {
            id: vid,
            title: title.clone(),
            custom_title: None,
            custom_artist: None,
            thumbnail,
            artists: meta.artists,
            album: meta.album,
            duration,
            is_explicit: explicit,
            playlist_set_video_id: set_video_id,
            endpoint_params: watch_endpoint(endpoint)
                .and_then(|w| w.get("params"))
                .and_then(Value::as_str)
                .map(str::to_string),
            library_add_token: None,
            library_remove_token: None,
            music_video_type,
            explicitness: Some(explicit),
            is_unavailable: check_unavailable(item, &title, duration),
            is_uploaded: false,
            is_local: false,
            year: meta.year,
            upload_entity_id: None,
            play_count_text: meta.play_count_text,
            is_new: false,
            podcast_id: meta.podcast_id,
        }));
    }

    let bid = browse_id?;
    let subtitle_runs = item
        .pointer("/subtitle/runs")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .or_else(|| {
            flex.and_then(|cols| cols.get(1))
                .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs"))
                .and_then(Value::as_array)
        })
        .cloned()
        .unwrap_or_default();
    let meta = extract_metadata(&subtitle_runs);
    let explicit = is_explicit_badges(item.get("badges"));

    Some(make_browse_item(
        bid,
        title,
        thumbnail,
        page_type.as_deref(),
        browse_params,
        meta,
        explicit,
    ))
}

fn parse_two_row_or_multi_row_item(item: &Map<String, Value>) -> Option<YTItem> {
    let title =
        first_run_text(item.get("title")).or_else(|| first_run_text(item.get("secondTitle")))?;
    let endpoint = item
        .get("navigationEndpoint")
        .or_else(|| item.get("onTap"))
        .or_else(|| item.get("playNavigationEndpoint"));
    let (browse_id, browse_params, page_type) = endpoint_browse_info(endpoint);
    let watch = watch_endpoint(endpoint);
    let video_id = watch
        .and_then(|w| w.get("videoId"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let set_video_id = watch
        .and_then(|w| w.get("playlistSetVideoId"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let subtitle_runs = item
        .pointer("/subtitle/runs")
        .or_else(|| item.pointer("/secondSubtitle/runs"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let meta = extract_metadata(&subtitle_runs);
    let thumbnail = music_thumbnail(item);
    let explicit = is_explicit_badges(item.get("subtitleBadges").or_else(|| item.get("badges")));

    if let Some(vid) = video_id {
        return Some(YTItem::Song(SongItem {
            id: vid,
            title: title.clone(),
            custom_title: None,
            custom_artist: None,
            thumbnail,
            artists: meta.artists,
            album: meta.album,
            duration: meta.duration,
            is_explicit: explicit,
            playlist_set_video_id: set_video_id,
            endpoint_params: watch
                .and_then(|w| w.get("params"))
                .and_then(Value::as_str)
                .map(str::to_string),
            library_add_token: None,
            library_remove_token: None,
            music_video_type: extract_music_video_type(item, endpoint, None, None),
            explicitness: Some(explicit),
            is_unavailable: check_unavailable(item, &title, meta.duration),
            is_uploaded: false,
            is_local: false,
            year: meta.year,
            upload_entity_id: None,
            play_count_text: meta.play_count_text,
            is_new: false,
            podcast_id: meta.podcast_id,
        }));
    }

    let bid = browse_id?;
    Some(make_browse_item(
        bid,
        title,
        thumbnail,
        page_type.as_deref(),
        browse_params,
        meta,
        explicit,
    ))
}

fn make_browse_item(
    browse_id: String,
    title: String,
    thumbnail: Option<String>,
    page_type: Option<&str>,
    params: Option<String>,
    meta: ExtractedMetadata,
    explicit: bool,
) -> YTItem {
    let pt = page_type.unwrap_or("");
    if browse_id.starts_with("MPED")
        || pt == "MUSIC_PAGE_TYPE_NON_MUSIC_AUDIO_TRACK_PAGE"
        || pt.contains("PODCAST_EPISODE")
    {
        return YTItem::Episode(EpisodeItem {
            id: browse_id
                .strip_prefix("MPED")
                .unwrap_or(&browse_id)
                .to_string(),
            title,
            thumbnail,
            author: meta.artists.into_iter().next(),
            podcast_id: meta.podcast_id,
            publish_date_text: None,
            duration: meta.duration,
            view_count_text: meta.play_count_text,
            description: None,
            playlist_set_video_id: None,
            subtitle: (!meta.subtitle_text.is_empty()).then_some(meta.subtitle_text),
            duration_text: None,
            playback_progress_percent: None,
            playback_position_ms: None,
            is_unavailable: false,
        });
    }
    if pt == "MUSIC_PAGE_TYPE_PODCAST_SHOW_DETAIL_PAGE" || browse_id.starts_with("MPSP") {
        return YTItem::Podcast(PodcastItem {
            id: browse_id,
            title,
            thumbnail,
            author: (!meta.subtitle_text.is_empty()).then_some(meta.subtitle_text),
            channel_id: meta
                .artists
                .iter()
                .find_map(|a| a.id.clone().filter(|id| id.starts_with("UC"))),
            description: None,
        });
    }
    if pt == "MUSIC_PAGE_TYPE_ARTIST"
        || pt == "MUSIC_PAGE_TYPE_LIBRARY_ARTIST"
        || pt == "MUSIC_PAGE_TYPE_USER_CHANNEL"
        || browse_id.starts_with("UC")
    {
        return YTItem::Artist(ArtistItem {
            id: browse_id,
            title,
            thumbnail,
            subscribers: None,
            monthly_listeners: None,
            channel_id: None,
            is_subscribed: false,
            shuffle_endpoint_params: None,
            radio_endpoint_params: None,
        });
    }
    if pt == "MUSIC_PAGE_TYPE_ALBUM"
        || pt == "MUSIC_PAGE_TYPE_AUDIOBOOK"
        || is_album_browse_id(&browse_id)
    {
        return YTItem::Album(AlbumItem {
            id: browse_id,
            title,
            thumbnail,
            artists: meta.artists,
            year: meta.year,
            is_explicit: explicit,
            playlist_id: None,
            subtitle: (!meta.subtitle_text.is_empty()).then_some(meta.subtitle_text),
            is_unavailable: false,
            is_uploaded: false,
        });
    }
    if pt == "MUSIC_PAGE_TYPE_PLAYLIST"
        || browse_id.starts_with("VL")
        || browse_id.starts_with("PL")
    {
        return YTItem::Playlist(PlaylistItem {
            id: browse_id
                .strip_prefix("VL")
                .unwrap_or(&browse_id)
                .to_string(),
            title,
            thumbnail,
            author: meta.artists.first().map(|a| a.name.clone()),
            author_id: meta.artists.first().and_then(|a| a.id.clone()),
            author_thumbnail: None,
            song_count: meta.count_text,
            view_count: None,
            duration_text: None,
            is_editable: is_editable_playlist_id(&browse_id),
            play_endpoint_params: None,
            shuffle_endpoint_params: None,
            radio_endpoint_params: None,
            description: None,
            is_local: false,
            custom_thumbnail: None,
        });
    }
    YTItem::Browse(BrowseItem {
        id: browse_id,
        title,
        params,
        thumbnail,
    })
}

/// Parses Desktop Home page, strictly excluding mobile-only Library (`FEmusic_library*`/`MPLA*`) shelves.
pub fn parse_home_page(response: &Value) -> HomePageData {
    let section_list = find_first_object(response, "sectionListRenderer").or_else(|| {
        response
            .pointer("/continuationContents/sectionListContinuation")
            .and_then(Value::as_object)
    });

    let mut chips = Vec::new();
    if let Some(sl) = section_list
        && let Some(chip_arr) = sl
            .pointer("/header/chipCloudRenderer/chips")
            .and_then(Value::as_array)
    {
        for chip in chip_arr {
            if let Some(renderer) = chip.get("chipCloudChipRenderer")
                && let Some(title) = run_text(renderer.get("text"))
            {
                let (browse_id, params, _) =
                    endpoint_browse_info(renderer.get("navigationEndpoint"));
                if browse_id
                    .as_deref()
                    .is_none_or(|id| !id.starts_with("FEmusic_library"))
                {
                    chips.push(Chip {
                        title,
                        params,
                        browse_id,
                    });
                }
            }
        }
    }

    let mut sections = Vec::new();
    if let Some(sl) = section_list
        && let Some(contents) = sl.get("contents").and_then(Value::as_array)
    {
        for shelf_wrapper in contents {
            if let Some(section) = parse_shelf_wrapper(shelf_wrapper) {
                let is_library = section
                    .browse_id
                    .as_deref()
                    .is_some_and(|id| id.starts_with("FEmusic_library") || id.starts_with("MPLA"));
                if !is_library && !section.items.is_empty() {
                    sections.push(section);
                }
            }
        }
    }

    let continuation = section_list.and_then(|sl| {
        sl.pointer("/continuations/0/nextContinuationData/continuation")
            .and_then(Value::as_str)
            .map(str::to_string)
    });

    HomePageData {
        chips,
        sections,
        continuation,
    }
}

pub fn parse_browse_page(response: &Value) -> BrowsePageData {
    let title = response
        .pointer("/header/musicHeaderRenderer/title")
        .or_else(|| response.pointer("/header/musicDetailHeaderRenderer/title"))
        .or_else(|| response.pointer("/header/musicResponsiveHeaderRenderer/title"))
        .and_then(|t| run_text(Some(t)));

    let section_list = find_first_object(response, "sectionListRenderer").or_else(|| {
        response
            .pointer("/continuationContents/sectionListContinuation")
            .and_then(Value::as_object)
    });

    let mut sections = Vec::new();
    let mut loose_items = Vec::new();
    if let Some(sl) = section_list
        && let Some(contents) = sl.get("contents").and_then(Value::as_array)
    {
        for w in contents {
            collect_browse_wrapper(w, &mut sections, &mut loose_items);
        }
    } else if let Some(shelf_cont) = response
        .pointer("/continuationContents/musicShelfContinuation")
        .or_else(|| response.pointer("/continuationContents/musicPlaylistShelfContinuation"))
        .or_else(|| response.pointer("/continuationContents/gridContinuation"))
        .and_then(Value::as_object)
    {
        let arr = shelf_cont
            .get("contents")
            .or_else(|| shelf_cont.get("items"))
            .and_then(Value::as_array);
        let items: Vec<YTItem> = arr
            .map(|a| a.iter().filter_map(parse_item).collect())
            .unwrap_or_default();
        if !items.is_empty() {
            sections.push(HomeSection {
                title: "Continuation".into(),
                browse_id: None,
                params: None,
                items,
            });
        }
    } else if let Some(actions) = response
        .get("onResponseReceivedActions")
        .and_then(Value::as_array)
    {
        for action in actions {
            if let Some(cont_items) = action
                .pointer("/appendContinuationItemsAction/continuationItems")
                .and_then(Value::as_array)
            {
                let items: Vec<YTItem> = cont_items.iter().filter_map(parse_item).collect();
                if !items.is_empty() {
                    sections.push(HomeSection {
                        title: "Continuation".into(),
                        browse_id: None,
                        params: None,
                        items,
                    });
                }
            }
        }
    } else if let Some(contents) = response.get("contents").and_then(Value::as_array) {
        for w in contents {
            collect_browse_wrapper(w, &mut sections, &mut loose_items);
        }
    }

    if !loose_items.is_empty() {
        sections.push(HomeSection {
            title: String::new(),
            browse_id: None,
            params: None,
            items: loose_items,
        });
    }

    sections.retain(|s| !s.items.is_empty());

    let continuation = find_continuation_token(response);
    BrowsePageData {
        title,
        sections,
        continuation,
    }
}

fn collect_browse_wrapper(
    wrapper: &Value,
    sections: &mut Vec<HomeSection>,
    loose_items: &mut Vec<YTItem>,
) {
    if let Some(item_sec) = wrapper
        .get("itemSectionRenderer")
        .and_then(Value::as_object)
        && let Some(contents) = item_sec.get("contents").and_then(Value::as_array)
    {
        for inner in contents {
            collect_browse_wrapper(inner, sections, loose_items);
        }
        return;
    }

    if let Some(s) = parse_shelf_wrapper(wrapper) {
        if !s.items.is_empty() {
            sections.push(s);
        }
    } else if let Some(it) = parse_item(wrapper) {
        loose_items.push(it);
    }
}

fn parse_shelf_wrapper(wrapper: &Value) -> Option<HomeSection> {
    let shelf = wrapper
        .get("musicCarouselShelfRenderer")
        .or_else(|| wrapper.get("musicShelfRenderer"))
        .or_else(|| wrapper.get("musicPlaylistShelfRenderer"))
        .or_else(|| wrapper.get("gridRenderer"))
        .and_then(Value::as_object)?;

    let header = shelf
        .pointer("/header/musicCarouselShelfBasicHeaderRenderer")
        .or_else(|| shelf.pointer("/header/musicShelfBasicHeaderRenderer"))
        .or_else(|| shelf.pointer("/header/gridHeaderRenderer"))
        .and_then(Value::as_object);

    let title = header
        .and_then(|h| run_text(h.get("title")))
        .or_else(|| run_text(shelf.get("title")))
        .unwrap_or_default();

    let endpoint = header
        .and_then(|h| h.pointer("/moreContentButton/buttonRenderer/navigationEndpoint"))
        .or_else(|| header.and_then(|h| h.pointer("/title/runs/0/navigationEndpoint")))
        .or_else(|| shelf.get("bottomEndpoint"));
    let (browse_id, params, _) = endpoint_browse_info(endpoint);

    let items_arr = shelf
        .get("contents")
        .or_else(|| shelf.get("items"))
        .and_then(Value::as_array);
    let items: Vec<YTItem> = items_arr
        .map(|arr| arr.iter().filter_map(parse_item).collect())
        .unwrap_or_default();

    Some(HomeSection {
        title,
        browse_id,
        params,
        items,
    })
}

pub fn find_continuation_token(val: &Value) -> Option<String> {
    if let Some(arr) = find_first_object(val, "nextContinuationData")
        && let Some(tok) = arr.get("continuation").and_then(Value::as_str)
    {
        return Some(tok.to_string());
    }
    find_first_object(val, "continuationCommand")
        .and_then(|c| c.get("token"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// Parses playlist detail header + sections matching `YouTubePlaylistParser.kt`.
pub fn parse_playlist_page(
    response: &Value,
    playlist_id: &str,
) -> (Option<PlaylistItem>, BrowsePageData) {
    let browse = parse_browse_page(response);
    let editable = response.pointer("/header/musicEditablePlaylistDetailHeaderRenderer");
    let header_candidates: Vec<&Map<String, Value>> = [
        response.pointer("/header/musicDetailHeaderRenderer"),
        editable.and_then(|e| e.pointer("/header/musicDetailHeaderRenderer")),
        editable.and_then(|e| e.pointer("/header/musicResponsiveHeaderRenderer")),
        response.pointer("/header/musicResponsiveHeaderRenderer"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_object)
    .chain(find_all_objects(response, "musicResponsiveHeaderRenderer"))
    .collect();

    let microformat = response.pointer("/microformat/microformatDataRenderer");
    let title = header_candidates
        .iter()
        .find_map(|h| run_text(h.get("title")))
        .or_else(|| {
            microformat
                .and_then(|m| m.get("title"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Playlist".to_string());

    let thumbnail = header_candidates
        .iter()
        .find_map(|h| h.get("thumbnail").and_then(extract_last_thumbnail_url))
        .or_else(|| {
            editable
                .and_then(|e| e.get("thumbnail"))
                .and_then(extract_last_thumbnail_url)
        })
        .or_else(|| {
            microformat
                .and_then(|m| m.get("thumbnail"))
                .and_then(extract_last_thumbnail_url)
        });

    let description = header_candidates
        .iter()
        .find_map(|h| run_text(h.get("description")))
        .or_else(|| {
            microformat
                .and_then(|m| m.get("description"))
                .and_then(Value::as_str)
                .map(str::to_string)
        });

    let mut author_name = None;
    let mut author_id = None;
    if !is_mix_playlist_id(playlist_id) {
        for h in &header_candidates {
            if let Some(fp) = h.pointer("/facepile/avatarStackViewModel/text")
                && let Some(n) = run_text(Some(fp))
            {
                author_name = Some(n);
                break;
            }
            if let Some(runs) = h.pointer("/subtitle/runs").and_then(Value::as_array) {
                for r in runs {
                    if let Some(ep) = r.get("navigationEndpoint") {
                        author_name = r.get("text").and_then(Value::as_str).map(str::to_string);
                        author_id = endpoint_browse_info(Some(ep)).0;
                        break;
                    }
                }
                if author_name.is_some() {
                    break;
                }
            }
        }
    }

    let mut stats: Vec<String> = Vec::new();
    for h in &header_candidates {
        let mut candidate_stats = Vec::new();
        for key in ["secondSubtitle", "subtitle"] {
            if let Some(runs) = h.pointer(&format!("/{key}/runs")).and_then(Value::as_array) {
                for r in runs {
                    if let Some(t) = r.get("text").and_then(Value::as_str) {
                        let clean = t.trim();
                        if !clean.is_empty() && clean != "•" && clean != "·" {
                            candidate_stats.push(clean.to_string());
                        }
                    }
                }
            }
        }
        if candidate_stats.len() > stats.len() {
            stats = candidate_stats;
        }
    }

    let song_count = stats
        .iter()
        .find(|s| parse_display_count(Some(s)).is_some())
        .cloned();
    let item = PlaylistItem {
        id: playlist_id.to_string(),
        title,
        thumbnail,
        author: author_name,
        author_id,
        author_thumbnail: None,
        song_count,
        view_count: None,
        duration_text: stats.last().cloned().filter(|_| stats.len() > 1),
        is_editable: is_editable_playlist_id(playlist_id) && editable.is_some(),
        play_endpoint_params: None,
        shuffle_endpoint_params: None,
        radio_endpoint_params: None,
        description,
        is_local: false,
        custom_thumbnail: None,
    };

    (Some(item), browse)
}

/// Extracts artist subscriber count and monthly listener string across all 27+ supported locales.
pub fn parse_artist_header_counts(response: &Value) -> (Option<String>, Option<String>) {
    let header = response
        .pointer("/header/musicImmersiveHeaderRenderer")
        .or_else(|| response.pointer("/header/musicVisualHeaderRenderer"))
        .or_else(|| response.pointer("/header/musicHeaderRenderer"))
        .or_else(|| response.pointer("/header/musicDetailHeaderRenderer"))
        .or_else(|| response.pointer("/header/musicResponsiveHeaderRenderer"));

    let subs_raw = header
        .and_then(|h| h.pointer("/subscriptionButton/subscribeButtonRenderer/subscriberCountText"))
        .and_then(|v| run_text(Some(v)))
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            header
                .and_then(|h| {
                    h.pointer("/subscriptionButton/subscribeButtonRenderer/longSubscriberCountText")
                })
                .and_then(|v| run_text(Some(v)))
        });

    let listeners_raw = header
        .and_then(|h| h.get("monthlyListenerCount"))
        .and_then(|v| run_text(Some(v)));

    (
        parse_audience_count(subs_raw.as_deref()),
        parse_audience_count(listeners_raw.as_deref()),
    )
}

fn without_card_type_label(runs: &[Value]) -> Vec<Value> {
    let sep = runs.iter().position(|r| {
        r.get("text")
            .and_then(Value::as_str)
            .is_some_and(|t| t.contains('•') || t.contains('·'))
    });
    let prefix = match sep {
        Some(idx) => &runs[..=idx],
        None => runs,
    };
    if prefix.iter().any(|r| r.get("navigationEndpoint").is_some()) {
        return runs.to_vec();
    }
    let Some(idx) = sep else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(boundary) = runs.get(idx).and_then(Value::as_object) {
        let raw_txt = boundary.get("text").and_then(Value::as_str).unwrap_or("");
        let rest = raw_txt
            .split_once('•')
            .or_else(|| raw_txt.split_once('·'))
            .map(|(_, after)| after.trim_start())
            .unwrap_or("");
        if !rest.is_empty() {
            let mut m = boundary.clone();
            m.insert("text".into(), Value::String(rest.to_string()));
            out.push(Value::Object(m));
        }
    }
    out.extend(runs.iter().skip(idx + 1).cloned());
    out
}

fn parse_card_shelf_item(card: &Map<String, Value>) -> Option<YTItem> {
    let title = run_text(card.get("title")).unwrap_or_default();
    let title_ep = card
        .pointer("/title/runs/0/navigationEndpoint")
        .filter(|v| !v.is_null());
    let ep = card.get("onTap").or(title_ep);
    let raw_runs = card
        .pointer("/subtitle/runs")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let is_watch = watch_endpoint(ep).is_some();
    let cleaned_runs = if is_watch {
        without_card_type_label(raw_runs)
    } else {
        raw_runs.to_vec()
    };
    let explicit = is_explicit_badges(card.get("subtitleBadges").or_else(|| card.get("badges")));

    if let Some(vid) = watch_endpoint(ep)
        .and_then(|w| w.get("videoId"))
        .and_then(Value::as_str)
    {
        let meta = extract_metadata(&cleaned_runs);
        let subtitle_hint = raw_runs
            .first()
            .and_then(|r| r.get("text"))
            .and_then(Value::as_str);
        return Some(YTItem::Song(SongItem {
            id: vid.to_string(),
            title,
            custom_title: None,
            custom_artist: None,
            thumbnail: music_thumbnail(card),
            artists: meta.artists,
            album: meta.album,
            duration: meta.duration,
            is_explicit: explicit,
            playlist_set_video_id: None,
            endpoint_params: watch_endpoint(ep)
                .and_then(|w| w.get("params"))
                .and_then(Value::as_str)
                .map(str::to_string),
            library_add_token: None,
            library_remove_token: None,
            music_video_type: extract_music_video_type(card, ep, None, subtitle_hint),
            explicitness: Some(explicit),
            is_unavailable: false,
            is_uploaded: false,
            is_local: false,
            year: meta.year,
            upload_entity_id: None,
            play_count_text: meta.play_count_text,
            is_new: false,
            podcast_id: meta.podcast_id,
        }));
    }

    let (bid, params, pt) = endpoint_browse_info(ep);
    let id = bid?;
    let meta = extract_metadata(&cleaned_runs);
    Some(make_browse_item(
        id,
        title,
        music_thumbnail(card),
        pt.as_deref(),
        params,
        meta,
        explicit,
    ))
}

fn canonical_search_category(item_obj: &Map<String, Value>) -> Option<&'static str> {
    let first_run =
        item_obj.pointer("/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text/runs/0")?;
    if first_run.get("navigationEndpoint").is_some() {
        return None;
    }
    let label = first_run.get("text").and_then(Value::as_str)?.trim();
    match label {
        "Top result" => Some("Top result"),
        "Top result related" => Some("Top result related"),
        "Song" => Some("Songs"),
        "Video" => Some("Videos"),
        "Album" | "Single" | "EP" => Some("Albums"),
        "Artist" => Some("Artists"),
        "Playlist" => Some("Playlists"),
        "Podcast" => Some("Podcasts"),
        "Episode" => Some("Episodes"),
        "Profile" => Some("Profile"),
        _ => None,
    }
}

fn summary_bucket_for_item(item: &YTItem) -> &'static str {
    match item {
        YTItem::Episode(_) => "Episodes",
        YTItem::Podcast(_) => "Podcasts",
        YTItem::Album(_) => "Albums",
        YTItem::Artist(a) => {
            if a.subscribers
                .as_deref()
                .is_some_and(|s| s.contains("Verified"))
            {
                "Verified Artists"
            } else {
                "Artists"
            }
        }
        YTItem::Playlist(_) => "Playlists",
        YTItem::Browse(_) => "Browse",
        YTItem::Song(s) => {
            if s.is_video_song() {
                "Videos"
            } else {
                "Songs"
            }
        }
    }
}

fn merge_summary_bucket(
    buckets: &mut Vec<(String, bool, Vec<YTItem>)>,
    title: &str,
    is_top_result: bool,
    items: Vec<YTItem>,
) {
    if items.is_empty() {
        return;
    }
    let pos = buckets.iter().position(|(t, _, _)| t == title);
    let idx = match pos {
        Some(i) => i,
        None => {
            buckets.push((title.to_string(), is_top_result, Vec::new()));
            buckets.len() - 1
        }
    };
    let bucket = &mut buckets[idx].2;
    let mut seen: HashSet<String> = bucket.iter().map(|it| it.id().to_string()).collect();
    for item in items {
        let id = item.id().to_string();
        if seen.insert(id) {
            bucket.push(item);
        }
    }
}

pub fn parse_search_summary(response: &Value) -> SearchSummaryPage {
    let sl_obj = response
        .pointer(
            "/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer",
        )
        .and_then(Value::as_object)
        .or_else(|| find_first_object(response, "sectionListRenderer"));

    let mut top_items: Vec<YTItem> = Vec::new();
    let mut shelf_summaries: Vec<(String, Vec<YTItem>)> = Vec::new();
    let mut categorized: BTreeMap<&'static str, Vec<YTItem>> = BTreeMap::new();
    let mut unlabeled_items: Vec<YTItem> = Vec::new();

    if let Some(sl) = sl_obj
        && let Some(contents) = sl.get("contents").and_then(Value::as_array)
    {
        for section_el in contents {
            if let Some(card) = section_el
                .get("musicCardShelfRenderer")
                .and_then(Value::as_object)
            {
                let card_item = parse_card_shelf_item(card);
                let artist_fallback = match &card_item {
                    Some(YTItem::Artist(a)) => Some(ArtistTiny {
                        id: Some(a.id.clone()),
                        name: a.title.clone(),
                        thumbnail: a.thumbnail.clone(),
                    }),
                    _ => None,
                };
                if let Some(it) = card_item {
                    top_items.push(it);
                }
                if let Some(extra) = card.get("contents").and_then(Value::as_array) {
                    for row in extra {
                        if let Some(mut yt) = parse_item(row) {
                            if let (YTItem::Song(s), Some(art)) = (&mut yt, &artist_fallback)
                                && s.artists.is_empty()
                            {
                                s.artists.push(art.clone());
                            }
                            top_items.push(yt);
                        }
                    }
                }
                continue;
            }

            let actual_contents: Vec<&Value> = if let Some(arr) = section_el
                .pointer("/itemSectionRenderer/contents")
                .and_then(Value::as_array)
            {
                arr.iter().collect()
            } else {
                vec![section_el]
            };

            for content_el in actual_contents {
                if let Some(shelf_section) = parse_shelf_wrapper(content_el) {
                    if !shelf_section.items.is_empty()
                        && !shelf_section.title.eq_ignore_ascii_case("Profiles")
                    {
                        shelf_summaries.push((shelf_section.title, shelf_section.items));
                    }
                    continue;
                }

                let inner_obj = content_el
                    .get("musicResponsiveListItemRenderer")
                    .or_else(|| content_el.get("musicTwoRowItemRenderer"))
                    .or_else(|| content_el.get("musicMultiRowListItemRenderer"))
                    .and_then(Value::as_object)
                    .or_else(|| content_el.as_object());

                let type_label = inner_obj.and_then(canonical_search_category);
                if type_label == Some("Profile") {
                    continue;
                }

                if let Some(mut yt) = parse_item(content_el) {
                    if type_label == Some("Videos")
                        && let YTItem::Song(ref mut s) = yt
                        && s.music_video_type.is_none()
                    {
                        s.music_video_type = Some(MUSIC_VIDEO_TYPE_UNSPECIFIED_VIDEO.to_string());
                    }
                    match type_label {
                        Some("Top result") | Some("Top result related") => top_items.push(yt),
                        Some(cat) => categorized.entry(cat).or_default().push(yt),
                        None => unlabeled_items.push(yt),
                    }
                }
            }
        }
    }

    for item in unlabeled_items {
        let cat = summary_bucket_for_item(&item);
        categorized.entry(cat).or_default().push(item);
    }

    let mut buckets: Vec<(String, bool, Vec<YTItem>)> = Vec::new();
    if !top_items.is_empty() {
        merge_summary_bucket(&mut buckets, "Top result", true, top_items);
    }
    for (title, items) in shelf_summaries {
        merge_summary_bucket(&mut buckets, &title, false, items);
    }
    for cat in [
        "Songs",
        "Videos",
        "Albums",
        "Artists",
        "Verified Artists",
        "Playlists",
        "Podcasts",
        "Episodes",
        "Browse",
    ] {
        if let Some(items) = categorized.remove(cat) {
            merge_summary_bucket(&mut buckets, cat, false, items);
        }
    }

    let summaries = buckets
        .into_iter()
        .map(|(title, is_top_result, items)| SearchSummary {
            title,
            items,
            is_top_result,
        })
        .collect();

    SearchSummaryPage {
        summaries,
        online_search_failed: false,
    }
}

pub fn parse_search_suggestions(response: &Value) -> (Vec<String>, Vec<YTItem>) {
    let mut queries = Vec::new();
    let mut recommended = Vec::new();
    if let Some(contents) = response.get("contents").and_then(Value::as_array) {
        for sec in contents {
            let Some(arr) = sec
                .pointer("/searchSuggestionsSectionRenderer/contents")
                .and_then(Value::as_array)
            else {
                continue;
            };
            for entry in arr {
                if let Some(sug) = entry.get("searchSuggestionRenderer")
                    && let Some(q) = run_text(sug.get("suggestion"))
                {
                    queries.push(q);
                } else if let Some(item) = parse_item(entry) {
                    recommended.push(item);
                }
            }
        }
    }
    (queries, recommended)
}

pub fn parse_account_menu(response: &Value) -> Option<AccountInfo> {
    let header = find_first_object(response, "activeAccountHeaderRenderer")?;
    let name = run_text(header.get("accountName")).unwrap_or_default();
    let email = run_text(header.get("email"));
    let handle = run_text(header.get("channelHandle"));
    let thumb = header
        .get("accountPhoto")
        .and_then(extract_last_thumbnail_url);
    Some(AccountInfo {
        name,
        email,
        channel_handle: handle,
        thumbnail_url: thumb,
        page_id: None,
    })
}

pub fn parse_history_response(response: &Value) -> (Vec<YouTubeHistoryEntry>, Option<String>) {
    let mut entries = Vec::new();
    let sl = find_first_object(response, "sectionListRenderer").or_else(|| {
        response
            .pointer("/continuationContents/sectionListContinuation")
            .and_then(Value::as_object)
    });
    if let Some(section_list) = sl
        && let Some(sections) = section_list.get("contents").and_then(Value::as_array)
    {
        for sec in sections {
            let Some(shelf) = sec.get("musicShelfRenderer").and_then(Value::as_object) else {
                continue;
            };
            let date_label = run_text(shelf.get("title")).unwrap_or_default();
            if let Some(items) = shelf.get("contents").and_then(Value::as_array) {
                for row in items {
                    if let Some(YTItem::Song(song)) = parse_item(row) {
                        let token = find_all_objects(row, "feedbackEndpoint")
                            .into_iter()
                            .next()
                            .and_then(|f| f.get("feedbackToken"))
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        entries.push(YouTubeHistoryEntry {
                            song,
                            played_text: date_label.clone(),
                            feedback_token: token,
                        });
                    }
                }
            }
        }
    }
    let cont = find_continuation_token(response);
    (entries, cont)
}

/// Parses an album detail response matching `YouTubeAlbumParser.kt` & `greyed-album.json`.
pub fn parse_album_page(response: &Value, album_id: &str) -> (Option<AlbumItem>, Vec<SongItem>) {
    let url_canonical = response
        .pointer("/microformat/microformatDataRenderer/urlCanonical")
        .and_then(Value::as_str);
    let playlist_id = url_canonical
        .and_then(|u| u.split("list=").nth(1))
        .map(|s| s.split('&').next().unwrap_or(s).to_string())
        .or_else(|| {
            response
                .pointer("/header/musicDetailHeaderRenderer/menu/menuRenderer/topLevelButtons/0/buttonRenderer/navigationEndpoint/watchPlaylistEndpoint/playlistId")
                .and_then(Value::as_str)
                .map(str::to_string)
        });

    let header = response
        .pointer("/contents/twoColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0/musicResponsiveHeaderRenderer")
        .or_else(|| response.pointer("/header/musicDetailHeaderRenderer"))
        .or_else(|| response.pointer("/header/musicResponsiveHeaderRenderer"));

    let mut songs = Vec::new();
    let browse = parse_browse_page(response);
    for sec in browse.sections {
        for item in sec.items {
            if let YTItem::Song(s) = item {
                songs.push(s);
            }
        }
    }

    let Some(hdr) = header.and_then(Value::as_object) else {
        return (None, songs);
    };

    let title = first_run_text(hdr.get("title")).unwrap_or_default();
    let strapline_runs = hdr
        .pointer("/straplineTextOne/runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let subtitle_runs = hdr
        .pointer("/subtitle/runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let strap_meta = extract_metadata(&strapline_runs);
    let sub_meta = extract_metadata(&subtitle_runs);
    let artists = if !strap_meta.artists.is_empty() {
        strap_meta.artists
    } else {
        sub_meta.artists
    };
    let year = sub_meta.year.or(strap_meta.year);
    let subtitle_text = if !sub_meta.subtitle_text.is_empty() {
        sub_meta.subtitle_text
    } else {
        strap_meta.subtitle_text
    };
    let thumbnail = hdr.get("thumbnail").and_then(extract_last_thumbnail_url);

    let album_item = AlbumItem {
        id: album_id.to_string(),
        title: title.clone(),
        thumbnail: thumbnail.clone(),
        artists: artists.clone(),
        year,
        is_explicit: is_explicit_badges(hdr.get("badges")),
        playlist_id,
        subtitle: (!subtitle_text.is_empty()).then_some(subtitle_text),
        is_unavailable: false,
        is_uploaded: album_id.starts_with("FEmusic_library_privately_owned_release"),
    };

    for song in &mut songs {
        if song.thumbnail.is_none() {
            song.thumbnail = thumbnail.clone();
        }
        if song.artists.is_empty() && !artists.is_empty() {
            song.artists = artists.clone();
        }
        if song.album.is_none() && !title.is_empty() {
            song.album = Some(AlbumTiny {
                id: Some(album_item.id.clone()),
                name: title.clone(),
            });
        }
        if song.year.is_none() {
            song.year = year;
        }
    }

    (Some(album_item), songs)
}

/// Parses Up Next / Radio panel response (`/next`).
pub fn parse_next_panel_songs(response: &Value) -> (Vec<SongItem>, Option<String>) {
    let mut out = Vec::new();
    for renderer in find_all_objects(response, "playlistPanelVideoRenderer") {
        let Some(vid) = renderer.get("videoId").and_then(Value::as_str) else {
            continue;
        };
        let title = run_text(renderer.get("title")).unwrap_or_default();
        let runs = renderer
            .pointer("/longBylineText/runs")
            .or_else(|| renderer.pointer("/shortBylineText/runs"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let meta = extract_metadata(&runs);
        let dur_text = run_text(renderer.get("lengthText"));
        let duration = parse_duration_seconds(dur_text.as_deref()).or(meta.duration);

        out.push(SongItem {
            id: vid.to_string(),
            title,
            custom_title: None,
            custom_artist: None,
            thumbnail: music_thumbnail(renderer),
            artists: meta.artists,
            album: meta.album,
            duration,
            is_explicit: is_explicit_badges(renderer.get("badges")),
            playlist_set_video_id: renderer
                .pointer("/navigationEndpoint/watchEndpoint/playlistSetVideoId")
                .and_then(Value::as_str)
                .map(str::to_string),
            endpoint_params: renderer
                .pointer("/navigationEndpoint/watchEndpoint/params")
                .and_then(Value::as_str)
                .map(str::to_string),
            library_add_token: None,
            library_remove_token: None,
            music_video_type: renderer
                .pointer("/navigationEndpoint/watchEndpoint/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType")
                .and_then(Value::as_str)
                .map(str::to_string),
            explicitness: None,
            is_unavailable: false,
            is_uploaded: false,
            is_local: false,
            year: None,
            upload_entity_id: None,
            play_count_text: None,
            is_new: false,
            podcast_id: None,
        });
    }
    let cont = find_continuation_token(response);
    (out, cont)
}

pub fn playlist_preview_is_empty(map: &BTreeMap<String, Vec<YTItem>>) -> bool {
    map.values().all(Vec::is_empty)
}
