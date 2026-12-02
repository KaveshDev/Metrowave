use std::collections::HashMap;

use metrolist_settings::PlaylistSortType;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::dao_song::{SONG_SELECT_COLS, hydrate_songs, song_from_row};
use crate::error::Result;
use crate::models::{
    ImportTrackMatch, Playlist, PlaylistEntity, PlaylistSong, PlaylistSongMap, SetVideoIdEntity,
    Song,
};
use crate::schema::SQLITE_MAX_BIND_PARAMETERS;

const PLAYLIST_SELECT_COLS: &str = "playlist.id, playlist.name, playlist.browseId, playlist.createdAt, \
    playlist.lastUpdateTime, playlist.isEditable, playlist.bookmarkedAt, playlist.remoteSongCount, \
    playlist.playEndpointParams, playlist.thumbnailUrl, playlist.shuffleEndpointParams, \
    playlist.radioEndpointParams, playlist.isLocal, playlist.isAutoSync, playlist.description, \
    playlist.customThumbnailUrl, playlist.remoteHeader";

fn playlist_from_row(row: &Row<'_>) -> rusqlite::Result<PlaylistEntity> {
    Ok(PlaylistEntity {
        id: row.get(0)?,
        name: row.get(1)?,
        browse_id: row.get(2)?,
        created_at: row.get(3)?,
        last_update_time: row.get(4)?,
        is_editable: row.get::<_, i64>(5)? != 0,
        bookmarked_at: row.get(6)?,
        remote_song_count: row.get(7)?,
        play_endpoint_params: row.get(8)?,
        thumbnail_url: row.get(9)?,
        shuffle_endpoint_params: row.get(10)?,
        radio_endpoint_params: row.get(11)?,
        is_local: row.get::<_, i64>(12)? != 0,
        is_auto_sync: row.get::<_, i64>(13)? != 0,
        description: row.get(14)?,
        custom_thumbnail_url: row.get(15)?,
        remote_header: row.get(16)?,
    })
}

pub fn normalize_playlist_id(id: &str) -> &str {
    id.strip_prefix("VL").unwrap_or(id)
}

pub fn upsert_playlist(conn: &Connection, p: &PlaylistEntity) -> Result<()> {
    conn.execute(
        "INSERT INTO playlist (id, name, browseId, createdAt, lastUpdateTime, isEditable, bookmarkedAt, \
         remoteSongCount, playEndpointParams, thumbnailUrl, shuffleEndpointParams, radioEndpointParams, \
         isLocal, isAutoSync, description, customThumbnailUrl, remoteHeader) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17) \
         ON CONFLICT(id) DO UPDATE SET \
           name=excluded.name, browseId=excluded.browseId, createdAt=excluded.createdAt, \
           lastUpdateTime=excluded.lastUpdateTime, isEditable=excluded.isEditable, \
           bookmarkedAt=excluded.bookmarkedAt, remoteSongCount=excluded.remoteSongCount, \
           playEndpointParams=excluded.playEndpointParams, thumbnailUrl=excluded.thumbnailUrl, \
           shuffleEndpointParams=excluded.shuffleEndpointParams, radioEndpointParams=excluded.radioEndpointParams, \
           isLocal=excluded.isLocal, isAutoSync=excluded.isAutoSync, description=excluded.description, \
           customThumbnailUrl=excluded.customThumbnailUrl, remoteHeader=excluded.remoteHeader",
        params![
            p.id,
            p.name,
            p.browse_id,
            p.created_at,
            p.last_update_time,
            p.is_editable as i64,
            p.bookmarked_at,
            p.remote_song_count,
            p.play_endpoint_params,
            p.thumbnail_url,
            p.shuffle_endpoint_params,
            p.radio_endpoint_params,
            p.is_local as i64,
            p.is_auto_sync as i64,
            p.description,
            p.custom_thumbnail_url,
            p.remote_header,
        ],
    )?;
    Ok(())
}

pub fn find_playlist_entity(conn: &Connection, id: &str) -> Result<Option<PlaylistEntity>> {
    let norm = normalize_playlist_id(id);
    conn.query_row(
        &format!(
            "SELECT {PLAYLIST_SELECT_COLS} FROM playlist \
             WHERE id = ?1 OR browseId = ?1 OR browseId = ?2 OR browseId = ('VL' || ?2) \
             LIMIT 1"
        ),
        params![id, norm],
        playlist_from_row,
    )
    .optional()
    .map_err(Into::into)
}

pub fn find_editable_local_playlist_by_name(
    conn: &Connection,
    name: &str,
) -> Result<Option<PlaylistEntity>> {
    conn.query_row(
        &format!(
            "SELECT {PLAYLIST_SELECT_COLS} FROM playlist \
             WHERE name = ?1 COLLATE NOCASE AND browseId IS NULL AND isEditable = 1 \
             ORDER BY rowId LIMIT 1"
        ),
        params![name],
        playlist_from_row,
    )
    .optional()
    .map_err(Into::into)
}

