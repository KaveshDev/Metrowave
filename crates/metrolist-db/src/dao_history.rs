use std::collections::HashMap;

use metrolist_settings::BlockedContent;
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::models::{
    Event, HistoryAlbumStatistic, HistoryArtistStatistic, HistoryStatGroup, HistoryTotals,
    SearchHistory, StoredHistoryPlay, StoredHistoryRow, now_epoch_ms, utc_ymd_from_ms,
};

/// Records a completed or partial play event alongside its immutable snapshot and monthly counter.
#[allow(clippy::too_many_arguments)]
pub fn record_history_play(
    conn: &Connection,
    song_id: &str,
    title: &str,
    artists: &str,
    artist_names: Option<&[String]>,
    album: Option<&str>,
    album_id: Option<&str>,
    duration_secs: Option<i64>,
    thumbnail_url: Option<&str>,
    play_time_ms: i64,
    play_time_known: bool,
    source: &str,
    played_at_ms: i64,
    remote_feedback_token: Option<&str>,
    remote_synced: bool,
    remote_date_label: Option<&str>,
    remote_account_key: Option<&str>,
    remote_order: i32,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO event (songId, timestamp, playTime, playTimeKnown, source, \
         remoteFeedbackToken, remoteSynced, remoteDateLabel, remoteAccountKey, remoteOrder) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            song_id,
            played_at_ms,
            play_time_ms,
            play_time_known as i64,
            source,
            remote_feedback_token,
            remote_synced as i64,
            remote_date_label,
            remote_account_key,
            remote_order,
        ],
    )?;
    let event_id = conn.last_insert_rowid();
    let artist_names_json = artist_names.and_then(|names| serde_json::to_string(names).ok());

    conn.execute(
        "INSERT OR REPLACE INTO history_snapshot \
         (eventId, title, artists, album, duration, thumbnailUrl, remoteFeedbackToken, artistNamesJson, albumId) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            event_id,
            title,
            artists,
            album,
            duration_secs,
            thumbnail_url,
            remote_feedback_token,
            artist_names_json,
            album_id,
        ],
    )?;

    if play_time_known && play_time_ms > 0 {
        conn.execute(
            "UPDATE song SET totalPlayTime = totalPlayTime + ?1 WHERE id = ?2",
            params![play_time_ms, song_id],
        )?;
    }

    let (year, month, _) = utc_ymd_from_ms(played_at_ms);
    conn.execute(
        "INSERT INTO playCount (song, year, month, count) VALUES (?1, ?2, ?3, 1) \
         ON CONFLICT(song, year, month) DO UPDATE SET count = count + 1",
        params![song_id, year, month as i32],
    )?;

    Ok(event_id)
}

pub fn event_count(conn: &Connection) -> Result<i64> {
    conn.query_row("SELECT COUNT(*) FROM event", [], |r| r.get(0))
        .map_err(Into::into)
}

pub fn delete_event_by_id(conn: &Connection, event_id: i64) -> Result<()> {
    conn.execute("DELETE FROM event WHERE id = ?1", params![event_id])?;
    Ok(())
}

pub fn clear_local_history(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM event WHERE source != 'YOUTUBE'", [])?;
    Ok(())
}

