use std::collections::HashMap;

use metrolist_settings::{AlbumSortType, ArtistSortType, SongSortType};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::error::Result;
use crate::models::{
    Album, AlbumArtistMap, AlbumEntity, Artist, ArtistEntity, FormatEntity, LyricsEntity,
    PodcastEntity, Song, SongAlbumMap, SongArtistMap, SongEntity, now_epoch_ms,
};
use crate::schema::SQLITE_MAX_BIND_PARAMETERS;

pub const SONG_SELECT_COLS: &str = "song.id, song.title, song.customTitle, song.customArtist, song.duration, \
    song.thumbnailUrl, song.albumId, song.albumName, song.explicit, song.year, song.date, song.dateModified, \
    song.liked, song.likedDate, song.totalPlayTime, song.inLibrary, song.dateDownload, song.isLocal, \
    song.libraryAddToken, song.libraryRemoveToken, song.lyricsOffset, song.romanizeLyrics, \
    song.isDownloaded, song.isUploaded, song.isVideo, song.isEpisode, song.playbackPosition, \
    song.uploadEntityId, song.isCached, song.explicitness, song.isUnavailable";

pub const ARTIST_SELECT_COLS: &str = "artist.id, artist.name, artist.thumbnailUrl, artist.channelId, \
    artist.lastUpdateTime, artist.bookmarkedAt, artist.isLocal, artist.isPodcastChannel";

pub const ALBUM_SELECT_COLS: &str = "album.id, album.playlistId, album.title, album.year, album.thumbnailUrl, \
    album.themeColor, album.songCount, album.duration, album.explicit, album.lastUpdateTime, \
    album.bookmarkedAt, album.likedDate, album.inLibrary, album.isLocal, album.isUploaded, \
    album.description, album.otherVersions, album.tracksComplete";

pub fn song_from_row(row: &Row<'_>) -> rusqlite::Result<SongEntity> {
    let explicitness_raw: Option<i64> = row.get(29)?;
    Ok(SongEntity {
        id: row.get(0)?,
        title: row.get(1)?,
        custom_title: row.get(2)?,
        custom_artist: row.get(3)?,
        duration: row.get(4)?,
        thumbnail_url: row.get(5)?,
        album_id: row.get(6)?,
        album_name: row.get(7)?,
        explicit: row.get::<_, i64>(8)? != 0,
        year: row.get(9)?,
        date: row.get(10)?,
        date_modified: row.get(11)?,
        liked: row.get::<_, i64>(12)? != 0,
        liked_date: row.get(13)?,
        total_play_time: row.get(14)?,
        in_library: row.get(15)?,
        date_download: row.get(16)?,
        is_local: row.get::<_, i64>(17)? != 0,
        library_add_token: row.get(18)?,
        library_remove_token: row.get(19)?,
        lyrics_offset: row.get(20)?,
        romanize_lyrics: row.get::<_, i64>(21)? != 0,
        is_downloaded: row.get::<_, i64>(22)? != 0,
        is_uploaded: row.get::<_, i64>(23)? != 0,
        is_video: row.get::<_, i64>(24)? != 0,
        is_episode: row.get::<_, i64>(25)? != 0,
        playback_position: row.get(26)?,
        upload_entity_id: row.get(27)?,
        is_cached: row.get::<_, i64>(28)? != 0,
        explicitness: explicitness_raw.map(|v| v != 0),
        is_unavailable: row.get::<_, i64>(30)? != 0,
    })
}

pub fn artist_from_row(row: &Row<'_>) -> rusqlite::Result<ArtistEntity> {
    Ok(ArtistEntity {
        id: row.get(0)?,
        name: row.get(1)?,
        thumbnail_url: row.get(2)?,
        channel_id: row.get(3)?,
        last_update_time: row.get(4)?,
        bookmarked_at: row.get(5)?,
        is_local: row.get::<_, i64>(6)? != 0,
        is_podcast_channel: row.get::<_, i64>(7)? != 0,
    })
}

