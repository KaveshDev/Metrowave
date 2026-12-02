use std::collections::{BTreeMap, HashMap, HashSet};

use metrolist_innertube::models::{HomeSection, SongItem, YTItem};
use metrolist_settings::keys::{
    AI_SLOP_BLOCKLIST_CACHE, ARTIST_NAME_ALIASES_JSON, BLOCK_AI_SLOP_ARTISTS,
    HIDDEN_HOME_ITEMS_JSON,
};
use metrolist_settings::{BlockedArtist, BlockedContent, BlockedSong, SettingsStore};

#[derive(Debug, Clone, Default)]
pub struct ContentFilterConfig {
    pub blocked_song_ids: HashSet<String>,
    pub blocked_artist_ids: HashSet<String>,
    pub blocked_artist_names: HashSet<String>,
    pub ai_slop_blocked_artists: HashSet<String>,
    pub ai_slop_enabled: bool,
    pub hide_explicit: bool,
    pub explicit_only: bool,
    pub hide_video_songs: bool,
    pub hide_youtube_shorts: bool,
    pub hide_podcasts: bool,
    pub hide_local_short_audio: bool,
    pub short_audio_min_secs: i64,
    pub hidden_home_item_ids: HashSet<String>,
    pub artist_aliases: BTreeMap<String, String>,
}

impl ContentFilterConfig {
    pub fn from_settings(settings: &SettingsStore) -> Self {
        let blocked_songs_json = settings.get_string("blockedSongsJson", "[]");
        let blocked_artists_json = settings.get_string("blockedArtistsJson", "[]");
        let stored_songs: Vec<BlockedSong> =
            serde_json::from_str(&blocked_songs_json).unwrap_or_default();
        let stored_artists: Vec<BlockedArtist> =
            serde_json::from_str(&blocked_artists_json).unwrap_or_default();

        let mut blocked_song_ids = HashSet::new();
        for s in &stored_songs {
            if !s.id.is_empty() {
                blocked_song_ids.insert(s.id.clone());
            }
        }
        for csv in [
            settings.get_string("blockedSongIds", ""),
            settings.get_string("dislikedSongIds", ""),
        ] {
            for tok in csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                blocked_song_ids.insert(tok.to_string());
            }
        }

        let mut blocked_artist_ids = HashSet::new();
        let mut blocked_artist_names = HashSet::new();
        for a in &stored_artists {
            if !a.id.is_empty() {
                blocked_artist_ids.insert(a.id.clone());
            }
            let norm = normalize_artist_name(&a.name);
            if !norm.is_empty() {
                blocked_artist_names.insert(norm);
            }
        }
        for tok in settings
            .get_string("blockedArtistIds", "")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            blocked_artist_ids.insert(tok.to_string());
        }

        let ai_slop_enabled = settings.get_bool(BLOCK_AI_SLOP_ARTISTS, false);
        let ai_slop_raw = settings.get_string(AI_SLOP_BLOCKLIST_CACHE, "");
        let mut ai_slop_blocked_artists = HashSet::new();
        if ai_slop_enabled && !ai_slop_raw.is_empty() {
            if let Ok(list) = serde_json::from_str::<Vec<String>>(&ai_slop_raw) {
                for name in list {
                    let norm = normalize_artist_name(&name);
                    if !norm.is_empty() {
                        ai_slop_blocked_artists.insert(norm);
                    }
                }
            } else {
                for line in ai_slop_raw.lines() {
                    let norm = normalize_artist_name(line);
                    if !norm.is_empty() {
                        ai_slop_blocked_artists.insert(norm);
                    }
                }
            }
        }

        let mut hidden_home_item_ids: HashSet<String> = settings
            .get_string("hiddenHomeItems", "")
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if let Ok(extra) =
            serde_json::from_str::<Vec<String>>(&settings.get_string(HIDDEN_HOME_ITEMS_JSON, "[]"))
        {
            for item in extra {
                if !item.trim().is_empty() {
                    hidden_home_item_ids.insert(item.trim().to_string());
                }
            }
        }

        let artist_aliases: BTreeMap<String, String> =
            serde_json::from_str(&settings.get_string(ARTIST_NAME_ALIASES_JSON, "{}"))
                .unwrap_or_default();

        Self {
            blocked_song_ids,
            blocked_artist_ids,
            blocked_artist_names,
            ai_slop_blocked_artists,
            ai_slop_enabled,
            hide_explicit: settings.get_bool("hideExplicit", false),
            explicit_only: settings.get_bool("explicitOnly", false),
            hide_video_songs: settings.get_bool("hideVideoSongs", false),
            hide_youtube_shorts: settings.get_bool("hideYouTubeShorts", false),
            hide_podcasts: settings.get_bool("hidePodcasts", false),
            hide_local_short_audio: settings.get_bool("hideLocalShortAudio", false),
            short_audio_min_secs: settings.get_i64("localShortAudioThresholdSeconds", 30),
            hidden_home_item_ids,
            artist_aliases,
        }
    }

    pub fn to_blocked_content(&self) -> BlockedContent {
        BlockedContent {
            song_ids: self.blocked_song_ids.iter().cloned().collect(),
            artists: self
                .blocked_artist_ids
                .iter()
                .map(|id| BlockedArtist {
                    id: id.clone(),
                    name: id.clone(),
                    thumbnail: None,
                })
                .collect(),
        }
    }
}