pub fn history_rows(
    conn: &Connection,
    limit: usize,
    offset: usize,
) -> Result<Vec<StoredHistoryRow>> {
    let mut stmt = conn.prepare(
        "SELECT e.id, e.songId, \
         COALESCE(h.title, s.title) AS title, \
         COALESCE(h.artists, (SELECT GROUP_CONCAT(name, ', ') FROM (\
           SELECT a.name FROM song_artist_map m JOIN artist a ON a.id = m.artistId \
           WHERE m.songId = e.songId ORDER BY m.position\
         )), '') AS artists, \
         CASE WHEN h.eventId IS NOT NULL THEN h.album ELSE s.albumName END AS album, \
         CASE WHEN h.eventId IS NOT NULL THEN h.duration ELSE s.duration END AS duration, \
         CASE WHEN h.eventId IS NOT NULL THEN h.thumbnailUrl ELSE s.thumbnailUrl END AS thumbnailUrl, \
         e.timestamp, e.source, COALESCE(h.remoteFeedbackToken, e.remoteFeedbackToken), \
         CASE WHEN e.playTimeKnown THEN e.playTime ELSE NULL END AS playTimeMs, \
         h.artistNamesJson, \
         CASE WHEN h.eventId IS NOT NULL THEN h.albumId ELSE s.albumId END AS albumId, \
         e.remoteDateLabel, e.remoteOrder \
         FROM event e \
         JOIN song s ON s.id = e.songId \
         LEFT JOIN history_snapshot h ON h.eventId = e.id \
         ORDER BY e.timestamp DESC, e.remoteOrder DESC, e.id DESC \
         LIMIT ?1 OFFSET ?2",
    )?;
    let rows = stmt.query_map(params![limit as i64, offset as i64], |r| {
        let artists_json: Option<String> = r.get(11)?;
        let artist_names = artists_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok());
        Ok(StoredHistoryRow {
            id: r.get(0)?,
            song_id: r.get(1)?,
            title: r.get(2)?,
            artists: r.get(3)?,
            album: r.get(4)?,
            duration: r.get(5)?,
            thumbnail_url: r.get(6)?,
            played_at: r.get(7)?,
            source: r.get(8)?,
            remote_feedback_token: r.get(9)?,
            play_time_ms: r.get(10)?,
            artist_names,
            album_id: r.get(12)?,
            remote_date_label: r.get(13)?,
            remote_order: r.get(14)?,
        })
    })?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn refresh_history_exclusions(conn: &Connection, blocked: &BlockedContent) -> Result<()> {
    conn.execute("DELETE FROM history_stat_exclusion", [])?;
    let mut stmt = conn.prepare(
        "INSERT OR REPLACE INTO history_stat_exclusion (kind, value, encodedValue) VALUES (?1, ?2, ?3)",
    )?;
    for song_id in &blocked.song_ids {
        stmt.execute(params!["song", song_id, song_id])?;
    }
    for artist in &blocked.artists {
        stmt.execute(params!["artist", &artist.id, &artist.id])?;
    }
    Ok(())
}

pub fn history_totals(conn: &Connection, since_ms: i64, until_ms: i64) -> Result<HistoryTotals> {
    conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(CASE WHEN e.playTimeKnown THEN e.playTime ELSE 0 END), 0) \
         FROM event e \
         WHERE e.timestamp BETWEEN ?1 AND ?2 \
           AND NOT EXISTS (SELECT 1 FROM history_stat_exclusion b WHERE b.kind = 'song' AND b.value = e.songId)",
        params![since_ms, until_ms],
        |r| {
            Ok(HistoryTotals {
                play_count: r.get(0)?,
                play_time_ms: r.get(1)?,
            })
        },
    )
    .map_err(Into::into)
}