pub fn delete_playlist_by_id(conn: &Connection, id: &str) -> Result<()> {
    let norm = normalize_playlist_id(id);
    conn.execute(
        "DELETE FROM playlist WHERE id = ?1 OR browseId = ?1 OR browseId = ?2 OR browseId = ('VL' || ?2)",
        params![id, norm],
    )?;
    Ok(())
}

pub fn playlists(
    conn: &Connection,
    sort_type: PlaylistSortType,
    descending: bool,
) -> Result<Vec<Playlist>> {
    let order = match sort_type {
        PlaylistSortType::CREATE_DATE => "COALESCE(playlist.createdAt, playlist.rowId)",
        PlaylistSortType::NAME => "playlist.name COLLATE NOCASE",
        PlaylistSortType::SONG_COUNT => "songCount",
        PlaylistSortType::LAST_UPDATED => {
            "COALESCE(playlist.lastUpdateTime, playlist.createdAt, 0)"
        }
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT {PLAYLIST_SELECT_COLS}, \
         (SELECT COUNT(*) FROM playlist_song_map WHERE playlistId = playlist.id) AS songCount \
         FROM playlist \
         WHERE playlist.bookmarkedAt IS NOT NULL \
         ORDER BY {order}"
    ))?;
    let mut rows: Vec<(PlaylistEntity, i32)> = stmt
        .query_map([], |r| Ok((playlist_from_row(r)?, r.get(17)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if descending {
        rows.reverse();
    }
    let ids: Vec<&str> = rows.iter().map(|(p, _)| p.id.as_str()).collect();
    let mut thumbs = playlist_preview_thumbnails_batch(conn, &ids)?;

    Ok(rows
        .into_iter()
        .map(|(playlist, song_count)| {
            let thumbnails = thumbs.remove(&playlist.id).unwrap_or_default();
            Playlist {
                playlist,
                song_count,
                thumbnails,
            }
        })
        .collect())
}

pub fn playlist_preview_thumbnails_batch(
    conn: &Connection,
    playlist_ids: &[&str],
) -> Result<HashMap<String, Vec<String>>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for batch in playlist_ids.chunks(250) {
        let sql = batch
            .iter()
            .map(|_| {
                "SELECT ? AS playlistId, thumbnailUrl FROM (\
                 SELECT song.thumbnailUrl FROM playlist_song_map \
                 JOIN song ON song.id = playlist_song_map.songId \
                 WHERE playlist_song_map.playlistId = ? \
                   AND song.thumbnailUrl IS NOT NULL AND song.thumbnailUrl != '' \
                 GROUP BY song.thumbnailUrl ORDER BY MIN(playlist_song_map.position) LIMIT 4)"
            })
            .collect::<Vec<_>>()
            .join(" UNION ALL ");
        let mut params_vec: Vec<&str> = Vec::with_capacity(batch.len() * 2);
        for id in batch {
            params_vec.push(id);
            params_vec.push(id);
        }
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(params_vec.iter()))?;
        while let Some(row) = rows.next()? {
            let pid: String = row.get(0)?;
            let url: String = row.get(1)?;
            out.entry(pid).or_default().push(url);
        }
    }
    Ok(out)
}

pub fn next_playlist_position(conn: &Connection, playlist_id: &str) -> Result<i32> {
    let next: i32 = conn.query_row(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM playlist_song_map WHERE playlistId = ?1",
        params![playlist_id],
        |r| r.get(0),
    )?;
    Ok(next)
}

pub fn add_song_to_playlist(
    conn: &Connection,
    playlist_id: &str,
    song_id: &str,
    set_video_id: Option<&str>,
) -> Result<i64> {
    let pos = next_playlist_position(conn, playlist_id)?;
    conn.execute(
        "INSERT INTO playlist_song_map (playlistId, songId, position, setVideoId) VALUES (?1, ?2, ?3, ?4)",
        params![playlist_id, song_id, pos, set_video_id],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn playlist_songs(conn: &Connection, playlist_id: &str) -> Result<Vec<PlaylistSong>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT m.id, m.playlistId, m.songId, m.position, m.setVideoId, {SONG_SELECT_COLS} \
         FROM playlist_song_map m \
         JOIN song ON song.id = m.songId \
         WHERE m.playlistId = ?1 \
         ORDER BY m.position, m.id"
    ))?;
    let mut maps = Vec::new();
    let mut entities = Vec::new();
    let mut rows = stmt.query(params![playlist_id])?;
    while let Some(row) = rows.next()? {
        maps.push(PlaylistSongMap {
            id: row.get(0)?,
            playlist_id: row.get(1)?,
            song_id: row.get(2)?,
            position: row.get(3)?,
            set_video_id: row.get(4)?,
        });
        let s = SongEntity_from_offset(row, 5)?;
        entities.push(s);
    }
    let songs = hydrate_songs(conn, entities)?;
    Ok(maps
        .into_iter()
        .zip(songs)
        .map(|(map, song)| PlaylistSong { map, song })
        .collect())
}