pub fn normalize_artist_name(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

pub fn apply_artist_alias(name: &str, aliases: &BTreeMap<String, String>) -> String {
    let trimmed = name.trim();
    aliases
        .get(trimmed)
        .filter(|v| !v.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| name.to_string())
}

pub fn canonical_home_item_id(item: &YTItem) -> String {
    match item {
        YTItem::Playlist(p) => p.id.strip_prefix("VL").unwrap_or(&p.id).to_string(),
        YTItem::Album(a) => a.id.strip_prefix("MPREb_").unwrap_or(&a.id).to_string(),
        YTItem::Browse(b) => match b.params.as_deref().filter(|p| !p.is_empty()) {
            Some(p) => format!("{}_{p}", b.id),
            None => b.id.clone(),
        },
        other => other
            .id()
            .strip_prefix("VL")
            .unwrap_or_else(|| other.id())
            .to_string(),
    }
}

pub fn is_library_section(section: &HomeSection, user_playlist_ids: &HashSet<String>) -> bool {
    let bid = section.browse_id.as_deref().unwrap_or("");
    if bid == "VLSE"
        || bid.to_ascii_lowercase().contains("library")
        || bid.to_ascii_lowercase().starts_with("femusic_liked")
        || bid.to_ascii_lowercase().starts_with("femusic_history")
        || bid.starts_with("MPLA")
    {
        return true;
    }

    if !section.items.is_empty()
        && section
            .items
            .iter()
            .all(|i| matches!(i, YTItem::Playlist(_)))
    {
        if bid.starts_with("FEmusic_community")
            || bid.starts_with("FEmusic_charts")
            || bid.starts_with("FEmusic_new_releases")
            || bid.starts_with("FEmusic_listening_review")
            || bid.starts_with("FEmusic_immersive")
        {
            return false;
        }
        if section
            .items
            .iter()
            .any(|i| matches!(i, YTItem::Playlist(p) if p.is_editable))
        {
            return true;
        }
        if !user_playlist_ids.is_empty()
            && section
                .items
                .iter()
                .any(|i| user_playlist_ids.contains(&canonical_home_item_id(i)))
        {
            return true;
        }
    }
    false
}

/// Excludes personal library / `FEmusic_library*` / `MPLA*` shelves from Desktop Home discovery.
pub fn is_desktop_home_discovery_section(
    section: &HomeSection,
    user_playlist_ids: &HashSet<String>,
) -> bool {
    if section.title.trim().is_empty() {
        return false;
    }
    let bid = section.browse_id.as_deref().unwrap_or("");
    if bid.starts_with("FEmusic_library") || bid.starts_with("MPLA") {
        return false;
    }
    !is_library_section(section, user_playlist_ids)
}

pub fn is_podcast_browse_id(browse_id: Option<&str>) -> bool {
    let Some(id) = browse_id else {
        return false;
    };
    id.starts_with("MPSPP") || id.starts_with("MPSP") || id.contains("podcast")
}

pub fn is_heard_in_shorts_section(section: &HomeSection) -> bool {
    let bid = section.browse_id.as_deref().unwrap_or("");
    if bid.starts_with("FEmusic_similar") {
        return false;
    }
    let norm = bid.trim().strip_prefix("VL").unwrap_or(bid.trim());
    if norm.eq_ignore_ascii_case("SS") || norm.to_ascii_lowercase().contains("shorts") {
        return true;
    }
    if section.title.trim().is_empty()
        || !section.items.iter().any(|i| matches!(i, YTItem::Song(_)))
    {
        return false;
    }
    contains_heard_in_shorts_token(&section.title)
}

fn contains_heard_in_shorts_token(title: &str) -> bool {
    let lower = title.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let needle = b"shorts";
    let mut i = 0usize;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            let before_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let after_ok =
                i + needle.len() == bytes.len() || !bytes[i + needle.len()].is_ascii_alphanumeric();
            if before_ok && after_ok {
                return true;
            }
        }
        i += 1;
    }
    title.contains("ショート") || title.contains("쇼츠") || title.contains("शॉर्ट्स")
}

