use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use metrolist_settings::{PortableSetting, PortableSettings, SettingType, SettingsStore};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::dao_history::record_history_play;
use crate::dao_playlist::{
    add_song_to_playlist, find_editable_local_playlist_by_name, upsert_playlist,
};
use crate::dao_song::{upsert_album, upsert_artist, upsert_song, upsert_song_artist_map};
use crate::db::MusicDatabase;
use crate::error::{DbError, Result};
use crate::migrations::{
    copy_legacy_backup_tables, database_identity_hash, require_supported_backup_database_version,
    should_convert_restored_database, validate_database_file,
};
use crate::models::{
    AlbumEntity, ArtistEntity, PlaylistEntity, SongArtistMap, SongEntity, now_epoch_ms,
};
use crate::schema::{DATABASE_VERSION, IDENTITY_HASH, apply_v68_schema};

pub const BACKUP_MANIFEST_ENTRY: &str = "backup.json";
pub const BACKUP_DATABASE_ENTRY: &str = "song.db";
pub const BACKUP_SETTINGS_ENTRY: &str = "settings.json";
pub const BACKUP_LEGACY_ALIASES_ENTRY: &str = "artist_name_aliases.json";

pub mod backup_limits {
    pub const ENTRY_COUNT: usize = 32;
    pub const MANIFEST_BYTES: usize = 64 * 1024;
    pub const SETTINGS_BYTES: usize = 10 * 1024 * 1024;
    pub const DATABASE_BYTES: usize = 512 * 1024 * 1024;
    pub const UNKNOWN_ENTRY_BYTES: usize = 1024 * 1024;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BackupPlatform {
    Android,
    Desktop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupManifest {
    pub format_version: i32,
    pub platform: BackupPlatform,
    pub database_version: Option<i32>,
}

impl BackupManifest {
    pub const CURRENT_FORMAT_VERSION: i32 = 2;

    pub fn require_supported_format(&self) -> Result<()> {
        if self.format_version != Self::CURRENT_FORMAT_VERSION {
            return Err(DbError::InvalidData(format!(
                "Unsupported backup format version {}",
                self.format_version
            )));
        }
        Ok(())
    }
}

/// Ensures backup destination is never the live database or one of its SQLite sidecars.
pub fn ensure_safe_backup_destination(live_db: &Path, dest: &Path) -> Result<()> {
    let live_str = live_db.to_string_lossy();
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let forbidden = PathBuf::from(format!("{live_str}{suffix}"));
        if dest == forbidden {
            return Err(DbError::InvalidData(format!(
                "Refusing to overwrite live database path {}",
                dest.display()
            )));
        }
    }
    Ok(())
}

/// Exports a Metrolist v2 `.m3backup` / `.zip` archive containing manifest, SQLite DB, and settings.
pub fn export_backup(
    db: &MusicDatabase,
    settings: &SettingsStore,
    destination: &Path,
) -> Result<()> {
    if let Some(live) = db.path() {
        ensure_safe_backup_destination(live, destination)?;
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let snapshot_tmp = destination.with_extension("db.snap.tmp");
    let _ = std::fs::remove_file(&snapshot_tmp);
    db.vacuum_into(&snapshot_tmp)?;

    let out_tmp = destination.with_extension("zip.tmp");
    let _ = std::fs::remove_file(&out_tmp);

    let res = (|| -> Result<()> {
        let file = std::fs::File::create(&out_tmp)?;
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        let manifest = BackupManifest {
            format_version: BackupManifest::CURRENT_FORMAT_VERSION,
            platform: BackupPlatform::Desktop,
            database_version: Some(DATABASE_VERSION),
        };
        zip.start_file(BACKUP_MANIFEST_ENTRY, options)?;
        zip.write_all(serde_json::to_string(&manifest)?.as_bytes())?;

        let portable = settings.export_portable_settings();
        zip.start_file(BACKUP_SETTINGS_ENTRY, options)?;
        zip.write_all(serde_json::to_string(&portable)?.as_bytes())?;

        zip.start_file(BACKUP_DATABASE_ENTRY, options)?;
        let mut snap = std::fs::File::open(&snapshot_tmp)?;
        std::io::copy(&mut snap, &mut zip)?;

        zip.finish()?;
        Ok(())
    })();

    let _ = std::fs::remove_file(&snapshot_tmp);
    res?;
    if destination.exists() {
        std::fs::remove_file(destination)?;
    }
    std::fs::rename(&out_tmp, destination)?;
    Ok(())
}

fn validate_safe_zip_entry_name(name: &str) -> Result<()> {
    let p = Path::new(name);
    if p.is_absolute() {
        return Err(DbError::InvalidData(format!(
            "Unsafe archive entry path `{name}`"
        )));
    }
    for comp in p.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(DbError::InvalidData(format!(
                "Unsafe archive entry path `{name}`"
            )));
        }
    }
    Ok(())
}

