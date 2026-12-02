use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use metrolist_db::MusicDatabase;
use metrolist_db::dao_cache::{
    all_cached_audio_by_kind, delete_cached_audio, get_cached_audio, total_cache_size_bytes,
    touch_cached_audio, upsert_cached_audio,
};
use metrolist_db::models::{CachedAudioEntity, KIND_CACHE, KIND_DOWNLOAD, now_epoch_ms};
use metrolist_innertube::models::SongItem;
use metrolist_settings::properties::atomic_write_bytes;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadStatus {
    NotDownloaded,
    Queued,
    Downloading,
    Downloaded,
    Failed(String),
}

pub fn sanitize_filename_component(raw: &str) -> String {
    raw.chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            other => other,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Manages LRU cached playback streams backed by SQLite `cached_audio` and disk files.
#[derive(Clone)]
pub struct SongCacheManager {
    db: Arc<MusicDatabase>,
    dir: PathBuf,
}

impl SongCacheManager {
    pub fn new(db: Arc<MusicDatabase>, dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&dir)?;
        Ok(Self { db, dir })
    }

    pub fn cache_dir(&self) -> &Path {
        &self.dir
    }

    pub fn lookup(&self, song_id: &str) -> Result<Option<CachedAudioEntity>> {
        let found = self.db.with_conn(|conn| get_cached_audio(conn, song_id))?;
        if let Some(entry) = found {
            if entry.kind == KIND_CACHE && Path::new(&entry.file_path).is_file() {
                let _ = self.db.with_conn(|conn| touch_cached_audio(conn, song_id));
                return Ok(Some(entry));
            }
            if entry.kind == KIND_CACHE {
                let _ = self.db.with_conn(|conn| delete_cached_audio(conn, song_id));
            }
        }
        Ok(None)
    }

    pub fn store_bytes(
        &self,
        song: &SongItem,
        bytes: &[u8],
        ext: &str,
        mime_type: Option<&str>,
        max_cache_mb: i32,
    ) -> Result<PathBuf> {
        fs::create_dir_all(&self.dir)?;
        let safe_id = sanitize_filename_component(&song.id);
        let safe_ext = sanitize_filename_component(ext.trim_start_matches('.'));
        let ext_suffix = if safe_ext.is_empty() {
            "bin"
        } else {
            &safe_ext
        };
        let path = self.dir.join(format!("{safe_id}.{ext_suffix}"));
        atomic_write_bytes(&path, bytes, false)?;

        let now = now_epoch_ms();
        let artists = song
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let entry = CachedAudioEntity {
            song_id: song.id.clone(),
            title: song.title.clone(),
            artist: artists,
            album: song.album.as_ref().map(|a| a.name.clone()),
            thumbnail_url: song.thumbnail.clone(),
            file_path: path.to_string_lossy().to_string(),
            mime_type: mime_type.map(str::to_string),
            file_size: bytes.len() as i64,
            cached_at: now,
            last_accessed_at: now,
            cache_location: self.dir.to_string_lossy().to_string(),
            kind: KIND_CACHE.into(),
        };
        self.db
            .with_conn(|conn| upsert_cached_audio(conn, &entry))?;
        self.enforce_budget(max_cache_mb)?;
        Ok(path)
    }

    pub fn enforce_budget(&self, max_cache_mb: i32) -> Result<()> {
        if max_cache_mb <= 0 {
            return self.clear();
        }
        let budget_bytes = i64::from(max_cache_mb) * 1024 * 1024;
        let mut total = self
            .db
            .with_conn(|conn| total_cache_size_bytes(conn, KIND_CACHE))?;
        if total <= budget_bytes {
            return Ok(());
        }
        let entries = self
            .db
            .with_conn(|conn| all_cached_audio_by_kind(conn, KIND_CACHE))?;
        for entry in entries {
            if total <= budget_bytes {
                break;
            }
            let _ = fs::remove_file(&entry.file_path);
            let _ = self
                .db
                .with_conn(|conn| delete_cached_audio(conn, &entry.song_id));
            total = (total - entry.file_size).max(0);
        }
        Ok(())
    }

    pub fn total_bytes(&self) -> Result<i64> {
        Ok(self
            .db
            .with_conn(|conn| total_cache_size_bytes(conn, KIND_CACHE))?)
    }

    pub fn clear(&self) -> Result<()> {
        let entries = self
            .db
            .with_conn(|conn| all_cached_audio_by_kind(conn, KIND_CACHE))?;
        for entry in entries {
            let _ = fs::remove_file(&entry.file_path);
            let _ = self
                .db
                .with_conn(|conn| delete_cached_audio(conn, &entry.song_id));
        }
        Ok(())
    }
}

