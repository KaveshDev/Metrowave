use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::models::{
    CachedAudioEntity, PendingScrobble, RecognitionHistory, SpeedDialItem, now_epoch_ms,
};

pub fn upsert_cached_audio(conn: &Connection, entry: &CachedAudioEntity) -> Result<()> {
    conn.execute(
        "INSERT INTO cached_audio (songId, title, artist, album, thumbnailUrl, filePath, mimeType, \
         fileSize, cachedAt, lastAccessedAt, cacheLocation, kind) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) \
         ON CONFLICT(songId) DO UPDATE SET \
           title=excluded.title, artist=excluded.artist, album=excluded.album, \
           thumbnailUrl=excluded.thumbnailUrl, filePath=excluded.filePath, mimeType=excluded.mimeType, \
           fileSize=excluded.fileSize, cachedAt=excluded.cachedAt, \
           lastAccessedAt=excluded.lastAccessedAt, cacheLocation=excluded.cacheLocation, \
           kind=excluded.kind",
        params![
            entry.song_id,
            entry.title,
            entry.artist,
            entry.album,
            entry.thumbnail_url,
            entry.file_path,
            entry.mime_type,
            entry.file_size,
            entry.cached_at,
            entry.last_accessed_at,
            entry.cache_location,
            entry.kind,
        ],
    )?;
    Ok(())
}