fn read_limited_entry(
    entry: &mut zip::read::ZipFile<'_, std::fs::File>,
    limit: usize,
) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = entry.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        if buf.len() + n > limit {
            return Err(DbError::InvalidData(
                "Backup archive entry exceeds size limit".into(),
            ));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok(buf)
}

/// Validates and extracts a `.zip`/`.m3backup` archive into `restore_dir`, converting legacy DBs to v68.
pub fn stage_restore_archive(source_archive: &Path, restore_dir: &Path) -> Result<()> {
    let file = std::fs::File::open(source_archive)?;
    let mut zip = ZipArchive::new(file)?;
    if zip.len() > backup_limits::ENTRY_COUNT {
        return Err(DbError::InvalidData(
            "Backup contains too many entries".into(),
        ));
    }

    let mut manifest_count = 0usize;
    let mut manifest: Option<BackupManifest> = None;
    let mut settings_bytes: Option<Vec<u8>> = None;
    let mut aliases_bytes: Option<Vec<u8>> = None;
    let mut db_bytes: Option<Vec<u8>> = None;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.name()?.into_owned();
        validate_safe_zip_entry_name(&name)?;
        if entry.is_dir() {
            continue;
        }
        match name.as_str() {
            BACKUP_MANIFEST_ENTRY => {
                manifest_count += 1;
                if manifest_count > 1 {
                    return Err(DbError::InvalidData(
                        "Backup contains duplicate manifests".into(),
                    ));
                }
                let bytes = read_limited_entry(&mut entry, backup_limits::MANIFEST_BYTES)?;
                let m: BackupManifest = serde_json::from_slice(&bytes)?;
                m.require_supported_format()?;
                if let Some(v) = m.database_version {
                    require_supported_backup_database_version(v, DATABASE_VERSION)?;
                }
                manifest = Some(m);
            }
            BACKUP_SETTINGS_ENTRY => {
                settings_bytes = Some(read_limited_entry(
                    &mut entry,
                    backup_limits::SETTINGS_BYTES,
                )?);
            }
            BACKUP_LEGACY_ALIASES_ENTRY => {
                aliases_bytes = Some(read_limited_entry(
                    &mut entry,
                    backup_limits::SETTINGS_BYTES,
                )?);
            }
            BACKUP_DATABASE_ENTRY => {
                db_bytes = Some(read_limited_entry(
                    &mut entry,
                    backup_limits::DATABASE_BYTES,
                )?);
            }
            _ => {
                let _ = read_limited_entry(&mut entry, backup_limits::UNKNOWN_ENTRY_BYTES)?;
            }
        }
    }

    if manifest.is_none() && db_bytes.is_none() && settings_bytes.is_none() {
        return Err(DbError::InvalidData(
            "Backup archive has no usable payload".into(),
        ));
    }

    if restore_dir.exists() {
        std::fs::remove_dir_all(restore_dir)?;
    }
    std::fs::create_dir_all(restore_dir)?;

    if let Some(sb) = settings_bytes {
        let mut portable: PortableSettings = serde_json::from_slice(&sb)?;
        if let Some(ab) = aliases_bytes
            && let Ok(alias_str) = String::from_utf8(ab)
        {
            portable
                .entries
                .retain(|e| e.key != metrolist_settings::keys::ARTIST_NAME_ALIASES_JSON);
            portable.entries.push(PortableSetting {
                key: metrolist_settings::keys::ARTIST_NAME_ALIASES_JSON.into(),
                kind: SettingType::STRING,
                value: alias_str,
            });
        }
        SettingsStore::validate_portable_settings(&portable)?;
        std::fs::write(
            restore_dir.join(BACKUP_SETTINGS_ENTRY),
            serde_json::to_string(&portable)?,
        )?;
    }

    if let Some(dbb) = db_bytes {
        let raw_db = restore_dir.join("raw-song.db");
        std::fs::write(&raw_db, &dbb)?;
        let backup_ver = validate_database_file(&raw_db)?;
        let backup_hash = database_identity_hash(&raw_db)?;
        let needs_conv = should_convert_restored_database(
            backup_ver,
            backup_hash.as_deref(),
            DATABASE_VERSION,
            Some(IDENTITY_HASH),
        )?;

        let staged_db = restore_dir.join(BACKUP_DATABASE_ENTRY);
        if needs_conv {
            let conn = Connection::open(&staged_db)?;
            apply_v68_schema(&conn)?;
            copy_legacy_backup_tables(&conn, &raw_db, backup_ver)?;
            drop(conn);
            let _ = std::fs::remove_file(&raw_db);
        } else {
            std::fs::rename(&raw_db, &staged_db)?;
        }
        let converted_ver = validate_database_file(&staged_db)?;
        if converted_ver != DATABASE_VERSION {
            return Err(DbError::InvalidData(
                "Converted backup version mismatch".into(),
            ));
        }
    }

    std::fs::write(restore_dir.join("ready"), "1")?;
    Ok(())
}