/// Bounded in-memory + disk cover art cache preventing duplicate HTTP image fetches.
#[derive(Clone)]
pub struct ImageCacheManager {
    dir: PathBuf,
    http: reqwest::Client,
    mem: Arc<Mutex<ImageMemCache>>,
}

struct ImageMemCache {
    order: VecDeque<String>,
    map: HashMap<String, Vec<u8>>,
    max_entries: usize,
}

impl ImageCacheManager {
    pub fn new(dir: PathBuf, http: reqwest::Client, max_entries: usize) -> Result<Self> {
        fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            http,
            mem: Arc::new(Mutex::new(ImageMemCache {
                order: VecDeque::new(),
                map: HashMap::new(),
                max_entries: max_entries.max(32),
            })),
        })
    }

    fn disk_path(&self, url: &str) -> PathBuf {
        let hash = fnv1a_64(url.as_bytes());
        self.dir.join(format!("{hash:016x}.img"))
    }

    pub fn get_cached(&self, url: &str) -> Option<Vec<u8>> {
        if let Ok(g) = self.mem.lock()
            && let Some(bytes) = g.map.get(url)
        {
            return Some(bytes.clone());
        }
        let path = self.disk_path(url);
        if path.is_file()
            && let Ok(bytes) = fs::read(&path)
        {
            self.insert_mem(url.to_string(), bytes.clone());
            return Some(bytes);
        }
        None
    }

    pub async fn fetch_or_get(&self, url: &str) -> Option<Vec<u8>> {
        if url.trim().is_empty() {
            return None;
        }
        if let Some(hit) = self.get_cached(url) {
            return Some(hit);
        }
        if Path::new(url).is_file() {
            let bytes = fs::read(url).ok()?;
            self.insert_mem(url.to_string(), bytes.clone());
            return Some(bytes);
        }
        let resp = self.http.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let bytes = resp.bytes().await.ok()?.to_vec();
        if bytes.is_empty() {
            return None;
        }
        let path = self.disk_path(url);
        let _ = atomic_write_bytes(&path, &bytes, false);
        self.insert_mem(url.to_string(), bytes.clone());
        Some(bytes)
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.mem.lock() {
            g.order.clear();
            g.map.clear();
        }
        if let Ok(entries) = fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    fn insert_mem(&self, key: String, bytes: Vec<u8>) {
        let Ok(mut g) = self.mem.lock() else {
            return;
        };
        if !g.map.contains_key(&key) {
            g.order.push_back(key.clone());
        }
        g.map.insert(key, bytes);
        while g.order.len() > g.max_entries {
            if let Some(old) = g.order.pop_front() {
                g.map.remove(&old);
            }
        }
    }
}

/// Manages concurrent offline track downloads and status tracking backed by SQLite.
#[derive(Clone)]
pub struct DownloadManager {
    db: Arc<MusicDatabase>,
    dir: PathBuf,
    statuses: Arc<Mutex<HashMap<String, DownloadStatus>>>,
    permits: Arc<Semaphore>,
}

impl DownloadManager {
    pub fn new(db: Arc<MusicDatabase>, dir: PathBuf, max_concurrent: usize) -> Result<Self> {
        fs::create_dir_all(&dir)?;
        let mut init_statuses = HashMap::new();
        if let Ok(rows) = db.with_conn(|conn| all_cached_audio_by_kind(conn, KIND_DOWNLOAD)) {
            for row in rows {
                if Path::new(&row.file_path).is_file() {
                    init_statuses.insert(row.song_id, DownloadStatus::Downloaded);
                }
            }
        }
        Ok(Self {
            db,
            dir,
            statuses: Arc::new(Mutex::new(init_statuses)),
            permits: Arc::new(Semaphore::new(max_concurrent.clamp(1, 6))),
        })
    }