pub fn history_song_statistics(
    conn: &Connection,
    since_ms: i64,
    until_ms: i64,
) -> Result<Vec<HistoryStatGroup>> {
    let mut stmt = conn.prepare(
        "SELECT e.songId, COALESCE(h.title, s.title) AS title, \
         COALESCE(h.artists, (SELECT GROUP_CONCAT(name, ', ') FROM (\
           SELECT a.name FROM song_artist_map m JOIN artist a ON a.id = m.artistId \
           WHERE m.songId = e.songId ORDER BY m.position\
         )), '') AS artists, \
         h.artistNamesJson, h.eventId IS NOT NULL AS hasSnapshot, \
         CASE WHEN h.eventId IS NOT NULL THEN h.album ELSE s.albumName END AS album, \
         CASE WHEN h.eventId IS NOT NULL THEN h.albumId ELSE s.albumId END AS albumId, \
         CASE WHEN h.eventId IS NOT NULL THEN h.thumbnailUrl ELSE s.thumbnailUrl END AS thumbnailUrl, \
         CASE WHEN h.eventId IS NOT NULL THEN h.duration ELSE s.duration END AS duration, \
         COUNT(*) AS playCount, \
         SUM(CASE WHEN e.playTimeKnown THEN e.playTime ELSE 0 END) AS playTimeMs, \
         MAX(e.id) AS lastEventId, MAX(e.timestamp) AS lastPlayedAt \
         FROM event e \
         JOIN song s ON s.id = e.songId \
         LEFT JOIN history_snapshot h ON h.eventId = e.id \
         WHERE e.timestamp BETWEEN ?1 AND ?2 \
           AND NOT EXISTS (SELECT 1 FROM history_stat_exclusion b WHERE b.kind = 'song' AND b.value = e.songId) \
         GROUP BY e.songId \
         ORDER BY playCount DESC, lastPlayedAt DESC",
    )?;
    let rows = stmt.query_map(params![since_ms, until_ms], |r| {
        Ok(HistoryStatGroup {
            song_id: r.get(0)?,
            title: r.get(1)?,
            artists: r.get(2)?,
            artist_names_json: r.get(3)?,
            has_snapshot: r.get::<_, i64>(4)? != 0,
            album: r.get(5)?,
            album_id: r.get(6)?,
            thumbnail_url: r.get(7)?,
            duration: r.get(8)?,
            play_count: r.get(9)?,
            play_time_ms: r.get(10)?,
            last_event_id: r.get(11)?,
            last_played_at: r.get(12)?,
        })
    })?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn history_artist_statistics(
    conn: &Connection,
    since_ms: i64,
    until_ms: i64,
) -> Result<Vec<HistoryArtistStatistic>> {
    let groups = history_song_statistics(conn, since_ms, until_ms)?;
    let mut agg: HashMap<String, HistoryArtistStatistic> = HashMap::new();
    for g in groups {
        let names: Vec<String> = if let Some(json) = g.artist_names_json.as_deref() {
            serde_json::from_str(json).unwrap_or_else(|_| vec![g.artists.clone()])
        } else {
            g.artists
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        };
        for name in names {
            let entry = agg
                .entry(name.to_lowercase())
                .or_insert_with(|| HistoryArtistStatistic {
                    name: name.clone(),
                    play_count: 0,
                    play_time_ms: 0,
                    thumbnail_url: g.thumbnail_url.clone(),
                    id: None,
                });
            entry.play_count += g.play_count;
            entry.play_time_ms += g.play_time_ms;
        }
    }
    let mut list: Vec<_> = agg.into_values().collect();
    list.sort_by(|a, b| {
        b.play_count
            .cmp(&a.play_count)
            .then(b.play_time_ms.cmp(&a.play_time_ms))
    });
    Ok(list)
}

pub fn history_album_statistics(
    conn: &Connection,
    since_ms: i64,
    until_ms: i64,
) -> Result<Vec<HistoryAlbumStatistic>> {
    let groups = history_song_statistics(conn, since_ms, until_ms)?;
    let mut agg: HashMap<String, HistoryAlbumStatistic> = HashMap::new();
    for g in groups {
        let Some(album_name) = g.album.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let key = g
            .album_id
            .clone()
            .unwrap_or_else(|| format!("name:{}", album_name.to_lowercase()));
        let entry = agg.entry(key).or_insert_with(|| HistoryAlbumStatistic {
            name: album_name,
            artists: g.artists.clone(),
            thumbnail_url: g.thumbnail_url.clone(),
            play_count: 0,
            play_time_ms: 0,
            id: g.album_id.clone(),
        });
        entry.play_count += g.play_count;
        entry.play_time_ms += g.play_time_ms;
    }
    let mut list: Vec<_> = agg.into_values().collect();
    list.sort_by(|a, b| {
        b.play_count
            .cmp(&a.play_count)
            .then(b.play_time_ms.cmp(&a.play_time_ms))
    });
    Ok(list)
}

pub fn history_import_policy_enabled(conn: &Connection) -> Result<bool> {
    let row: Option<i64> = conn
        .query_row(
            "SELECT enabled FROM history_import_policy WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row.unwrap_or(1) != 0)
}

pub fn set_history_import_policy(conn: &Connection, enabled: bool) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO history_import_policy (id, enabled) VALUES (1, ?1)",
        params![enabled as i64],
    )?;
    Ok(())
}

