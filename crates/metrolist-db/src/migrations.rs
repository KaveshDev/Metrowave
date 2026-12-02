use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::error::{DbError, Result};
use crate::schema::{DATABASE_VERSION, PROTECT_LEGACY_LYRICS_SQL, recover_legacy_user_lyrics};

pub const LEGACY_SPEED_DIAL_MAX_ROWS: i64 = 256;

fn legacy_boolean_columns(table: &str) -> &'static [&'static str] {
    match table {
        "song" => &[
            "explicit",
            "isLocal",
            "romanizeLyrics",
            "isDownloaded",
            "isUploaded",
            "isVideo",
            "isEpisode",
            "isCached",
        ],
        "artist" => &["isLocal", "isPodcastChannel"],
        "album" => &["explicit", "isLocal", "isUploaded"],
        "playlist" => &["isEditable", "isLocal", "isAutoSync"],
        "lyrics" => &["translationNotNeeded", "isUserSelected"],
        "event" => &["remoteSynced"],
        _ => &[],
    }
}

fn is_v1_explicit_table(table: &str) -> bool {
    matches!(
        table,
        "song" | "artist" | "playlist" | "song_artist_map" | "playlist_song_map"
    )
}

pub fn sql_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub fn legacy_speed_dial_index_expression(source_table: &str) -> String {
    let quoted = sql_identifier(source_table);
    format!(
        "(SELECT COUNT(*) - 1 \
         FROM legacy.{quoted} AS earlier_speed_dial \
         WHERE earlier_speed_dial.createDate < legacy_speed_dial.createDate \
         OR (earlier_speed_dial.createDate = legacy_speed_dial.createDate \
         AND earlier_speed_dial.id <= legacy_speed_dial.id))"
    )
}

pub fn legacy_table_source_expression(source_table: &str, needs_speed_dial_index: bool) -> String {
    let mut s = format!("legacy.{}", sql_identifier(source_table));
    if needs_speed_dial_index {
        s.push_str(" AS legacy_speed_dial");
    }
    s
}

pub fn require_supported_backup_database_version(version: i32, current: i32) -> Result<()> {
    if version < 1 {
        return Err(DbError::InvalidData(format!(
            "Unsupported database version {version}"
        )));
    }
    if version > current {
        return Err(DbError::DatabaseDowngrade {
            found: version,
            supported: current,
        });
    }
    Ok(())
}

pub fn require_supported_backup_database_tables(
    legacy_version: i32,
    tables: &HashSet<String>,
) -> Result<()> {
    let required: &[&str] = if legacy_version == 1 {
        &["song", "artist", "playlist", "playlist_song"]
    } else {
        &["song"]
    };
    for req in required {
        if !tables.contains(*req) {
            return Err(DbError::InvalidData(format!(
                "Backup database v{legacy_version} is missing required table `{req}`"
            )));
        }
    }
    Ok(())
}

pub fn should_convert_restored_database(
    backup_version: i32,
    backup_identity_hash: Option<&str>,
    current_version: i32,
    current_identity_hash: Option<&str>,
) -> Result<bool> {
    if backup_version > current_version {
        return Err(DbError::DatabaseDowngrade {
            found: backup_version,
            supported: current_version,
        });
    }
    Ok(backup_version < current_version
        || backup_identity_hash.is_none()
        || current_identity_hash.is_none()
        || backup_identity_hash != current_identity_hash)
}