/// Applies a staged pending restore onto `live_db_path` and `settings`, rolling back on failure.
pub fn apply_pending_restore(
    restore_dir: &Path,
    live_db_path: &Path,
    settings: &mut SettingsStore,
) -> Result<bool> {
    let ready_marker = restore_dir.join("ready");
    if !ready_marker.is_file() {
        return Ok(false);
    }

    let prev_settings_path = restore_dir.join("previous-settings.json");
    let install_started = restore_dir.join("installation-started");
    let started = install_started.is_file();

    let prev_settings: PortableSettings = if prev_settings_path.is_file() {
        let raw = std::fs::read(&prev_settings_path)?;
        match serde_json::from_slice(&raw) {
            Ok(p) => p,
            Err(e) if started => return Err(e.into()),
            Err(_) => {
                let snap = settings.export_portable_settings();
                std::fs::write(&prev_settings_path, serde_json::to_string(&snap)?)?;
                snap
            }
        }
    } else {
        if started {
            return Err(DbError::InvalidData(
                "Cannot recreate rollback settings after installation began".into(),
            ));
        }
        let snap = settings.export_portable_settings();
        std::fs::write(&prev_settings_path, serde_json::to_string(&snap)?)?;
        snap
    };

    let staged_settings = restore_dir
        .join(BACKUP_SETTINGS_ENTRY)
        .is_file()
        .then(|| -> Result<PortableSettings> {
            let bytes = std::fs::read(restore_dir.join(BACKUP_SETTINGS_ENTRY))?;
            let p: PortableSettings = serde_json::from_slice(&bytes)?;
            SettingsStore::validate_portable_settings(&p)?;
            Ok(p)
        })
        .transpose()?;

    std::fs::write(&install_started, "1")?;

    let staged_db = restore_dir.join(BACKUP_DATABASE_ENTRY);
    let prev_db = PathBuf::from(format!("{}.restore-backup", live_db_path.display()));
    let had_db = live_db_path.is_file();

    let res = (|| -> Result<()> {
        if staged_db.is_file() {
            if let Some(parent) = live_db_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if had_db {
                std::fs::copy(live_db_path, &prev_db)?;
            }
            for suffix in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{}", live_db_path.display(), suffix));
            }
            std::fs::copy(&staged_db, live_db_path)?;
            let opened = MusicDatabase::open(live_db_path)?;
            let _events = opened.with_conn(crate::dao_history::event_count)?;
            drop(opened);
        }

        if let Some(ref p) = staged_settings {
            settings.import_portable_settings(p)?;
        }
        Ok(())
    })();

    if let Err(err) = res {
        if had_db && prev_db.is_file() {
            let _ = std::fs::copy(&prev_db, live_db_path);
        }
        let _ = settings.restore_backup_settings_snapshot(&prev_settings);
        return Err(err);
    }

    let _ = std::fs::remove_file(&prev_db);
    let _ = std::fs::remove_dir_all(restore_dir);
    Ok(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForeignLibraryFamily {
    InnerTune,
    ViMusic,
    Kreate,
    SimpMusic,
    Prism,
}

#[derive(Debug, Clone)]
pub struct ForeignImportSummary {
    pub family: ForeignLibraryFamily,
    pub songs: usize,
    pub playlists: usize,
    pub plays: usize,
}

fn foreign_table_columns(conn: &Connection) -> Result<HashMap<String, HashSet<String>>> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
    )?;
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut map = HashMap::new();
    for t in tables {
        let mut col_stmt = conn.prepare(&format!(
            "PRAGMA table_info(\"{}\")",
            t.replace('"', "\"\"")
        ))?;
        let cols: HashSet<String> = col_stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<std::result::Result<Vec<_>, _>>()?
            .into_iter()
            .map(|c| c.to_lowercase())
            .collect();
        map.insert(t.to_lowercase(), cols);
    }
    Ok(map)
}