pub fn album_from_row(row: &Row<'_>) -> rusqlite::Result<AlbumEntity> {
    let tracks_complete: Option<i64> = row.get(17)?;
    Ok(AlbumEntity {
        id: row.get(0)?,
        playlist_id: row.get(1)?,
        title: row.get(2)?,
        year: row.get(3)?,
        thumbnail_url: row.get(4)?,
        theme_color: row.get(5)?,
        song_count: row.get(6)?,
        duration: row.get(7)?,
        explicit: row.get::<_, i64>(8)? != 0,
        last_update_time: row.get(9)?,
        bookmarked_at: row.get(10)?,
        liked_date: row.get(11)?,
        in_library: row.get(12)?,
        is_local: row.get::<_, i64>(13)? != 0,
        is_uploaded: row.get::<_, i64>(14)? != 0,
        description: row.get(15)?,
        other_versions: row.get(16)?,
        tracks_complete: tracks_complete.map(|v| v != 0),
    })
}

pub fn format_from_row(row: &Row<'_>) -> rusqlite::Result<FormatEntity> {
    Ok(FormatEntity {
        id: row.get(0)?,
        itag: row.get(1)?,
        mime_type: row.get(2)?,
        codecs: row.get(3)?,
        bitrate: row.get(4)?,
        sample_rate: row.get(5)?,
        content_length: row.get(6)?,
        loudness_db: row.get(7)?,
        perceptual_loudness_db: row.get(8)?,
        playback_url: row.get(9)?,
    })
}