    pub fn downloads_dir(&self) -> &Path {
        &self.dir
    }

    pub fn permits(&self) -> Arc<Semaphore> {
        Arc::clone(&self.permits)
    }

    pub fn status(&self, song_id: &str) -> DownloadStatus {
        self.statuses
            .lock()
            .expect("dl status")
            .get(song_id)
            .cloned()
            .unwrap_or(DownloadStatus::NotDownloaded)
    }

    pub fn set_status(&self, song_id: &str, status: DownloadStatus) {
        self.statuses
            .lock()
            .expect("dl status")
            .insert(song_id.to_string(), status);
    }

    pub fn downloaded_file(&self, song_id: &str) -> Result<Option<PathBuf>> {
        let entry = self.db.with_conn(|conn| get_cached_audio(conn, song_id))?;
        if let Some(e) = entry
            && e.kind == KIND_DOWNLOAD
        {
            let p = PathBuf::from(&e.file_path);
            if p.is_file() {
                return Ok(Some(p));
            }
        }
        Ok(None)
    }

    pub fn save_downloaded_bytes(
        &self,
        song: &SongItem,
        bytes: &[u8],
        ext: &str,
        mime_type: Option<&str>,
    ) -> Result<PathBuf> {
        fs::create_dir_all(&self.dir)?;
        let safe_id = sanitize_filename_component(&song.id);
        let safe_title = sanitize_filename_component(&song.title);
        let prefix = if safe_title.is_empty() {
            safe_id.clone()
        } else {
            format!("{safe_title} [{safe_id}]")
        };
        let safe_ext = sanitize_filename_component(ext.trim_start_matches('.'));
        let ext_suffix = if safe_ext.is_empty() {
            "m4a"
        } else {
            &safe_ext
        };
        let path = self.dir.join(format!("{prefix}.{ext_suffix}"));
        atomic_write_bytes(&path, bytes, false)?;

        let now = now_epoch_ms();
        let artists = song
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let entry = CachedAudioEntity {
            song_id: song.id.clone(),
            title: song.title.clone(),
            artist: artists,
            album: song.album.as_ref().map(|a| a.name.clone()),
            thumbnail_url: song.thumbnail.clone(),
            file_path: path.to_string_lossy().to_string(),
            mime_type: mime_type.map(str::to_string),
            file_size: bytes.len() as i64,
            cached_at: now,
            last_accessed_at: now,
            cache_location: self.dir.to_string_lossy().to_string(),
            kind: KIND_DOWNLOAD.into(),
        };
        self.db.transaction(|conn| {
            upsert_cached_audio(conn, &entry)?;
            conn.execute(
                "UPDATE song SET isDownloaded = 1, dateDownload = ?1 WHERE id = ?2",
                rusqlite::params![now, song.id],
            )?;
            Ok(())
        })?;
        self.set_status(&song.id, DownloadStatus::Downloaded);
        Ok(path)
    }

    pub fn remove_download(&self, song_id: &str) -> Result<()> {
        if let Some(entry) = self.db.with_conn(|conn| get_cached_audio(conn, song_id))?
            && entry.kind == KIND_DOWNLOAD
        {
            let _ = fs::remove_file(&entry.file_path);
            self.db.transaction(|conn| {
                delete_cached_audio(conn, song_id)?;
                conn.execute(
                    "UPDATE song SET isDownloaded = 0 WHERE id = ?1",
                    rusqlite::params![song_id],
                )?;
                Ok(())
            })?;
        }
        self.set_status(song_id, DownloadStatus::NotDownloaded);
        Ok(())
    }

    pub fn list_downloaded(&self) -> Result<Vec<CachedAudioEntity>> {
        Ok(self
            .db
            .with_conn(|conn| all_cached_audio_by_kind(conn, KIND_DOWNLOAD))?)
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}