pub fn is_song_blocked(song: &SongItem, cfg: &ContentFilterConfig) -> bool {
    if cfg.blocked_song_ids.contains(&song.id) {
        return true;
    }
    if !cfg.explicit_only && cfg.hide_explicit && song.is_explicit {
        return true;
    }
    if cfg.explicit_only && !song.is_explicit {
        return true;
    }
    if cfg.hide_video_songs && song.is_video_song() {
        return true;
    }
    if cfg.hide_podcasts && song.is_podcast() {
        return true;
    }
    if song.is_local
        && cfg.hide_local_short_audio
        && let Some(dur) = song.duration
        && dur > 0
        && dur < cfg.short_audio_min_secs
    {
        return true;
    }
    for a in &song.artists {
        if let Some(aid) = &a.id
            && cfg.blocked_artist_ids.contains(aid)
        {
            return true;
        }
        let norm = normalize_artist_name(&a.name);
        if !norm.is_empty()
            && (cfg.blocked_artist_names.contains(&norm)
                || (cfg.ai_slop_enabled && cfg.ai_slop_blocked_artists.contains(&norm)))
        {
            return true;
        }
    }
    false
}

pub fn is_item_blocked(item: &YTItem, cfg: &ContentFilterConfig) -> bool {
    if cfg
        .hidden_home_item_ids
        .contains(&canonical_home_item_id(item))
    {
        return true;
    }
    match item {
        YTItem::Song(s) => is_song_blocked(s, cfg),
        YTItem::Artist(a) => {
            if cfg.blocked_artist_ids.contains(&a.id) {
                return true;
            }
            let norm = normalize_artist_name(&a.title);
            cfg.blocked_artist_names.contains(&norm)
                || (cfg.ai_slop_enabled && cfg.ai_slop_blocked_artists.contains(&norm))
        }
        YTItem::Album(alb) => {
            if !cfg.explicit_only && cfg.hide_explicit && alb.is_explicit {
                return true;
            }
            if cfg.explicit_only && !alb.is_explicit {
                return true;
            }
            alb.artists.iter().any(|a| {
                a.id.as_deref()
                    .is_some_and(|id| cfg.blocked_artist_ids.contains(id))
                    || {
                        let norm = normalize_artist_name(&a.name);
                        cfg.blocked_artist_names.contains(&norm)
                            || (cfg.ai_slop_enabled && cfg.ai_slop_blocked_artists.contains(&norm))
                    }
            })
        }
        YTItem::Podcast(_) | YTItem::Episode(_) => cfg.hide_podcasts,
        YTItem::Playlist(_) | YTItem::Browse(_) => false,
    }
}

pub fn filter_songs(songs: Vec<SongItem>, cfg: &ContentFilterConfig) -> Vec<SongItem> {
    songs
        .into_iter()
        .filter(|s| !is_song_blocked(s, cfg))
        .collect()
}

pub fn filter_home_sections(
    sections: Vec<HomeSection>,
    cfg: &ContentFilterConfig,
    user_playlist_ids: &HashSet<String>,
    signed_in: bool,
) -> Vec<HomeSection> {
    let shorts_item_ids: HashSet<String> = if cfg.hide_youtube_shorts {
        sections
            .iter()
            .filter(|s| is_heard_in_shorts_section(s))
            .flat_map(|s| s.items.iter())
            .map(canonical_home_item_id)
            .collect()
    } else {
        HashSet::new()
    };

    let merged = merge_and_deduplicate_home_sections(sections, user_playlist_ids);
    let mut out = Vec::with_capacity(merged.len());

    for mut section in merged {
        if !is_desktop_home_discovery_section(&section, user_playlist_ids) {
            continue;
        }
        if signed_in
            && section
                .browse_id
                .as_deref()
                .is_some_and(|b| b.starts_with("FEmusic_charts"))
        {
            continue;
        }
        if cfg.hide_podcasts && is_podcast_browse_id(section.browse_id.as_deref()) {
            continue;
        }
        if cfg.hide_youtube_shorts && is_heard_in_shorts_section(&section) {
            continue;
        }

        section.items.retain(|item| {
            if is_item_blocked(item, cfg) {
                return false;
            }
            if cfg.hide_youtube_shorts && shorts_item_ids.contains(&canonical_home_item_id(item)) {
                return false;
            }
            true
        });

        if !section.items.is_empty() {
            out.push(section);
        }
    }
    out
}