// Reads a `SongEntity` shifted by column offset in joined queries.
#[allow(non_snake_case)]
fn SongEntity_from_offset(
    row: &Row<'_>,
    off: usize,
) -> rusqlite::Result<crate::models::SongEntity> {
    let explicitness_raw: Option<i64> = row.get(off + 29)?;
    Ok(crate::models::SongEntity {
        id: row.get(off)?,
        title: row.get(off + 1)?,
        custom_title: row.get(off + 2)?,
        custom_artist: row.get(off + 3)?,
        duration: row.get(off + 4)?,
        thumbnail_url: row.get(off + 5)?,
        album_id: row.get(off + 6)?,
        album_name: row.get(off + 7)?,
        explicit: row.get::<_, i64>(off + 8)? != 0,
        year: row.get(off + 9)?,
        date: row.get(off + 10)?,
        date_modified: row.get(off + 11)?,
        liked: row.get::<_, i64>(off + 12)? != 0,
        liked_date: row.get(off + 13)?,
        total_play_time: row.get(off + 14)?,
        in_library: row.get(off + 15)?,
        date_download: row.get(off + 16)?,
        is_local: row.get::<_, i64>(off + 17)? != 0,
        library_add_token: row.get(off + 18)?,
        library_remove_token: row.get(off + 19)?,
        lyrics_offset: row.get(off + 20)?,
        romanize_lyrics: row.get::<_, i64>(off + 21)? != 0,
        is_downloaded: row.get::<_, i64>(off + 22)? != 0,
        is_uploaded: row.get::<_, i64>(off + 23)? != 0,
        is_video: row.get::<_, i64>(off + 24)? != 0,
        is_episode: row.get::<_, i64>(off + 25)? != 0,
        playback_position: row.get(off + 26)?,
        upload_entity_id: row.get(off + 27)?,
        is_cached: row.get::<_, i64>(off + 28)? != 0,
        explicitness: explicitness_raw.map(|v| v != 0),
        is_unavailable: row.get::<_, i64>(off + 30)? != 0,
    })
}

pub fn delete_playlist_mappings(
    conn: &Connection,
    playlist_id: &str,
    mapping_ids: &[i64],
) -> Result<()> {
    for chunk in mapping_ids.chunks(SQLITE_MAX_BIND_PARAMETERS - 1) {
        let placeholders = (2..=chunk.len() + 1)
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let mut params_vec: Vec<rusqlite::types::Value> = Vec::with_capacity(chunk.len() + 1);
        params_vec.push(rusqlite::types::Value::Text(playlist_id.to_string()));
        for &id in chunk {
            params_vec.push(rusqlite::types::Value::Integer(id));
        }
        conn.execute(
            &format!(
                "DELETE FROM playlist_song_map WHERE playlistId = ?1 AND id IN ({placeholders})"
            ),
            rusqlite::params_from_iter(params_vec.iter()),
        )?;
    }
    Ok(())
}

pub fn update_playlist_mapping_position(
    conn: &Connection,
    mapping_id: i64,
    position: i32,
) -> Result<()> {
    conn.execute(
        "UPDATE playlist_song_map SET position = ?1 WHERE id = ?2",
        params![position, mapping_id],
    )?;
    Ok(())
}

pub fn upsert_set_video_id(conn: &Connection, entry: &SetVideoIdEntity) -> Result<()> {
    conn.execute(
        "INSERT INTO set_video_id (videoId, setVideoId) VALUES (?1, ?2) \
         ON CONFLICT(videoId) DO UPDATE SET setVideoId = excluded.setVideoId",
        params![entry.video_id, entry.set_video_id],
    )?;
    Ok(())
}

pub fn get_set_video_id(conn: &Connection, video_id: &str) -> Result<Option<String>> {
    conn.query_row(
        "SELECT setVideoId FROM set_video_id WHERE videoId = ?1",
        params![video_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(Into::into)
}

pub fn upsert_import_track_match(conn: &Connection, m: &ImportTrackMatch) -> Result<()> {
    conn.execute(
        "INSERT INTO import_track_match (playlistId, provider, trackKey, songId) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(playlistId, provider, trackKey) DO UPDATE SET songId = excluded.songId",
        params![m.playlist_id, m.provider, m.track_key, m.song_id],
    )?;
    Ok(())
}

pub fn find_import_track_match(
    conn: &Connection,
    playlist_id: &str,
    provider: &str,
    track_key: &str,
) -> Result<Option<String>> {
    conn.query_row(
        "SELECT songId FROM import_track_match WHERE playlistId = ?1 AND provider = ?2 AND trackKey = ?3",
        params![playlist_id, provider, track_key],
        |r| r.get(0),
    )
    .optional()
    .map_err(Into::into)
}

pub fn insert_related_song(conn: &Connection, song_id: &str, related_song_id: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO related_song_map (songId, relatedSongId) VALUES (?1, ?2)",
        params![song_id, related_song_id],
    )?;
    Ok(())
}

pub fn related_songs(conn: &Connection, song_id: &str) -> Result<Vec<Song>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SONG_SELECT_COLS} FROM ( \
           SELECT * FROM related_song_map WHERE songId = ?1 GROUP BY relatedSongId \
         ) map JOIN song ON song.id = map.relatedSongId"
    ))?;
    let entities = stmt
        .query_map(params![song_id], song_from_row)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    hydrate_songs(conn, entities)
}