pub fn insert_search_history(conn: &Connection, query: &str) -> Result<()> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    conn.execute(
        "DELETE FROM search_history WHERE query = ?1",
        params![trimmed],
    )?;
    conn.execute(
        "INSERT INTO search_history (query) VALUES (?1)",
        params![trimmed],
    )?;
    Ok(())
}

pub fn search_history(conn: &Connection, prefix: &str, limit: usize) -> Result<Vec<SearchHistory>> {
    let mut stmt = conn.prepare(
        "SELECT id, query FROM search_history \
         WHERE (?1 = '' OR query LIKE '%' || ?1 || '%') \
         ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![prefix, limit as i64], |r| {
        Ok(SearchHistory {
            id: r.get(0)?,
            query: r.get(1)?,
        })
    })?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn delete_search_history(conn: &Connection, query: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM search_history WHERE query = ?1",
        params![query],
    )?;
    Ok(())
}

pub fn clear_search_history(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM search_history", [])?;
    Ok(())
}

pub fn import_stored_history_plays(
    conn: &Connection,
    source_tag: &str,
    plays: &[StoredHistoryPlay],
) -> Result<usize> {
    let mut imported = 0usize;
    for p in plays {
        let already: Option<i64> = conn
            .query_row(
                "SELECT eventId FROM history_provenance WHERE source = ?1 AND legacyId = ?2",
                params![source_tag, p.legacy_id],
                |r| r.get(0),
            )
            .optional()?;
        if already.is_some() {
            continue;
        }
        let exists_song: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM song WHERE id = ?1)",
            params![p.song_id],
            |r| r.get(0),
        )?;
        if !exists_song {
            conn.execute(
                "INSERT INTO song (id, title, duration, thumbnailUrl, albumName, liked, totalPlayTime) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 0, 0)",
                params![
                    p.song_id,
                    p.title,
                    p.duration.unwrap_or(-1) as i32,
                    p.thumbnail_url,
                    p.album
                ],
            )?;
        }
        let event_id = record_history_play(
            conn,
            &p.song_id,
            &p.title,
            &p.artists,
            None,
            p.album.as_deref(),
            None,
            p.duration,
            p.thumbnail_url.as_deref(),
            p.duration.unwrap_or(0) * 1000,
            false,
            &p.source,
            p.played_at,
            p.remote_feedback_token.as_deref(),
            p.remote_synced,
            None,
            None,
            0,
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO history_provenance \
             (source, legacyId, songId, playedAt, remoteFeedbackToken, eventId) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                source_tag,
                p.legacy_id,
                p.song_id,
                p.played_at,
                p.remote_feedback_token,
                event_id,
            ],
        )?;
        imported += 1;
    }
    Ok(imported)
}

/// Inserts a simple Event row without snapshot metadata (used in tests/migrations).
pub fn insert_raw_event(conn: &Connection, event: &Event) -> Result<i64> {
    conn.execute(
        "INSERT INTO event (songId, timestamp, playTime, playTimeKnown, source, \
         remoteFeedbackToken, remoteSynced, remoteDateLabel, remoteAccountKey, remoteOrder) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            event.song_id,
            event.timestamp,
            event.play_time,
            event.play_time_known as i64,
            event.source,
            event.remote_feedback_token,
            event.remote_synced as i64,
            event.remote_date_label,
            event.remote_account_key,
            event.remote_order,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn recent_events(conn: &Connection, limit: usize) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare(
        "SELECT id, songId, timestamp, playTime, playTimeKnown, source, \
         remoteFeedbackToken, remoteSynced, remoteDateLabel, remoteAccountKey, remoteOrder \
         FROM event ORDER BY timestamp DESC, id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], |r| {
        Ok(Event {
            id: r.get(0)?,
            song_id: r.get(1)?,
            timestamp: r.get(2)?,
            play_time: r.get(3)?,
            play_time_known: r.get::<_, i64>(4)? != 0,
            source: r.get(5)?,
            remote_feedback_token: r.get(6)?,
            remote_synced: r.get::<_, i64>(7)? != 0,
            remote_date_label: r.get(8)?,
            remote_account_key: r.get(9)?,
            remote_order: r.get(10)?,
        })
    })?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn _unused_now_check() -> i64 {
    now_epoch_ms()
}