pub fn get_cached_audio(conn: &Connection, song_id: &str) -> Result<Option<CachedAudioEntity>> {
    conn.query_row(
        "SELECT songId, title, artist, album, thumbnailUrl, filePath, mimeType, fileSize, \
         cachedAt, lastAccessedAt, cacheLocation, kind FROM cached_audio WHERE songId = ?1",
        params![song_id],
        |r| {
            Ok(CachedAudioEntity {
                song_id: r.get(0)?,
                title: r.get(1)?,
                artist: r.get(2)?,
                album: r.get(3)?,
                thumbnail_url: r.get(4)?,
                file_path: r.get(5)?,
                mime_type: r.get(6)?,
                file_size: r.get(7)?,
                cached_at: r.get(8)?,
                last_accessed_at: r.get(9)?,
                cache_location: r.get(10)?,
                kind: r.get(11)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn all_cached_audio_by_kind(conn: &Connection, kind: &str) -> Result<Vec<CachedAudioEntity>> {
    let mut stmt = conn.prepare(
        "SELECT songId, title, artist, album, thumbnailUrl, filePath, mimeType, fileSize, \
         cachedAt, lastAccessedAt, cacheLocation, kind FROM cached_audio \
         WHERE kind = ?1 ORDER BY lastAccessedAt ASC",
    )?;
    let rows = stmt.query_map(params![kind], |r| {
        Ok(CachedAudioEntity {
            song_id: r.get(0)?,
            title: r.get(1)?,
            artist: r.get(2)?,
            album: r.get(3)?,
            thumbnail_url: r.get(4)?,
            file_path: r.get(5)?,
            mime_type: r.get(6)?,
            file_size: r.get(7)?,
            cached_at: r.get(8)?,
            last_accessed_at: r.get(9)?,
            cache_location: r.get(10)?,
            kind: r.get(11)?,
        })
    })?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn touch_cached_audio(conn: &Connection, song_id: &str) -> Result<()> {
    conn.execute(
        "UPDATE cached_audio SET lastAccessedAt = ?1 WHERE songId = ?2",
        params![now_epoch_ms(), song_id],
    )?;
    Ok(())
}

pub fn delete_cached_audio(conn: &Connection, song_id: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM cached_audio WHERE songId = ?1",
        params![song_id],
    )?;
    Ok(())
}

pub fn total_cache_size_bytes(conn: &Connection, kind: &str) -> Result<i64> {
    conn.query_row(
        "SELECT COALESCE(SUM(fileSize), 0) FROM cached_audio WHERE kind = ?1",
        params![kind],
        |r| r.get(0),
    )
    .map_err(Into::into)
}

pub fn upsert_speed_dial(conn: &Connection, item: &SpeedDialItem) -> Result<()> {
    conn.execute(
        "INSERT INTO speed_dial (id, secondaryId, title, subtitle, subtitleIds, thumbnailUrl, \
         `type`, explicit, `index`, createDate, albumId, albumName, musicVideoType, explicitness) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14) \
         ON CONFLICT(id) DO UPDATE SET \
           secondaryId=excluded.secondaryId, title=excluded.title, subtitle=excluded.subtitle, \
           subtitleIds=excluded.subtitleIds, thumbnailUrl=excluded.thumbnailUrl, \
           `type`=excluded.`type`, explicit=excluded.explicit, `index`=excluded.`index`, \
           createDate=excluded.createDate, albumId=excluded.albumId, albumName=excluded.albumName, \
           musicVideoType=excluded.musicVideoType, explicitness=excluded.explicitness",
        params![
            item.id,
            item.secondary_id,
            item.title,
            item.subtitle,
            item.subtitle_ids,
            item.thumbnail_url,
            item.r#type,
            item.explicit as i64,
            item.index,
            item.create_date,
            item.album_id,
            item.album_name,
            item.music_video_type,
            item.explicitness.map(|b| b as i64),
        ],
    )?;
    Ok(())
}

pub fn speed_dial_items(conn: &Connection) -> Result<Vec<SpeedDialItem>> {
    let mut stmt = conn.prepare(
        "SELECT id, secondaryId, title, subtitle, subtitleIds, thumbnailUrl, `type`, explicit, \
         `index`, createDate, albumId, albumName, musicVideoType, explicitness \
         FROM speed_dial ORDER BY `index` ASC, createDate ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        let expl: Option<i64> = r.get(13)?;
        Ok(SpeedDialItem {
            id: r.get(0)?,
            secondary_id: r.get(1)?,
            title: r.get(2)?,
            subtitle: r.get(3)?,
            subtitle_ids: r.get(4)?,
            thumbnail_url: r.get(5)?,
            r#type: r.get(6)?,
            explicit: r.get::<_, i64>(7)? != 0,
            index: r.get(8)?,
            create_date: r.get(9)?,
            album_id: r.get(10)?,
            album_name: r.get(11)?,
            music_video_type: r.get(12)?,
            explicitness: expl.map(|v| v != 0),
        })
    })?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn delete_speed_dial(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM speed_dial WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn insert_recognition_history(conn: &Connection, item: &RecognitionHistory) -> Result<i64> {
    conn.execute(
        "INSERT INTO recognition_history (trackId, title, artist, album, coverArtUrl, coverArtHqUrl, \
         genre, releaseDate, label, shazamUrl, appleMusicUrl, spotifyUrl, isrc, youtubeVideoId, \
         recognizedAt, liked) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        params![
            item.track_id,
            item.title,
            item.artist,
            item.album,
            item.cover_art_url,
            item.cover_art_hq_url,
            item.genre,
            item.release_date,
            item.label,
            item.shazam_url,
            item.apple_music_url,
            item.spotify_url,
            item.isrc,
            item.youtube_video_id,
            item.recognized_at,
            item.liked as i64,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn recognition_history(conn: &Connection) -> Result<Vec<RecognitionHistory>> {
    let mut stmt = conn.prepare(
        "SELECT id, trackId, title, artist, album, coverArtUrl, coverArtHqUrl, genre, releaseDate, \
         label, shazamUrl, appleMusicUrl, spotifyUrl, isrc, youtubeVideoId, recognizedAt, liked \
         FROM recognition_history ORDER BY recognizedAt DESC, id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(RecognitionHistory {
            id: r.get(0)?,
            track_id: r.get(1)?,
            title: r.get(2)?,
            artist: r.get(3)?,
            album: r.get(4)?,
            cover_art_url: r.get(5)?,
            cover_art_hq_url: r.get(6)?,
            genre: r.get(7)?,
            release_date: r.get(8)?,
            label: r.get(9)?,
            shazam_url: r.get(10)?,
            apple_music_url: r.get(11)?,
            spotify_url: r.get(12)?,
            isrc: r.get(13)?,
            youtube_video_id: r.get(14)?,
            recognized_at: r.get(15)?,
            liked: r.get::<_, i64>(16)? != 0,
        })
    })?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn upsert_pending_scrobble(conn: &Connection, scrobble: &PendingScrobble) -> Result<()> {
    conn.execute(
        "INSERT INTO pending_scrobble (id, provider, account, track, artist, album, albumArtist, \
         duration, timestamp, attemptCount, nextAttemptAtMs) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) \
         ON CONFLICT(id) DO UPDATE SET \
           attemptCount=excluded.attemptCount, nextAttemptAtMs=excluded.nextAttemptAtMs",
        params![
            scrobble.id,
            scrobble.provider,
            scrobble.account,
            scrobble.track,
            scrobble.artist,
            scrobble.album,
            scrobble.album_artist,
            scrobble.duration,
            scrobble.timestamp,
            scrobble.attempt_count,
            scrobble.next_attempt_at_ms,
        ],
    )?;
    Ok(())
}

pub fn due_pending_scrobbles(conn: &Connection, now_ms: i64) -> Result<Vec<PendingScrobble>> {
    let mut stmt = conn.prepare(
        "SELECT id, provider, account, track, artist, album, albumArtist, duration, timestamp, \
         attemptCount, nextAttemptAtMs FROM pending_scrobble \
         WHERE nextAttemptAtMs <= ?1 ORDER BY nextAttemptAtMs ASC, timestamp ASC",
    )?;
    let rows = stmt.query_map(params![now_ms], |r| {
        Ok(PendingScrobble {
            id: r.get(0)?,
            provider: r.get(1)?,
            account: r.get(2)?,
            track: r.get(3)?,
            artist: r.get(4)?,
            album: r.get(5)?,
            album_artist: r.get(6)?,
            duration: r.get(7)?,
            timestamp: r.get(8)?,
            attempt_count: r.get(9)?,
            next_attempt_at_ms: r.get(10)?,
        })
    })?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn delete_pending_scrobble(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM pending_scrobble WHERE id = ?1", params![id])?;
    Ok(())
}
