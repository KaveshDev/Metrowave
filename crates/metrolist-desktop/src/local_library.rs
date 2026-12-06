use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use metrolist_core::AppController;
use metrolist_db::dao_song::{upsert_format, upsert_song};
use metrolist_db::models::{FormatEntity, SongEntity, now_epoch_ms};
use metrolist_innertube::models::{ArtistTiny, SongItem};
use metrolist_integrations::extract_youtube_video_id;
use metrolist_media::{is_local_audio_file, scan_local_loudness_db};
use metrolist_settings::keys::{
    LOCAL_AUDIO_FOLDERS_JSON, REPLAYGAIN_LOCAL_SCAN_ENABLED, WATCH_LOCAL_AUDIO_FOLDERS,
};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::{Semaphore, mpsc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DroppedUrlTarget {
    Watch {
        video_id: String,
        playlist_id: Option<String>,
    },
    Playlist {
        id: String,
    },
    Browse {
        id: String,
    },
}

#[derive(Debug, Clone)]
pub enum LocalLibraryEvent {
    FilesSynced {
        added_or_updated: usize,
        scan_songs: Vec<(String, PathBuf)>,
    },
    LoudnessUpdated {
        song_id: String,
    },
}

/// Manages `notify` file system watchers for configured local music folders and
/// a low-priority background ReplayGain / LUFS loudness scanner.
pub struct LocalLibraryWatcher {
    _watchers: Vec<(PathBuf, RecommendedWatcher)>,
    tx: mpsc::UnboundedSender<LocalLibraryEvent>,
    scan_gate: Arc<Semaphore>,
    scanned_paths: Arc<Mutex<HashSet<PathBuf>>>,
}

impl LocalLibraryWatcher {
    pub fn new(tx: mpsc::UnboundedSender<LocalLibraryEvent>) -> Self {
        Self {
            _watchers: Vec::new(),
            tx,
            scan_gate: Arc::new(Semaphore::new(1)),
            scanned_paths: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub fn reload_folders(&mut self, ctrl: &Arc<AppController>) {
        self._watchers.clear();
        if !ctrl.settings.get_bool(WATCH_LOCAL_AUDIO_FOLDERS, true) {
            return;
        }
        let folders = load_watched_folders(ctrl);
        for folder in folders {
            if !folder.exists() {
                continue;
            }
            if let Ok(w) = spawn_folder_watcher(folder.clone(), Arc::clone(ctrl), self.tx.clone()) {
                self._watchers.push((folder, w));
            }
        }
    }

    pub fn enqueue_loudness_scan(&self, ctrl: Arc<AppController>, tracks: Vec<(String, PathBuf)>) {
        if tracks.is_empty() || !ctrl.settings.get_bool(REPLAYGAIN_LOCAL_SCAN_ENABLED, true) {
            return;
        }
        let tx = self.tx.clone();
        let gate = Arc::clone(&self.scan_gate);
        let seen = Arc::clone(&self.scanned_paths);

        tokio::spawn(async move {
            for (song_id, path) in tracks {
                {
                    let guard = seen.lock().expect("seen lock");
                    if guard.contains(&path) {
                        continue;
                    }
                }
                let Ok(_permit) = gate.acquire().await else {
                    break;
                };
                let already_has_gain = ctrl
                    .db
                    .with_conn(|c| {
                        let has: Option<Option<f64>> = c
                            .query_row(
                                "SELECT perceptualLoudnessDb FROM format WHERE id = ?1",
                                [&song_id],
                                |r| r.get(0),
                            )
                            .ok();
                        Ok(has.flatten().is_some())
                    })
                    .unwrap_or(false);
                if already_has_gain {
                    seen.lock().expect("seen lock").insert(path);
                    continue;
                }

                let p_scan = path.clone();
                let res =
                    tokio::task::spawn_blocking(move || scan_local_loudness_db(&p_scan)).await;
                if let Ok(Ok((loud_db, perc_lufs))) = res {
                    let p_str = path.to_string_lossy().to_string();
                    let _ = ctrl.db.with_conn(|c| {
                        let existing_len = std::fs::metadata(&path)
                            .map(|m| m.len() as i64)
                            .unwrap_or(0);
                        upsert_format(
                            c,
                            &FormatEntity {
                                id: song_id.clone(),
                                itag: 0,
                                mime_type: "audio/local".into(),
                                codecs: "local".into(),
                                bitrate: 0,
                                sample_rate: None,
                                content_length: existing_len,
                                loudness_db: Some(loud_db),
                                perceptual_loudness_db: Some(perc_lufs),
                                playback_url: Some(p_str.clone()),
                            },
                        )?;
                        Ok(())
                    });
                    seen.lock().expect("seen lock").insert(path);
                    let _ = tx.send(LocalLibraryEvent::LoudnessUpdated { song_id });
                } else {
                    seen.lock().expect("seen lock").insert(path);
                }
            }
        });
    }
}

pub fn load_watched_folders(ctrl: &AppController) -> Vec<PathBuf> {
    let raw = ctrl.settings.get_string(LOCAL_AUDIO_FOLDERS_JSON, "[]");
    serde_json::from_str::<Vec<String>>(&raw)
        .unwrap_or_default()
        .into_iter()
        .map(PathBuf::from)
        .collect()
}

pub fn save_watched_folders(ctrl: &AppController, folders: &[PathBuf]) {
    let strings: Vec<String> = folders
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    if let Ok(json) = serde_json::to_string(&strings) {
        ctrl.settings.set_string(LOCAL_AUDIO_FOLDERS_JSON, &json);
        let _ = ctrl.settings.flush();
    }
}

pub fn add_watched_folder(ctrl: &AppController, folder: &Path) -> bool {
    let mut current = load_watched_folders(ctrl);
    if current.iter().any(|p| p == folder) {
        return false;
    }
    current.push(folder.to_path_buf());
    save_watched_folders(ctrl, &current);
    true
}

pub fn remove_watched_folder(ctrl: &AppController, folder: &Path) {
    let mut current = load_watched_folders(ctrl);
    current.retain(|p| p != folder);
    save_watched_folders(ctrl, &current);
}

fn spawn_folder_watcher(
    folder: PathBuf,
    ctrl: Arc<AppController>,
    out_tx: mpsc::UnboundedSender<LocalLibraryEvent>,
) -> notify::Result<RecommendedWatcher> {
    let (raw_tx, raw_rx) = std::sync::mpsc::channel::<notify::Result<Event>>();
    let mut watcher = notify::recommended_watcher(move |res| {
        let _ = raw_tx.send(res);
    })?;
    watcher.watch(&folder, RecursiveMode::Recursive)?;

    std::thread::Builder::new()
        .name("metrowave-local-watcher".into())
        .spawn(move || {
            let mut dirty_since: Option<Instant> = None;
            loop {
                let timeout = if dirty_since.is_some() {
                    Duration::from_millis(250)
                } else {
                    Duration::from_secs(60)
                };
                match raw_rx.recv_timeout(timeout) {
                    Ok(Ok(ev)) => {
                        if matches!(
                            ev.kind,
                            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                        ) && ev
                            .paths
                            .iter()
                            .any(|p| p.is_dir() || is_local_audio_file(p))
                        {
                            dirty_since = Some(Instant::now());
                        }
                    }
                    Ok(Err(_)) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }

                if let Some(t) = dirty_since
                    && t.elapsed() >= Duration::from_millis(800)
                {
                    dirty_since = None;
                    let synced = scan_folder_collect_pending(&ctrl, &folder);
                    if !synced.is_empty() {
                        let _ = out_tx.send(LocalLibraryEvent::FilesSynced {
                            added_or_updated: synced.len(),
                            scan_songs: synced,
                        });
                    }
                }
            }
        })
        .ok();

    Ok(watcher)
}

pub fn build_local_song_item(path: &Path) -> SongItem {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Local Audio")
        .to_string();
    let (artist, title) = if let Some((a, t)) = stem.split_once(" - ") {
        (a.trim().to_string(), t.trim().to_string())
    } else {
        ("Local File".to_string(), stem)
    };
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let id = format!("LOCAL_{h:016x}");
    SongItem {
        id,
        title,
        custom_title: None,
        custom_artist: None,
        thumbnail: None,
        artists: vec![ArtistTiny {
            id: None,
            name: artist,
            thumbnail: None,
        }],
        album: None,
        duration: None,
        is_explicit: false,
        playlist_set_video_id: None,
        endpoint_params: None,
        library_add_token: None,
        library_remove_token: None,
        music_video_type: None,
        explicitness: None,
        is_unavailable: false,
        is_uploaded: false,
        is_local: true,
        year: None,
        upload_entity_id: None,
        play_count_text: None,
        is_new: false,
        podcast_id: None,
    }
}

/// Scans `folder` recursively into SQLite and returns `(song_id, path)` pairs for
/// background ReplayGain / loudness scanning.
pub fn scan_folder_collect_pending(ctrl: &AppController, folder: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if is_local_audio_file(&path) {
                let item = import_single_local_file(ctrl, &path);
                out.push((item.id.clone(), path));
            }
        }
    }
    out
}

/// Imports or refreshes one local audio file into SQLite and returns its `SongItem`.
pub fn import_single_local_file(ctrl: &AppController, path: &Path) -> SongItem {
    let item = build_local_song_item(path);
    let mut entity = SongEntity::new(&item.id, &item.title);
    entity.is_local = true;
    entity.in_library = Some(now_epoch_ms());
    let file_len = std::fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0);
    let _ = ctrl.db.with_conn(|c| {
        let (existing_loud, existing_perc): (Option<f64>, Option<f64>) = c
            .query_row(
                "SELECT loudnessDb, perceptualLoudnessDb FROM format WHERE id = ?1",
                [&item.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((None, None));
        upsert_song(c, &entity)?;
        upsert_format(
            c,
            &FormatEntity {
                id: item.id.clone(),
                itag: 0,
                mime_type: "audio/local".into(),
                codecs: "local".into(),
                bitrate: 0,
                sample_rate: None,
                content_length: file_len,
                loudness_db: existing_loud,
                perceptual_loudness_db: existing_perc,
                playback_url: Some(path.to_string_lossy().to_string()),
            },
        )
    });
    item
}

/// Parses a `.url` Windows Internet Shortcut, `.webloc`, or `.txt` file for a YouTube / YouTube Music URL.
pub fn parse_dropped_url_file(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(ext.as_str(), "url" | "txt" | "webloc") {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 64 * 1024 {
        return None;
    }
    let content = std::fs::read_to_string(path).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("URL=")
            .or_else(|| trimmed.strip_prefix("url="))
        {
            let url = rest.trim().to_string();
            if !url.is_empty() {
                return Some(url);
            }
        }
        if let Some(start) = trimmed.find("https://").or_else(|| trimmed.find("http://")) {
            let candidate = trimmed[start..]
                .split(|c: char| c.is_whitespace() || c == '<' || c == '"' || c == '\'')
                .next()?
                .trim();
            if candidate.contains("youtube.com") || candidate.contains("youtu.be") {
                return Some(candidate.to_string());
            }
        }
    }
    None
}

/// Parses a dropped YouTube / YouTube Music URL string into an actionable target.
pub fn parse_youtube_music_url(raw: &str) -> Option<DroppedUrlTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let query_map: HashMap<String, String> = trimmed
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or(q))
        .unwrap_or("")
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
        .collect();

    if let Some(vid) = extract_youtube_video_id(trimmed) {
        let list = query_map.get("list").cloned().filter(|s| !s.is_empty());
        return Some(DroppedUrlTarget::Watch {
            video_id: vid,
            playlist_id: list,
        });
    }

    if let Some(list_id) = query_map.get("list").filter(|s| !s.is_empty()) {
        return Some(DroppedUrlTarget::Playlist {
            id: list_id.clone(),
        });
    }

    if let Some((_, rest)) = trimmed.split_once("/browse/") {
        let id = rest.split(['?', '#', '/']).next().unwrap_or("").trim();
        if !id.is_empty() {
            return Some(DroppedUrlTarget::Browse { id: id.to_string() });
        }
    }

    if let Some((_, rest)) = trimmed.split_once("/playlist/") {
        let id = rest.split(['?', '#', '/']).next().unwrap_or("").trim();
        if !id.is_empty() {
            return Some(DroppedUrlTarget::Playlist { id: id.to_string() });
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ytm_urls_for_drop() {
        assert_eq!(
            parse_youtube_music_url(
                "https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RDdQw4w9WgXcQ"
            ),
            Some(DroppedUrlTarget::Watch {
                video_id: "dQw4w9WgXcQ".into(),
                playlist_id: Some("RDdQw4w9WgXcQ".into()),
            })
        );
        assert_eq!(
            parse_youtube_music_url("https://music.youtube.com/playlist?list=PL123456"),
            Some(DroppedUrlTarget::Playlist {
                id: "PL123456".into(),
            })
        );
        assert_eq!(
            parse_youtube_music_url("https://music.youtube.com/browse/FEmusic_liked_videos"),
            Some(DroppedUrlTarget::Browse {
                id: "FEmusic_liked_videos".into(),
            })
        );
    }
}