pub fn escape_like_query(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    for ch in query.chars() {
        match ch {
            '!' | '%' | '_' => {
                out.push('!');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Upserts a song while preserving any existing user-edited `customTitle` / `customArtist`.
pub fn upsert_song(conn: &Connection, song: &SongEntity) -> Result<()> {
    let existing: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT customTitle, customArtist FROM song WHERE id = ?1",
            params![song.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    let custom_title = song
        .custom_title
        .clone()
        .or_else(|| existing.as_ref().and_then(|e| e.0.clone()));
    let custom_artist = song
        .custom_artist
        .clone()
        .or_else(|| existing.as_ref().and_then(|e| e.1.clone()));

    conn.execute(
        "INSERT INTO song (id, title, customTitle, customArtist, duration, thumbnailUrl, albumId, albumName, \
         explicit, year, date, dateModified, liked, likedDate, totalPlayTime, inLibrary, dateDownload, isLocal, \
         libraryAddToken, libraryRemoveToken, lyricsOffset, romanizeLyrics, isDownloaded, isUploaded, isVideo, \
         isEpisode, playbackPosition, uploadEntityId, isCached, explicitness, isUnavailable) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28,?29,?30,?31) \
         ON CONFLICT(id) DO UPDATE SET \
           title=excluded.title, customTitle=excluded.customTitle, customArtist=excluded.customArtist, \
           duration=excluded.duration, thumbnailUrl=excluded.thumbnailUrl, albumId=excluded.albumId, \
           albumName=excluded.albumName, explicit=excluded.explicit, year=excluded.year, date=excluded.date, \
           dateModified=excluded.dateModified, liked=excluded.liked, likedDate=excluded.likedDate, \
           totalPlayTime=excluded.totalPlayTime, inLibrary=excluded.inLibrary, dateDownload=excluded.dateDownload, \
           isLocal=excluded.isLocal, libraryAddToken=excluded.libraryAddToken, \
           libraryRemoveToken=excluded.libraryRemoveToken, lyricsOffset=excluded.lyricsOffset, \
           romanizeLyrics=excluded.romanizeLyrics, isDownloaded=excluded.isDownloaded, \
           isUploaded=excluded.isUploaded, isVideo=excluded.isVideo, isEpisode=excluded.isEpisode, \
           playbackPosition=excluded.playbackPosition, uploadEntityId=excluded.uploadEntityId, \
           isCached=excluded.isCached, explicitness=excluded.explicitness, isUnavailable=excluded.isUnavailable",
        params![
            song.id,
            song.title,
            custom_title,
            custom_artist,
            song.duration,
            song.thumbnail_url,
            song.album_id,
            song.album_name,
            song.explicit as i64,
            song.year,
            song.date,
            song.date_modified,
            song.liked as i64,
            song.liked_date,
            song.total_play_time,
            song.in_library,
            song.date_download,
            song.is_local as i64,
            song.library_add_token,
            song.library_remove_token,
            song.lyrics_offset,
            song.romanize_lyrics as i64,
            song.is_downloaded as i64,
            song.is_uploaded as i64,
            song.is_video as i64,
            song.is_episode as i64,
            song.playback_position,
            song.upload_entity_id,
            song.is_cached as i64,
            song.explicitness.map(|b| b as i64),
            song.is_unavailable as i64,
        ],
    )?;
    Ok(())
}

pub fn upsert_artist(conn: &Connection, artist: &ArtistEntity) -> Result<()> {
    conn.execute(
        "INSERT INTO artist (id, name, thumbnailUrl, channelId, lastUpdateTime, bookmarkedAt, isLocal, isPodcastChannel) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8) \
         ON CONFLICT(id) DO UPDATE SET \
           name=excluded.name, thumbnailUrl=excluded.thumbnailUrl, channelId=excluded.channelId, \
           lastUpdateTime=excluded.lastUpdateTime, bookmarkedAt=excluded.bookmarkedAt, \
           isLocal=excluded.isLocal, isPodcastChannel=excluded.isPodcastChannel",
        params![
            artist.id,
            artist.name,
            artist.thumbnail_url,
            artist.channel_id,
            artist.last_update_time,
            artist.bookmarked_at,
            artist.is_local as i64,
            artist.is_podcast_channel as i64,
        ],
    )?;
    Ok(())
}

pub fn upsert_album(conn: &Connection, album: &AlbumEntity) -> Result<()> {
    conn.execute(
        "INSERT INTO album (id, playlistId, title, year, thumbnailUrl, themeColor, songCount, duration, \
         explicit, lastUpdateTime, bookmarkedAt, likedDate, inLibrary, isLocal, isUploaded, description, \
         otherVersions, tracksComplete) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18) \
         ON CONFLICT(id) DO UPDATE SET \
           playlistId=excluded.playlistId, title=excluded.title, year=excluded.year, \
           thumbnailUrl=excluded.thumbnailUrl, themeColor=excluded.themeColor, songCount=excluded.songCount, \
           duration=excluded.duration, explicit=excluded.explicit, lastUpdateTime=excluded.lastUpdateTime, \
           bookmarkedAt=excluded.bookmarkedAt, likedDate=excluded.likedDate, inLibrary=excluded.inLibrary, \
           isLocal=excluded.isLocal, isUploaded=excluded.isUploaded, description=excluded.description, \
           otherVersions=excluded.otherVersions, tracksComplete=excluded.tracksComplete",
        params![
            album.id,
            album.playlist_id,
            album.title,
            album.year,
            album.thumbnail_url,
            album.theme_color,
            album.song_count,
            album.duration,
            album.explicit as i64,
            album.last_update_time,
            album.bookmarked_at,
            album.liked_date,
            album.in_library,
            album.is_local as i64,
            album.is_uploaded as i64,
            album.description,
            album.other_versions,
            album.tracks_complete.map(|b| b as i64),
        ],
    )?;
    Ok(())
}

pub fn upsert_song_artist_map(conn: &Connection, map: &SongArtistMap) -> Result<()> {
    conn.execute(
        "INSERT INTO song_artist_map (songId, artistId, position) VALUES (?1, ?2, ?3) \
         ON CONFLICT(songId, artistId) DO UPDATE SET position = excluded.position",
        params![map.song_id, map.artist_id, map.position],
    )?;
    Ok(())
}

pub fn upsert_song_album_map(conn: &Connection, map: &SongAlbumMap) -> Result<()> {
    conn.execute(
        "INSERT INTO song_album_map (songId, albumId, `index`) VALUES (?1, ?2, ?3) \
         ON CONFLICT(songId, albumId) DO UPDATE SET `index` = excluded.`index`",
        params![map.song_id, map.album_id, map.index],
    )?;
    Ok(())
}

pub fn upsert_album_artist_map(conn: &Connection, map: &AlbumArtistMap) -> Result<()> {
    conn.execute(
        "INSERT INTO album_artist_map (albumId, artistId, `order`) VALUES (?1, ?2, ?3) \
         ON CONFLICT(albumId, artistId) DO UPDATE SET `order` = excluded.`order`",
        params![map.album_id, map.artist_id, map.order],
    )?;
    Ok(())
}

pub fn upsert_format(conn: &Connection, fmt: &FormatEntity) -> Result<()> {
    conn.execute(
        "INSERT INTO format (id, itag, mimeType, codecs, bitrate, sampleRate, contentLength, \
         loudnessDb, perceptualLoudnessDb, playbackUrl) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) \
         ON CONFLICT(id) DO UPDATE SET \
           itag=excluded.itag, mimeType=excluded.mimeType, codecs=excluded.codecs, \
           bitrate=excluded.bitrate, sampleRate=excluded.sampleRate, contentLength=excluded.contentLength, \
           loudnessDb=excluded.loudnessDb, perceptualLoudnessDb=excluded.perceptualLoudnessDb, \
           playbackUrl=excluded.playbackUrl",
        params![
            fmt.id,
            fmt.itag,
            fmt.mime_type,
            fmt.codecs,
            fmt.bitrate,
            fmt.sample_rate,
            fmt.content_length,
            fmt.loudness_db,
            fmt.perceptual_loudness_db,
            fmt.playback_url,
        ],
    )?;
    Ok(())
}

pub fn song_by_id(conn: &Connection, id: &str) -> Result<Option<Song>> {
    let entity = conn
        .query_row(
            &format!("SELECT {SONG_SELECT_COLS} FROM song WHERE song.id = ?1"),
            params![id],
            song_from_row,
        )
        .optional()?;
    match entity {
        Some(s) => Ok(hydrate_songs(conn, vec![s])?.into_iter().next()),
        None => Ok(None),
    }
}

pub fn hydrate_songs(conn: &Connection, entities: Vec<SongEntity>) -> Result<Vec<Song>> {
    if entities.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<&str> = entities.iter().map(|s| s.id.as_str()).collect();
    let mut artist_map: HashMap<String, Vec<ArtistEntity>> = HashMap::new();
    let mut album_map: HashMap<String, AlbumEntity> = HashMap::new();
    let mut format_map: HashMap<String, FormatEntity> = HashMap::new();

    for chunk in ids.chunks(SQLITE_MAX_BIND_PARAMETERS) {
        let placeholders = (1..=chunk.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");

        let mut stmt = conn.prepare(&format!(
            "SELECT m.songId, {ARTIST_SELECT_COLS} \
             FROM sorted_song_artist_map m \
             JOIN artist ON artist.id = m.artistId \
             WHERE m.songId IN ({placeholders}) \
             ORDER BY m.position"
        ))?;
        let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(row) = rows.next()? {
            let sid: String = row.get(0)?;
            let tracks_artist = ArtistEntity {
                id: row.get(1)?,
                name: row.get(2)?,
                thumbnail_url: row.get(3)?,
                channel_id: row.get(4)?,
                last_update_time: row.get(5)?,
                bookmarked_at: row.get(6)?,
                is_local: row.get::<_, i64>(7)? != 0,
                is_podcast_channel: row.get::<_, i64>(8)? != 0,
            };
            artist_map.entry(sid).or_default().push(tracks_artist);
        }

        let mut album_stmt = conn.prepare(&format!(
            "SELECT sam.songId, {ALBUM_SELECT_COLS} \
             FROM song_album_map sam \
             JOIN album ON album.id = sam.albumId \
             WHERE sam.songId IN ({placeholders})"
        ))?;
        let mut album_rows = album_stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(row) = album_rows.next()? {
            let sid: String = row.get(0)?;
            let tracks_complete: Option<i64> = row.get(18)?;
            let album = AlbumEntity {
                id: row.get(1)?,
                playlist_id: row.get(2)?,
                title: row.get(3)?,
                year: row.get(4)?,
                thumbnail_url: row.get(5)?,
                theme_color: row.get(6)?,
                song_count: row.get(7)?,
                duration: row.get(8)?,
                explicit: row.get::<_, i64>(9)? != 0,
                last_update_time: row.get(10)?,
                bookmarked_at: row.get(11)?,
                liked_date: row.get(12)?,
                in_library: row.get(13)?,
                is_local: row.get::<_, i64>(14)? != 0,
                is_uploaded: row.get::<_, i64>(15)? != 0,
                description: row.get(16)?,
                other_versions: row.get(17)?,
                tracks_complete: tracks_complete.map(|v| v != 0),
            };
            album_map.insert(sid, album);
        }

        let mut fmt_stmt = conn.prepare(&format!(
            "SELECT id, itag, mimeType, codecs, bitrate, sampleRate, contentLength, \
             loudnessDb, perceptualLoudnessDb, playbackUrl \
             FROM format WHERE id IN ({placeholders})"
        ))?;
        let fmt_rows =
            fmt_stmt.query_map(rusqlite::params_from_iter(chunk.iter()), format_from_row)?;
        for r in fmt_rows {
            let f = r?;
            format_map.insert(f.id.clone(), f);
        }
    }

    Ok(entities
        .into_iter()
        .map(|song| {
            let id = song.id.clone();
            Song {
                song,
                artists: artist_map.remove(&id).unwrap_or_default(),
                album: album_map.remove(&id),
                format: format_map.remove(&id),
            }
        })
        .collect())
}

pub fn library_songs(
    conn: &Connection,
    sort_type: SongSortType,
    descending: bool,
) -> Result<Vec<Song>> {
    let order = match sort_type {
        SongSortType::CREATE_DATE => "song.inLibrary",
        SongSortType::NAME | SongSortType::ARTIST => {
            "COALESCE(song.customTitle, song.title) COLLATE NOCASE, song.id"
        }
        SongSortType::PLAY_TIME => "song.totalPlayTime",
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT {SONG_SELECT_COLS} FROM song WHERE song.inLibrary IS NOT NULL ORDER BY {order}"
    ))?;
    let mut entities: Vec<SongEntity> = stmt
        .query_map([], song_from_row)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if descending {
        entities.reverse();
    }
    hydrate_songs(conn, entities)
}

pub fn liked_songs(conn: &Connection, descending: bool) -> Result<Vec<Song>> {
    let dir = if descending { "DESC" } else { "ASC" };
    let mut stmt = conn.prepare(&format!(
        "SELECT {SONG_SELECT_COLS} FROM song WHERE song.liked = 1 ORDER BY COALESCE(song.likedDate, song.rowId) {dir}"
    ))?;
    let entities = stmt
        .query_map([], song_from_row)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    hydrate_songs(conn, entities)
}

pub fn downloaded_songs(
    conn: &Connection,
    sort_type: SongSortType,
    descending: bool,
) -> Result<Vec<Song>> {
    let order = match sort_type {
        SongSortType::CREATE_DATE => "song.dateDownload",
        SongSortType::NAME | SongSortType::ARTIST => {
            "COALESCE(song.customTitle, song.title), song.id"
        }
        SongSortType::PLAY_TIME => "song.totalPlayTime",
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT {SONG_SELECT_COLS} FROM song \
         WHERE song.isDownloaded = 1 AND (song.isEpisode = 0 OR song.isEpisode IS NULL) \
         ORDER BY {order}"
    ))?;
    let mut entities: Vec<SongEntity> = stmt
        .query_map([], song_from_row)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if descending {
        entities.reverse();
    }
    hydrate_songs(conn, entities)
}

pub fn search_library_songs(
    conn: &Connection,
    query: &str,
    limit: usize,
    offset: usize,
    descending: bool,
) -> Result<Vec<Song>> {
    let escaped = escape_like_query(query);
    let dir = if descending { "DESC" } else { "ASC" };
    let mut stmt = conn.prepare(&format!(
        "SELECT {SONG_SELECT_COLS} FROM song \
         WHERE song.inLibrary IS NOT NULL AND ( \
           song.title LIKE '%' || ?1 || '%' ESCAPE '!' \
           OR song.customTitle LIKE '%' || ?1 || '%' ESCAPE '!' \
           OR song.customArtist LIKE '%' || ?1 || '%' ESCAPE '!' \
           OR song.albumName LIKE '%' || ?1 || '%' ESCAPE '!' \
           OR EXISTS ( \
             SELECT 1 FROM song_artist_map sam JOIN artist a ON a.id = sam.artistId \
             WHERE sam.songId = song.id AND a.name LIKE '%' || ?1 || '%' ESCAPE '!' \
           ) \
         ) \
         ORDER BY COALESCE(song.customTitle, song.title) COLLATE NOCASE {dir}, song.id \
         LIMIT ?2 OFFSET ?3"
    ))?;
    let entities = stmt
        .query_map(params![escaped, limit as i64, offset as i64], song_from_row)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    hydrate_songs(conn, entities)
}

pub fn set_song_liked(conn: &Connection, song_id: &str, liked: bool) -> Result<()> {
    let liked_date = liked.then(now_epoch_ms);
    conn.execute(
        "UPDATE song SET liked = ?1, likedDate = ?2 WHERE id = ?3",
        params![liked as i64, liked_date, song_id],
    )?;
    Ok(())
}

pub fn set_song_in_library(
    conn: &Connection,
    song_id: &str,
    in_library: Option<i64>,
) -> Result<()> {
    conn.execute(
        "UPDATE song SET inLibrary = ?1 WHERE id = ?2",
        params![in_library, song_id],
    )?;
    Ok(())
}

pub fn update_song_downloaded(conn: &Connection, song_id: &str, downloaded: bool) -> Result<()> {
    let date = downloaded.then(now_epoch_ms);
    conn.execute(
        "UPDATE song SET isDownloaded = ?1, dateDownload = ?2 WHERE id = ?3",
        params![downloaded as i64, date, song_id],
    )?;
    Ok(())
}

pub fn update_song_cached(conn: &Connection, song_id: &str, cached: bool) -> Result<()> {
    conn.execute(
        "UPDATE song SET isCached = ?1 WHERE id = ?2",
        params![cached as i64, song_id],
    )?;
    Ok(())
}

pub fn update_playback_position(
    conn: &Connection,
    song_id: &str,
    position_ms: Option<i64>,
) -> Result<usize> {
    let changed = conn.execute(
        "UPDATE song SET playbackPosition = ?1 WHERE id = ?2",
        params![position_ms, song_id],
    )?;
    Ok(changed)
}

pub fn update_custom_metadata(
    conn: &Connection,
    song_id: &str,
    custom_title: Option<&str>,
    custom_artist: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE song SET customTitle = ?1, customArtist = ?2 WHERE id = ?3",
        params![custom_title, custom_artist, song_id],
    )?;
    Ok(())
}

pub fn library_artists(
    conn: &Connection,
    sort_type: ArtistSortType,
    descending: bool,
    include_bookmarked: bool,
) -> Result<Vec<Artist>> {
    let sql = match sort_type {
        ArtistSortType::CREATE_DATE => format!(
            "SELECT {ARTIST_SELECT_COLS}, \
             (SELECT COUNT(1) FROM song_artist_map JOIN song ON song_artist_map.songId = song.id \
              WHERE artistId = artist.id AND song.inLibrary IS NOT NULL) AS songCount, \
             NULL AS timeListened \
             FROM artist WHERE songCount > 0 OR (?1 AND bookmarkedAt IS NOT NULL) ORDER BY artist.rowId"
        ),
        ArtistSortType::NAME => format!(
            "SELECT {ARTIST_SELECT_COLS}, \
             (SELECT COUNT(1) FROM song_artist_map JOIN song ON song_artist_map.songId = song.id \
              WHERE artistId = artist.id AND song.inLibrary IS NOT NULL) AS songCount, \
             NULL AS timeListened \
             FROM artist WHERE songCount > 0 OR (?1 AND bookmarkedAt IS NOT NULL) ORDER BY artist.name COLLATE NOCASE"
        ),
        ArtistSortType::SONG_COUNT => format!(
            "SELECT {ARTIST_SELECT_COLS}, \
             (SELECT COUNT(1) FROM song_artist_map JOIN song ON song_artist_map.songId = song.id \
              WHERE artistId = artist.id AND song.inLibrary IS NOT NULL) AS songCount, \
             NULL AS timeListened \
             FROM artist WHERE songCount > 0 OR (?1 AND bookmarkedAt IS NOT NULL) ORDER BY songCount"
        ),
        ArtistSortType::PLAY_TIME => format!(
            "SELECT {ARTIST_SELECT_COLS}, \
             (SELECT COUNT(1) FROM song_artist_map JOIN song ON song_artist_map.songId = song.id \
              WHERE artistId = artist.id AND song.inLibrary IS NOT NULL) AS songCount, \
             COALESCE((SELECT SUM(song.totalPlayTime) FROM song_artist_map JOIN song ON song_artist_map.songId = song.id \
              WHERE artistId = artist.id), 0) AS timeListened \
             FROM artist WHERE songCount > 0 OR (?1 AND bookmarkedAt IS NOT NULL) ORDER BY timeListened"
        ),
    };
    let mut stmt = conn.prepare(&sql)?;
    let mut list = stmt
        .query_map(params![include_bookmarked as i64], |r| {
            Ok(Artist {
                artist: artist_from_row(r)?,
                song_count: r.get(8)?,
                time_listened: r.get(9)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    list.retain(|a| a.artist.is_youtube_artist() || a.artist.is_local);
    if descending {
        list.reverse();
    }
    Ok(list)
}

pub fn library_albums(
    conn: &Connection,
    sort_type: AlbumSortType,
    descending: bool,
    include_bookmarked: bool,
) -> Result<Vec<Album>> {
    let order = match sort_type {
        AlbumSortType::CREATE_DATE | AlbumSortType::ARTIST => "album.rowId",
        AlbumSortType::NAME => "album.title COLLATE NOCASE",
        AlbumSortType::YEAR => "album.year",
        AlbumSortType::SONG_COUNT => "album.songCount",
        AlbumSortType::LENGTH => "album.duration",
        AlbumSortType::PLAY_TIME => "timeListened",
    };
    let sql = format!(
        "SELECT {ALBUM_SELECT_COLS}, \
         (SELECT SUM(song.totalPlayTime) FROM song WHERE song.albumId = album.id) AS timeListened \
         FROM album \
         WHERE EXISTS(SELECT 1 FROM song WHERE song.albumId = album.id AND song.inLibrary IS NOT NULL) \
            OR (?1 AND (album.bookmarkedAt IS NOT NULL OR album.inLibrary IS NOT NULL)) \
         ORDER BY {order}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut albums = stmt
        .query_map(params![include_bookmarked as i64], |r| {
            Ok(Album {
                album: album_from_row(r)?,
                artists: Vec::new(),
                song_count: None,
                time_listened: r.get(18)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if descending {
        albums.reverse();
    }
    hydrate_album_artists(conn, &mut albums)?;
    Ok(albums)
}

fn hydrate_album_artists(conn: &Connection, albums: &mut [Album]) -> Result<()> {
    if albums.is_empty() {
        return Ok(());
    }
    let mut map: HashMap<String, Vec<ArtistEntity>> = HashMap::new();
    let ids: Vec<&str> = albums.iter().map(|a| a.album.id.as_str()).collect();
    for chunk in ids.chunks(SQLITE_MAX_BIND_PARAMETERS) {
        let placeholders = (1..=chunk.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let mut stmt = conn.prepare(&format!(
            "SELECT m.albumId, {ARTIST_SELECT_COLS} \
             FROM album_artist_map m \
             JOIN artist ON artist.id = m.artistId \
             WHERE m.albumId IN ({placeholders}) \
             ORDER BY m.`order`"
        ))?;
        let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(row) = rows.next()? {
            let aid: String = row.get(0)?;
            let artist = ArtistEntity {
                id: row.get(1)?,
                name: row.get(2)?,
                thumbnail_url: row.get(3)?,
                channel_id: row.get(4)?,
                last_update_time: row.get(5)?,
                bookmarked_at: row.get(6)?,
                is_local: row.get::<_, i64>(7)? != 0,
                is_podcast_channel: row.get::<_, i64>(8)? != 0,
            };
            map.entry(aid).or_default().push(artist);
        }
    }
    for a in albums {
        a.artists = map.remove(&a.album.id).unwrap_or_default();
    }
    Ok(())
}

pub fn upsert_lyrics(conn: &Connection, lyrics: &LyricsEntity) -> Result<()> {
    conn.execute(
        "INSERT INTO lyrics (id, lyrics, provider, translatedLyrics, translationLanguage, \
         translationMode, translationSourceHash, translationConfigKey, translationNotNeeded, \
         offsetMs, isUserSelected, isLegacyProtected, userLyrics, userLyricsDraft, \
         stashedUserLyrics, stashedUserLyricsDraft, missLookupKey, missExpiresAt) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18) \
         ON CONFLICT(id) DO UPDATE SET \
           lyrics=excluded.lyrics, provider=excluded.provider, \
           translatedLyrics=excluded.translatedLyrics, translationLanguage=excluded.translationLanguage, \
           translationMode=excluded.translationMode, translationSourceHash=excluded.translationSourceHash, \
           translationConfigKey=excluded.translationConfigKey, translationNotNeeded=excluded.translationNotNeeded, \
           offsetMs=excluded.offsetMs, isUserSelected=excluded.isUserSelected, \
           isLegacyProtected=excluded.isLegacyProtected, userLyrics=excluded.userLyrics, \
           userLyricsDraft=excluded.userLyricsDraft, stashedUserLyrics=excluded.stashedUserLyrics, \
           stashedUserLyricsDraft=excluded.stashedUserLyricsDraft, missLookupKey=excluded.missLookupKey, \
           missExpiresAt=excluded.missExpiresAt",
        params![
            lyrics.id,
            lyrics.lyrics,
            lyrics.provider,
            lyrics.translated_lyrics,
            lyrics.translation_language,
            lyrics.translation_mode,
            lyrics.translation_source_hash,
            lyrics.translation_config_key,
            lyrics.translation_not_needed as i64,
            lyrics.offset_ms,
            lyrics.is_user_selected as i64,
            lyrics.is_legacy_protected as i64,
            lyrics.user_lyrics,
            lyrics.user_lyrics_draft,
            lyrics.stashed_user_lyrics,
            lyrics.stashed_user_lyrics_draft,
            lyrics.miss_lookup_key,
            lyrics.miss_expires_at,
        ],
    )?;
    Ok(())
}

pub fn lyrics_by_id(conn: &Connection, song_id: &str) -> Result<Option<LyricsEntity>> {
    conn.query_row(
        "SELECT id, lyrics, provider, translatedLyrics, translationLanguage, translationMode, \
         translationSourceHash, translationConfigKey, translationNotNeeded, offsetMs, isUserSelected, \
         isLegacyProtected, userLyrics, userLyricsDraft, stashedUserLyrics, stashedUserLyricsDraft, \
         missLookupKey, missExpiresAt FROM lyrics WHERE id = ?1",
        params![song_id],
        |r| {
            Ok(LyricsEntity {
                id: r.get(0)?,
                lyrics: r.get(1)?,
                provider: r.get(2)?,
                translated_lyrics: r.get(3)?,
                translation_language: r.get(4)?,
                translation_mode: r.get(5)?,
                translation_source_hash: r.get(6)?,
                translation_config_key: r.get(7)?,
                translation_not_needed: r.get::<_, i64>(8)? != 0,
                offset_ms: r.get(9)?,
                is_user_selected: r.get::<_, i64>(10)? != 0,
                is_legacy_protected: r.get::<_, i64>(11)? != 0,
                user_lyrics: r.get(12)?,
                user_lyrics_draft: r.get(13)?,
                stashed_user_lyrics: r.get(14)?,
                stashed_user_lyrics_draft: r.get(15)?,
                miss_lookup_key: r.get(16)?,
                miss_expires_at: r.get(17)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

pub fn upsert_podcast(conn: &Connection, p: &PodcastEntity) -> Result<()> {
    conn.execute(
        "INSERT INTO podcast (id, title, author, thumbnailUrl, channelId, bookmarkedAt, lastUpdateTime, \
         libraryAddToken, libraryRemoveToken) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) \
         ON CONFLICT(id) DO UPDATE SET \
           title=excluded.title, author=excluded.author, thumbnailUrl=excluded.thumbnailUrl, \
           channelId=excluded.channelId, bookmarkedAt=excluded.bookmarkedAt, \
           lastUpdateTime=excluded.lastUpdateTime, libraryAddToken=excluded.libraryAddToken, \
           libraryRemoveToken=excluded.libraryRemoveToken",
        params![
            p.id,
            p.title,
            p.author,
            p.thumbnail_url,
            p.channel_id,
            p.bookmarked_at,
            p.last_update_time,
            p.library_add_token,
            p.library_remove_token,
        ],
    )?;
    Ok(())
}

pub fn bookmarked_podcasts(conn: &Connection) -> Result<Vec<PodcastEntity>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, author, thumbnailUrl, channelId, bookmarkedAt, lastUpdateTime, \
         libraryAddToken, libraryRemoveToken FROM podcast \
         WHERE bookmarkedAt IS NOT NULL ORDER BY title COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(PodcastEntity {
            id: r.get(0)?,
            title: r.get(1)?,
            author: r.get(2)?,
            thumbnail_url: r.get(3)?,
            channel_id: r.get(4)?,
            bookmarked_at: r.get(5)?,
            last_update_time: r.get(6)?,
            library_add_token: r.get(7)?,
            library_remove_token: r.get(8)?,
        })
    })?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}