pub fn validate_database_file(path: &Path) -> Result<i32> {
    if !path.is_file() {
        return Err(DbError::InvalidData("Database file does not exist".into()));
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if integrity != "ok" {
        return Err(DbError::InvalidData(format!(
            "Backup database failed integrity check: {integrity}"
        )));
    }
    let song_cols = table_columns(&conn, "main", "song")?;
    if !song_cols.iter().any(|c| c == "id") || !song_cols.iter().any(|c| c == "title") {
        return Err(DbError::InvalidData(
            "Backup database schema is not supported".into(),
        ));
    }
    let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    require_supported_backup_database_version(version, DATABASE_VERSION)?;
    Ok(version)
}

pub fn database_identity_hash(path: &Path) -> Result<Option<String>> {
    if !path.is_file() {
        return Ok(None);
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    Ok(conn
        .query_row(
            "SELECT identity_hash FROM room_master_table WHERE id = 42",
            [],
            |r| r.get(0),
        )
        .ok())
}

/// Copies and upgrades tables from a legacy SQLite database into an initialized v68 `main` DB.
pub fn copy_legacy_backup_tables(
    conn: &Connection,
    legacy_path: &Path,
    legacy_version: i32,
) -> Result<()> {
    conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
    let escaped = legacy_path.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!("ATTACH DATABASE '{escaped}' AS legacy;"))?;

    let res = (|| -> Result<()> {
        let tx = conn.unchecked_transaction()?;
        let legacy_tables: HashSet<String> = user_tables(&tx, "legacy")?.into_iter().collect();
        require_supported_backup_database_tables(legacy_version, &legacy_tables)?;

        let main_tables = user_tables(&tx, "main")?;
        for table in &main_tables {
            copy_legacy_table(&tx, table, legacy_version, &legacy_tables)?;
        }
        if legacy_version == 1 {
            import_version_one(&tx)?;
        }
        for sql in legacy_backup_data_migrations(legacy_version) {
            tx.execute_batch(sql)?;
        }
        if legacy_version < 66 {
            tx.execute_batch(PROTECT_LEGACY_LYRICS_SQL)?;
        }
        recover_legacy_user_lyrics(&tx)?;
        remove_legacy_orphans(&tx)?;

        let fk_violation = tx.prepare("PRAGMA foreign_key_check")?.exists([])?;
        if fk_violation {
            return Err(DbError::InvalidData(
                "Legacy database contains invalid relationships".into(),
            ));
        }

        tx.commit()?;
        Ok(())
    })();

    let _ = conn.execute_batch("DETACH DATABASE legacy;");
    let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
    res
}

fn legacy_backup_data_migrations(legacy_version: i32) -> Vec<&'static str> {
    let mut sql = Vec::new();
    // Pre-v66 / legacy backup databases must keep automatic remote history import disabled by default.
    if legacy_version < DATABASE_VERSION {
        sql.push("INSERT OR IGNORE INTO history_import_policy (id, enabled) VALUES (1, 0)");
    }
    sql
}

fn remove_legacy_orphans(conn: &Connection) -> Result<()> {
    let stmts = [
        "DELETE FROM song_artist_map WHERE songId NOT IN (SELECT id FROM song) OR artistId NOT IN (SELECT id FROM artist)",
        "DELETE FROM song_album_map WHERE songId NOT IN (SELECT id FROM song) OR albumId NOT IN (SELECT id FROM album)",
        "DELETE FROM album_artist_map WHERE albumId NOT IN (SELECT id FROM album) OR artistId NOT IN (SELECT id FROM artist)",
        "DELETE FROM playlist_song_map WHERE songId NOT IN (SELECT id FROM song) OR playlistId NOT IN (SELECT id FROM playlist)",
        "DELETE FROM import_track_match WHERE songId NOT IN (SELECT id FROM song) OR playlistId NOT IN (SELECT id FROM playlist)",
        "DELETE FROM related_song_map WHERE songId NOT IN (SELECT id FROM song) OR relatedSongId NOT IN (SELECT id FROM song)",
        "DELETE FROM event WHERE songId NOT IN (SELECT id FROM song)",
        "DELETE FROM history_snapshot WHERE eventId NOT IN (SELECT id FROM event)",
        "UPDATE history_provenance SET eventId = NULL WHERE eventId NOT IN (SELECT id FROM event)",
    ];
    for s in stmts {
        conn.execute_batch(s)?;
    }
    Ok(())
}