pub fn merge_and_deduplicate_home_sections(
    sections: Vec<HomeSection>,
    user_playlist_ids: &HashSet<String>,
) -> Vec<HomeSection> {
    if sections.is_empty() {
        return Vec::new();
    }

    let mut result: Vec<HomeSection> = Vec::new();
    let mut first_library_idx: Option<usize> = None;
    let mut seen_destinations: HashMap<(String, Option<String>), usize> = HashMap::new();
    let mut seen_titles: HashMap<String, usize> = HashMap::new();

    for section in sections {
        let is_lib = is_library_section(&section, user_playlist_ids);
        let dest = section
            .browse_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|id| {
                (
                    id.to_string(),
                    section
                        .params
                        .as_deref()
                        .filter(|p| !p.is_empty())
                        .map(str::to_string),
                )
            });
        let title_key = {
            let t = section.title.trim().to_ascii_lowercase();
            (!t.is_empty()).then_some(t)
        };

        let mut seen_ids = HashSet::new();
        let mut unique_items = Vec::new();
        for item in section.items {
            if seen_ids.insert(canonical_home_item_id(&item)) {
                unique_items.push(item);
            }
        }
        if unique_items.is_empty() {
            continue;
        }

        let all_non_podcast = !unique_items.iter().any(|i| {
            matches!(i, YTItem::Podcast(_) | YTItem::Episode(_))
                || matches!(i, YTItem::Song(s) if s.is_podcast())
        });
        if is_lib && all_non_podcast {
            if let Some(idx) = first_library_idx {
                let mut existing_ids: HashSet<String> = result[idx]
                    .items
                    .iter()
                    .map(canonical_home_item_id)
                    .collect();
                for item in unique_items {
                    if existing_ids.insert(canonical_home_item_id(&item)) {
                        result[idx].items.push(item);
                    }
                }
                if let Some(d) = dest {
                    seen_destinations.insert(d.clone(), idx);
                    if d.1.is_none()
                        && let Some(tk) = title_key
                    {
                        seen_titles.insert(tk, idx);
                    }
                } else if let Some(tk) = title_key {
                    seen_titles.insert(tk, idx);
                }
            } else {
                let idx = result.len();
                first_library_idx = Some(idx);
                let has_params = dest.as_ref().is_some_and(|d| d.1.is_some());
                if let Some(d) = dest {
                    seen_destinations.insert(d, idx);
                }
                if !has_params && let Some(tk) = title_key {
                    seen_titles.insert(tk, idx);
                }
                result.push(HomeSection {
                    title: section.title,
                    browse_id: section.browse_id,
                    params: section.params,
                    items: unique_items,
                });
            }
            continue;
        }

        let existing_idx = dest
            .as_ref()
            .and_then(|d| seen_destinations.get(d).copied())
            .or_else(|| {
                if dest.as_ref().is_some_and(|d| d.1.is_some()) {
                    return None;
                }
                title_key.as_ref().and_then(|tk| {
                    let idx = *seen_titles.get(tk)?;
                    let ex_dest = result[idx]
                        .browse_id
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|id| {
                            (
                                id.to_string(),
                                result[idx]
                                    .params
                                    .as_deref()
                                    .filter(|p| !p.is_empty())
                                    .map(str::to_string),
                            )
                        });
                    (dest.is_none() || ex_dest.is_none() || dest == ex_dest).then_some(idx)
                })
            });

        if let Some(idx) = existing_idx {
            let mut existing_ids: HashSet<String> = result[idx]
                .items
                .iter()
                .map(canonical_home_item_id)
                .collect();
            for item in unique_items {
                if existing_ids.insert(canonical_home_item_id(&item)) {
                    result[idx].items.push(item);
                }
            }
        } else {
            let idx = result.len();
            let has_params = dest.as_ref().is_some_and(|d| d.1.is_some());
            if let Some(d) = dest {
                seen_destinations.insert(d, idx);
            }
            if !has_params && let Some(tk) = title_key {
                seen_titles.entry(tk).or_insert(idx);
            }
            result.push(HomeSection {
                title: section.title,
                browse_id: section.browse_id,
                params: section.params,
                items: unique_items,
            });
        }
    }

    result
}