pub fn detect_foreign_library_family(
    foreign_db_path: &Path,
) -> Result<Option<ForeignLibraryFamily>> {
    let conn = Connection::open_with_flags(foreign_db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let tables = foreign_table_columns(&conn)?;
    let has = |t: &str, cols: &[&str]| -> bool {
        tables
            .get(&t.to_lowercase())
            .is_some_and(|set| cols.iter().all(|c| set.contains(&c.to_lowercase())))
    };
    let family = if has("song", &["id", "title", "liked"])
        && has("playlist", &["id", "name"])
        && has("playlist_song_map", &["playlistId", "songId", "position"])
    {
        Some(ForeignLibraryFamily::InnerTune)
    } else if has("song", &["id", "title", "likedAt", "totalPlayTimeMs"])
        && has("playlist", &["id", "name"])
        && has("songplaylistmap", &["songId", "playlistId", "position"])
    {
        Some(ForeignLibraryFamily::ViMusic)
    } else if has("songs", &["id", "title", "liked_at", "total_playtime"])
        && has("playlists", &["id", "name"])
        && has("song_playlist_map", &["song_id", "playlist_id", "position"])
    {
        Some(ForeignLibraryFamily::Kreate)
    } else if has("song", &["videoId", "title", "liked"])
        && has("local_playlist", &["id", "title"])
        && has(
            "pair_song_local_playlist",
            &["playlistId", "songId", "position"],
        )
    {
        Some(ForeignLibraryFamily::SimpMusic)
    } else if has(
        "songs",
        &[
            "id",
            "title",
            "artistName",
            "durationSec",
            "liked",
            "likedAt",
            "lastPlayed",
        ],
    ) && has("play_events", &["id", "songId", "timestamp", "playedMs"])
    {
        Some(ForeignLibraryFamily::Prism)
    } else {
        None
    };
    Ok(family)
}

pub fn is_youtube_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Imports a supported third-party music SQLite library (`InnerTune`/`ViMusic`/`Kreate`/`SimpMusic`/`Prism`).
pub fn import_foreign_sqlite_library(
    db: &MusicDatabase,
    foreign_db_path: &Path,
) -> Result<ForeignImportSummary> {
    let family = detect_foreign_library_family(foreign_db_path)?
        .ok_or(DbError::UnsupportedForeignLibrary)?;
    let src = Connection::open_with_flags(foreign_db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;

    let mut summary = ForeignImportSummary {
        family,
        songs: 0,
        playlists: 0,
        plays: 0,
    };

    db.transaction(|dst| {
        let now = now_epoch_ms();
        match family {
            ForeignLibraryFamily::Prism => {
                let mut stmt = src.prepare(
                    "SELECT id, title, artistName, artistId, albumTitle, albumId, durationSec, \
                     thumbnail, isVideo, liked, likedAt, primaryArtist FROM songs",
                )?;
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    let id: String = r.get(0)?;
                    if !is_youtube_video_id(&id) {
                        continue;
                    }
                    let title: String = r.get(1)?;
                    let artist_name: String = r.get(2)?;
                    let artist_id: Option<String> = r.get(3)?;
                    let album_title: Option<String> = r.get(4)?;
                    let album_id: Option<String> = r.get(5)?;
                    let duration_sec: i32 = r.get(6)?;
                    let thumbnail: Option<String> = r.get(7)?;
                    let is_video: bool = r.get::<_, i64>(8)? != 0;
                    let liked: bool = r.get::<_, i64>(9)? != 0;
                    let liked_at: i64 = r.get(10)?;
                    let primary_artist: String = r.get(11)?;

                    let mut song = SongEntity::new(&id, &title);
                    song.duration = if duration_sec > 0 { duration_sec } else { -1 };
                    song.thumbnail_url = thumbnail;
                    song.album_id = album_id.clone();
                    song.album_name = album_title.clone();
                    song.is_video = is_video;
                    song.liked = liked;
                    song.liked_date = (liked && liked_at > 0).then_some(liked_at);
                    song.in_library = Some(now);
                    upsert_song(dst, &song)?;
                    summary.songs += 1;

                    let credit_name = if !primary_artist.is_empty() {
                        primary_artist
                    } else {
                        artist_name
                    };
                    if !credit_name.is_empty() {
                        let aid = artist_id
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| format!("LA_PRISM_{}", summary.songs));
                        upsert_artist(dst, &ArtistEntity::new(&aid, &credit_name))?;
                        upsert_song_artist_map(
                            dst,
                            &SongArtistMap {
                                song_id: id.clone(),
                                artist_id: aid,
                                position: 0,
                            },
                        )?;
                    }
                    if let (Some(al_id), Some(al_name)) = (album_id, album_title)
                        && !al_id.is_empty()
                    {
                        upsert_album(dst, &AlbumEntity::new(&al_id, &al_name))?;
                    }
                }

                let mut ev_stmt = src.prepare(
                    "SELECT songId, timestamp, playedMs, source FROM play_events WHERE excluded = 0",
                )?;
                let mut ev_rows = ev_stmt.query([])?;
                while let Some(r) = ev_rows.next()? {
                    let sid: String = r.get(0)?;
                    if !is_youtube_video_id(&sid) {
                        continue;
                    }
                    let ts: i64 = r.get(1)?;
                    let played_ms: i64 = r.get(2)?;
                    let _ = record_history_play(
                        dst,
                        &sid,
                        "",
                        "",
                        None,
                        None,
                        None,
                        None,
                        None,
                        played_ms,
                        played_ms > 0,
                        "FOREIGN_IMPORT",
                        ts,
                        None,
                        false,
                        None,
                        None,
                        0,
                    )?;
                    summary.plays += 1;
                }
            }
            ForeignLibraryFamily::InnerTune => {
                let mut s_stmt = src.prepare(
                    "SELECT id, title, duration, thumbnailUrl, albumId, albumName, liked, likedDate, \
                     totalPlayTime, inLibrary FROM song",
                )?;
                let mut s_rows = s_stmt.query([])?;
                while let Some(r) = s_rows.next()? {
                    let id: String = r.get(0)?;
                    let mut song = SongEntity::new(&id, r.get::<_, String>(1)?);
                    song.duration = r.get(2)?;
                    song.thumbnail_url = r.get(3)?;
                    song.album_id = r.get(4)?;
                    song.album_name = r.get(5)?;
                    song.liked = r.get::<_, i64>(6)? != 0;
                    song.liked_date = r.get(7)?;
                    song.total_play_time = r.get(8)?;
                    song.in_library = r.get(9)?;
                    upsert_song(dst, &song)?;
                    summary.songs += 1;
                }
                let mut p_stmt = src.prepare("SELECT id, name FROM playlist")?;
                let mut p_rows = p_stmt.query([])?;
                while let Some(r) = p_rows.next()? {
                    let src_pid: String = r.get(0)?;
                    let name: String = r.get(1)?;
                    let dst_pid = match find_editable_local_playlist_by_name(dst, &name)? {
                        Some(existing) => existing.id,
                        None => {
                            let p = PlaylistEntity::new(format!("LP_IMP_{}", summary.playlists + 1), &name);
                            let id = p.id.clone();
                            upsert_playlist(dst, &p)?;
                            id
                        }
                    };
                    let mut m_stmt = src.prepare(
                        "SELECT songId FROM playlist_song_map WHERE playlistId = ?1 ORDER BY position",
                    )?;
                    let mut m_rows = m_stmt.query(params![src_pid])?;
                    while let Some(mr) = m_rows.next()? {
                        let sid: String = mr.get(0)?;
                        let _ = add_song_to_playlist(dst, &dst_pid, &sid, None);
                    }
                    summary.playlists += 1;
                }
            }
            ForeignLibraryFamily::ViMusic | ForeignLibraryFamily::Kreate | ForeignLibraryFamily::SimpMusic => {
                let (song_sql, playlist_sql, map_sql) = match family {
                    ForeignLibraryFamily::ViMusic => (
                        "SELECT id, title, thumbnailUrl, likedAt, totalPlayTimeMs FROM song",
                        "SELECT id, name FROM playlist",
                        "SELECT songId FROM songplaylistmap WHERE playlistId = ?1 ORDER BY position",
                    ),
                    ForeignLibraryFamily::Kreate => (
                        "SELECT id, title, thumbnail_url, liked_at, total_playtime FROM songs",
                        "SELECT id, name FROM playlists",
                        "SELECT song_id FROM song_playlist_map WHERE playlist_id = ?1 ORDER BY position",
                    ),
                    ForeignLibraryFamily::SimpMusic => (
                        "SELECT videoId, title, thumbnails, CASE WHEN liked = 1 THEN 1 ELSE NULL END, 0 FROM song",
                        "SELECT id, title FROM local_playlist",
                        "SELECT songId FROM pair_song_local_playlist WHERE playlistId = ?1 ORDER BY position",
                    ),
                    _ => unreachable!(),
                };
                let mut s_stmt = src.prepare(song_sql)?;
                let mut s_rows = s_stmt.query([])?;
                while let Some(r) = s_rows.next()? {
                    let id: String = r.get(0)?;
                    let title: String = r.get(1)?;
                    let thumb: Option<String> = r.get(2)?;
                    let liked_at: Option<i64> = r.get(3)?;
                    let play_ms: i64 = r.get(4)?;
                    let mut song = SongEntity::new(&id, &title);
                    song.thumbnail_url = thumb;
                    song.liked = liked_at.is_some();
                    song.liked_date = liked_at;
                    song.total_play_time = play_ms;
                    song.in_library = Some(now);
                    upsert_song(dst, &song)?;
                    summary.songs += 1;
                }
                let mut p_stmt = src.prepare(playlist_sql)?;
                let mut p_rows = p_stmt.query([])?;
                while let Some(r) = p_rows.next()? {
                    let src_pid: String = r.get::<_, rusqlite::types::Value>(0).map(|v| match v {
                        rusqlite::types::Value::Integer(i) => i.to_string(),
                        rusqlite::types::Value::Text(s) => s,
                        _ => String::new(),
                    })?;
                    let name: String = r.get(1)?;
                    let dst_pid = format!("LP_IMP_{}", summary.playlists + 1);
                    upsert_playlist(dst, &PlaylistEntity::new(&dst_pid, &name))?;
                    let mut m_stmt = src.prepare(map_sql)?;
                    let mut m_rows = m_stmt.query(params![src_pid])?;
                    while let Some(mr) = m_rows.next()? {
                        let sid: String = mr.get(0)?;
                        let _ = add_song_to_playlist(dst, &dst_pid, &sid, None);
                    }
                    summary.playlists += 1;
                }
            }
        }
        Ok(())
    })?;

    Ok(summary)
}