fn copy_legacy_table(
    conn: &Connection,
    table: &str,
    legacy_version: i32,
    legacy_tables: &HashSet<String>,
) -> Result<()> {
    conn.execute_batch(&format!("DELETE FROM main.{};", sql_identifier(table)))?;
    if legacy_version == 1 && is_v1_explicit_table(table) {
        return Ok(());
    }

    let source_table = if legacy_tables.contains(table) {
        table
    } else if table == "speed_dial" && legacy_tables.contains("speed_dial_item") {
        "speed_dial_item"
    } else {
        return Ok(());
    };

    let legacy_cols: BTreeSet<String> = table_columns(conn, "legacy", source_table)?
        .into_iter()
        .collect();
    let main_cols = table_columns(conn, "main", table)?;
    let mut shared: Vec<String> = main_cols
        .into_iter()
        .filter(|c| legacy_cols.contains(c))
        .collect();

    let needs_speed_dial_index = table == "speed_dial" && !legacy_cols.contains("index");
    if needs_speed_dial_index {
        let count: i64 = conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM legacy.{}",
                sql_identifier(source_table)
            ),
            [],
            |r| r.get(0),
        )?;
        if count > LEGACY_SPEED_DIAL_MAX_ROWS {
            return Err(DbError::InvalidData(
                "Legacy speed dial contains too many rows".into(),
            ));
        }
        shared.retain(|c| c != "index");
    }

    let needs_cached_audio_kind = table == "cached_audio" && !legacy_cols.contains("kind");

    let mut supplied: HashSet<&'static str> = HashSet::new();
    if needs_speed_dial_index {
        supplied.insert("index");
    }
    if needs_cached_audio_kind {
        supplied.insert("kind");
    }

    let required = required_columns(conn, table)?;
    let missing: Vec<String> = required
        .into_iter()
        .filter(|c| !legacy_cols.contains(c) && !supplied.contains(c.as_str()))
        .collect();
    if !missing.is_empty() {
        return Err(DbError::InvalidData(format!(
            "Legacy {table} data is missing required columns: {}",
            missing.join(", ")
        )));
    }

    if shared.is_empty() && supplied.is_empty() {
        return Ok(());
    }

    let mut target_cols: Vec<String> = shared.iter().map(|c| sql_identifier(c)).collect();
    if needs_speed_dial_index {
        target_cols.push("\"index\"".into());
    }
    if needs_cached_audio_kind {
        target_cols.push("\"kind\"".into());
    }

    let bool_cols = legacy_boolean_columns(table);
    let mut source_cols: Vec<String> = shared
        .iter()
        .map(|col| {
            let quoted = sql_identifier(col);
            if legacy_version < 59 && bool_cols.contains(&col.as_str()) {
                format!("CASE {quoted} WHEN 'true' THEN 1 WHEN 'false' THEN 0 ELSE {quoted} END")
            } else {
                quoted
            }
        })
        .collect();
    if needs_speed_dial_index {
        source_cols.push(legacy_speed_dial_index_expression(source_table));
    }
    if needs_cached_audio_kind {
        source_cols.push("'CACHE'".into());
    }

    let sql = format!(
        "INSERT INTO main.{} ({}) SELECT {} FROM {};",
        sql_identifier(table),
        target_cols.join(","),
        source_cols.join(","),
        legacy_table_source_expression(source_table, needs_speed_dial_index)
    );
    conn.execute_batch(&sql)?;
    Ok(())
}

fn user_tables(conn: &Connection, schema: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT name FROM {schema}.sqlite_master \
         WHERE type='table' AND name NOT LIKE 'sqlite_%' \
         AND name NOT IN ('room_master_table','android_metadata')"
    ))?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect::<std::result::Result<Vec<String>, _>>()
        .map_err(DbError::from)
}

fn table_columns(conn: &Connection, schema: &str, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!(
        "PRAGMA {schema}.table_info({})",
        sql_identifier(table)
    ))?;
    let rows = stmt.query_map([], |r| r.get(1))?;
    rows.collect::<std::result::Result<Vec<String>, _>>()
        .map_err(DbError::from)
}

fn required_columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!(
        "PRAGMA main.table_info({})",
        sql_identifier(table)
    ))?;
    let mut required = Vec::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let notnull: i64 = row.get(3)?;
        let default_is_null = matches!(row.get_ref(4)?, rusqlite::types::ValueRef::Null);
        if notnull != 0 && default_is_null {
            required.push(row.get(1)?);
        }
    }
    Ok(required)
}

fn import_version_one(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        r#"
        INSERT INTO main.song (id,title,duration,liked,totalPlayTime,inLibrary,isDownloaded)
        SELECT id,title,duration,liked,0,create_date,CASE WHEN download_state != 0 THEN 1 ELSE 0 END FROM legacy.song;
        INSERT INTO main.artist (id,name,lastUpdateTime) SELECT CAST(id AS TEXT),name,0 FROM legacy.artist;
        INSERT INTO main.playlist (id,name) SELECT CAST(playlistId AS TEXT),name FROM legacy.playlist;
        INSERT INTO main.song_artist_map (songId,artistId,position) SELECT id,CAST(artistId AS TEXT),0 FROM legacy.song WHERE artistId IS NOT NULL;
        INSERT INTO main.playlist_song_map (id,playlistId,songId,position)
        SELECT id,CAST(playlistId AS TEXT),songId,idInPlaylist FROM legacy.playlist_song;
        "#,
    )?;
    Ok(())
}

/// Checks whether `speed_dial_item` migration consistency helper is satisfied on pre-39 DBs.
pub fn normalize_column_map(cols: &[String]) -> HashMap<String, usize> {
    cols.iter()
        .enumerate()
        .map(|(i, c)| (c.clone(), i))
        .collect()
}
