use std::path::PathBuf;

use metrolist_db::backup::{
    ForeignLibraryFamily, apply_pending_restore, ensure_safe_backup_destination, export_backup,
    import_foreign_sqlite_library, stage_restore_archive,
};
use metrolist_db::dao_cache::{
    all_cached_audio_by_kind, delete_pending_scrobble, due_pending_scrobbles, speed_dial_items,
    total_cache_size_bytes, upsert_cached_audio, upsert_pending_scrobble, upsert_speed_dial,
};
use metrolist_db::dao_history::{
    event_count, history_album_statistics, history_artist_statistics,
    history_import_policy_enabled, history_rows, history_song_statistics, history_totals,
    record_history_play, refresh_history_exclusions,
};
use metrolist_db::dao_playlist::{
    add_song_to_playlist, find_playlist_entity, playlist_songs, playlists, upsert_playlist,
};
use metrolist_db::dao_song::{
    lyrics_by_id, search_library_songs, set_song_liked, song_by_id, upsert_artist, upsert_lyrics,
    upsert_song, upsert_song_artist_map,
};
use metrolist_db::migrations::{
    legacy_speed_dial_index_expression, legacy_table_source_expression,
};
use metrolist_db::{
    ArtistEntity, CachedAudioEntity, DATABASE_VERSION, DbError, IDENTITY_HASH, KIND_CACHE,
    LyricsEntity, MusicDatabase, PendingScrobble, PlaylistEntity, SongArtistMap, SongEntity,
    SpeedDialItem,
};
use metrolist_settings::{BlockedArtist, BlockedContent, PlaylistSortType, SettingsStore};
use rusqlite::Connection;
use std::io::Write;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "metrolist_db_test_{name}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixture_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("metrolist-ref")
        .join(rel)
}

#[test]
fn initializes_exact_room_v68_schema() {
    let db = MusicDatabase::open_in_memory().unwrap();
    db.with_conn(|conn| {
        let ver: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        assert_eq!(ver, DATABASE_VERSION);
        let hash: String = conn.query_row(
            "SELECT identity_hash FROM room_master_table WHERE id = 42",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(hash, IDENTITY_HASH);

        let table_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != 'room_master_table'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(table_count, 25);

        let view_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'view'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(view_count, 3);
        Ok(())
    })
    .unwrap();
}

#[test]
fn rejects_database_downgrade() {
    let dir = temp_dir("downgrade");
    let db_path = dir.join("future.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE song (id TEXT PRIMARY KEY, title TEXT); PRAGMA user_version = 99;",
        )
        .unwrap();
    }
    let err = MusicDatabase::open(&db_path).err().unwrap();
    assert!(matches!(
        err,
        DbError::DatabaseDowngrade {
            found: 99,
            supported: 68
        }
    ));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn song_upsert_preserves_custom_metadata_and_hydrates_relations() {
    let db = MusicDatabase::open_in_memory().unwrap();
    db.transaction(|conn| {
        let mut song = SongEntity::new("song-1", "Original Title");
        song.custom_title = Some("My Custom Title".into());
        song.custom_artist = Some("My Artist".into());
        song.in_library = Some(1_700_000_000_000);
        upsert_song(conn, &song)?;

        let artist = ArtistEntity::new("UC12345", "Canonical Artist");
        upsert_artist(conn, &artist)?;
        upsert_song_artist_map(
            conn,
            &SongArtistMap {
                song_id: "song-1".into(),
                artist_id: "UC12345".into(),
                position: 0,
            },
        )?;

        // Re-upsert without custom fields: existing customTitle/customArtist must remain intact.
        let mut refreshed = SongEntity::new("song-1", "Refreshed Title");
        refreshed.in_library = Some(1_700_000_000_000);
        upsert_song(conn, &refreshed)?;
        set_song_liked(conn, "song-1", true)?;
        Ok(())
    })
    .unwrap();

    db.with_conn(|conn| {
        let fetched = song_by_id(conn, "song-1")?.unwrap();
        assert_eq!(fetched.song.title, "Refreshed Title");
        assert_eq!(fetched.song.display_title(), "My Custom Title");
        assert_eq!(fetched.display_artists(), "My Artist");
        assert_eq!(fetched.artists.len(), 1);
        assert!(fetched.song.liked);

        let hits = search_library_songs(conn, "Custom", 10, 0, false)?;
        assert_eq!(hits.len(), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn playlists_lyrics_cache_speed_dial_and_scrobbles_round_trip() {
    let db = MusicDatabase::open_in_memory().unwrap();
    db.transaction(|conn| {
        let mut s = SongEntity::new("vid12345678", "Track One");
        s.thumbnail_url = Some("https://img.example/1.jpg".into());
        upsert_song(conn, &s)?;

        let mut p = PlaylistEntity::new("LP_TEST1", "Favorites");
        p.browse_id = Some("VLREMOTE".into());
        upsert_playlist(conn, &p)?;
        add_song_to_playlist(conn, "LP_TEST1", "vid12345678", Some("sv1"))?;

        let mut lyr = LyricsEntity::new("vid12345678", "[00:01.00]Hello", "LrcLib");
        lyr.offset_ms = -250;
        upsert_lyrics(conn, &lyr)?;

        upsert_speed_dial(
            conn,
            &SpeedDialItem {
                id: "vid12345678".into(),
                secondary_id: None,
                title: "Track One".into(),
                subtitle: Some("Artist".into()),
                subtitle_ids: None,
                thumbnail_url: None,
                r#type: "SONG".into(),
                explicit: false,
                index: 0,
                create_date: 100,
                album_id: None,
                album_name: None,
                music_video_type: None,
                explicitness: None,
            },
        )?;

        upsert_cached_audio(
            conn,
            &CachedAudioEntity {
                song_id: "vid12345678".into(),
                title: "Track One".into(),
                artist: "Artist".into(),
                album: None,
                thumbnail_url: None,
                file_path: "cache/vid12345678.opus".into(),
                mime_type: Some("audio/webm".into()),
                file_size: 4096,
                cached_at: 1000,
                last_accessed_at: 2000,
                cache_location: "DEFAULT".into(),
                kind: KIND_CACHE.into(),
            },
        )?;

        upsert_pending_scrobble(
            conn,
            &PendingScrobble {
                id: "scr-1".into(),
                provider: "lastfm".into(),
                account: "user".into(),
                track: "Track One".into(),
                artist: "Artist".into(),
                album: None,
                album_artist: None,
                duration: Some(200),
                timestamp: 1700,
                attempt_count: 0,
                next_attempt_at_ms: 5000,
            },
        )?;
        Ok(())
    })
    .unwrap();

    db.with_conn(|conn| {
        assert!(find_playlist_entity(conn, "REMOTE")?.is_some());
        let pls = playlists(conn, PlaylistSortType::NAME, false)?;
        assert_eq!(pls.len(), 1);
        assert_eq!(pls[0].thumbnails, vec!["https://img.example/1.jpg"]);
        assert_eq!(playlist_songs(conn, "LP_TEST1")?.len(), 1);
        assert_eq!(lyrics_by_id(conn, "vid12345678")?.unwrap().offset_ms, -250);
        assert_eq!(speed_dial_items(conn)?.len(), 1);
        assert_eq!(total_cache_size_bytes(conn, KIND_CACHE)?, 4096);
        assert_eq!(all_cached_audio_by_kind(conn, KIND_CACHE)?.len(), 1);
        assert_eq!(due_pending_scrobbles(conn, 6000)?.len(), 1);
        delete_pending_scrobble(conn, "scr-1")?;
        assert!(due_pending_scrobbles(conn, 6000)?.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn history_recording_stats_and_exclusions() {
    let db = MusicDatabase::open_in_memory().unwrap();
    db.transaction(|conn| {
        upsert_song(conn, &SongEntity::new("s1", "First"))?;
        upsert_song(conn, &SongEntity::new("s2", "Second"))?;
        let names1 = vec!["Alpha".to_string(), "Beta".to_string()];
        record_history_play(
            conn,
            "s1",
            "First",
            "Alpha, Beta",
            Some(&names1),
            Some("Album A"),
            Some("MPRE_A"),
            Some(180),
            None,
            120_000,
            true,
            "LOCAL",
            1_700_000_000_000,
            None,
            false,
            None,
            None,
            0,
        )?;
        record_history_play(
            conn,
            "s2",
            "Second",
            "Alpha",
            None,
            Some("Album A"),
            Some("MPRE_A"),
            Some(200),
            None,
            60_000,
            true,
            "LOCAL",
            1_700_000_100_000,
            None,
            false,
            None,
            None,
            0,
        )?;

        let totals = history_totals(conn, 0, i64::MAX)?;
        assert_eq!(totals.play_count, 2);
        assert_eq!(totals.play_time_ms, 180_000);
        assert_eq!(history_rows(conn, 10, 0)?.len(), 2);
        assert_eq!(history_song_statistics(conn, 0, i64::MAX)?.len(), 2);
        assert_eq!(history_artist_statistics(conn, 0, i64::MAX)?.len(), 2);
        assert_eq!(history_album_statistics(conn, 0, i64::MAX)?.len(), 1);

        refresh_history_exclusions(
            conn,
            &BlockedContent {
                song_ids: vec!["s2".into()],
                artists: vec![BlockedArtist {
                    id: "UC9".into(),
                    name: "Nobody".into(),
                    thumbnail: None,
                }],
            },
        )?;
        let filtered = history_totals(conn, 0, i64::MAX)?;
        assert_eq!(filtered.play_count, 1);
        assert_eq!(filtered.play_time_ms, 120_000);
        Ok(())
    })
    .unwrap();
}

#[test]
fn backup_export_restore_and_safety_checks() {
    let dir = temp_dir("backup");
    let db_path = dir.join("metrolist.db");
    let archive_path = dir.join("backup.zip");
    let restore_dir = dir.join("pending-restore");

    let db = MusicDatabase::open(&db_path).unwrap();
    db.transaction(|conn| {
        let mut s = SongEntity::new("keep-me", "Saved Song");
        s.in_library = Some(1234);
        upsert_song(conn, &s)?;
        Ok(())
    })
    .unwrap();

    // Must reject live DB and sidecars as backup targets.
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let target = PathBuf::from(format!("{}{}", db_path.display(), suffix));
        assert!(ensure_safe_backup_destination(&db_path, &target).is_err());
    }

    let settings = SettingsStore::in_memory(dir.join("prefs"));
    settings.set_content_language("ja");
    export_backup(&db, &settings, &archive_path).unwrap();
    drop(db);

    // Mutate DB and settings cleanly before staging/applying restore.
    let target_db_path = dir.join("restored-target.db");
    let mut restored_settings = SettingsStore::in_memory(dir.join("prefs2"));
    restored_settings.set_content_language("fr");

    stage_restore_archive(&archive_path, &restore_dir).unwrap();
    let applied =
        apply_pending_restore(&restore_dir, &target_db_path, &mut restored_settings).unwrap();
    assert!(applied);
    assert_eq!(restored_settings.content_language(), "ja");

    let opened = MusicDatabase::open(&target_db_path).unwrap();
    opened
        .with_conn(|conn| {
            assert_eq!(
                song_by_id(conn, "keep-me")?.unwrap().song.title,
                "Saved Song"
            );
            Ok(())
        })
        .unwrap();

    // Reject traversal path entries.
    let bad_zip = dir.join("traversal.zip");
    {
        let file = std::fs::File::create(&bad_zip).unwrap();
        let mut zip = ZipWriter::new(file);
        zip.start_file("../evil.db", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"bad").unwrap();
        zip.finish().unwrap();
    }
    assert!(stage_restore_archive(&bad_zip, &dir.join("bad-out")).is_err());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn restores_android_v1_fixture_and_imports_prism_fixture() {
    let v1_sql_path = fixture_path("desktopApp/src/jvmTest/resources/backup/android-v1.sql");
    let prism_sql_path = fixture_path("shared/src/desktopTest/resources/backup/prism.sql");
    if !v1_sql_path.is_file() || !prism_sql_path.is_file() {
        return;
    }

    let dir = temp_dir("fixtures");
    let v1_db_path = dir.join("android-v1.db");
    {
        let conn = Connection::open(&v1_db_path).unwrap();
        let sql = std::fs::read_to_string(&v1_sql_path).unwrap();
        conn.execute_batch(&sql).unwrap();
    }

    let archive = dir.join("android-v1.zip");
    {
        let file = std::fs::File::create(&archive).unwrap();
        let mut zip = ZipWriter::new(file);
        zip.start_file("backup.json", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(br#"{"formatVersion":2,"platform":"ANDROID","databaseVersion":1}"#)
            .unwrap();
        zip.start_file("song.db", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&std::fs::read(&v1_db_path).unwrap()).unwrap();
        zip.finish().unwrap();
    }

    let restore_dir = dir.join("v1-restore");
    let live_db_path = dir.join("converted.db");
    stage_restore_archive(&archive, &restore_dir).unwrap();
    let mut settings = SettingsStore::in_memory(dir.join("s"));
    assert!(apply_pending_restore(&restore_dir, &live_db_path, &mut settings).unwrap());

    let db = MusicDatabase::open(&live_db_path).unwrap();
    db.with_conn(|conn| {
        let s = song_by_id(conn, "fixture-song")?.unwrap();
        assert_eq!(s.song.title, "Fixture song");
        assert_eq!(playlist_songs(conn, "9")?.len(), 1);
        assert!(!history_import_policy_enabled(conn)?);
        Ok(())
    })
    .unwrap();

    // Now test Prism foreign library SQLite import.
    let prism_db_path = dir.join("prism.db");
    {
        let conn = Connection::open(&prism_db_path).unwrap();
        let sql = std::fs::read_to_string(&prism_sql_path).unwrap();
        conn.execute_batch(&sql).unwrap();
    }
    let summary = import_foreign_sqlite_library(&db, &prism_db_path).unwrap();
    assert_eq!(summary.family, ForeignLibraryFamily::Prism);
    assert_eq!(summary.songs, 3);
    assert_eq!(summary.plays, 2);

    db.with_conn(|conn| {
        assert!(event_count(conn)? >= 2);
        assert!(song_by_id(conn, "aaaaaaaaaaa")?.is_some());
        assert!(song_by_id(conn, "local:42")?.is_none());
        Ok(())
    })
    .unwrap();

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn speed_dial_legacy_index_preserves_ordering() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "ATTACH DATABASE ':memory:' AS legacy; \
         CREATE TABLE speed_dial (id TEXT NOT NULL, \"index\" INTEGER NOT NULL); \
         CREATE TABLE legacy.speed_dial_item (id TEXT NOT NULL, createDate INTEGER NOT NULL); \
         INSERT INTO legacy.speed_dial_item VALUES ('later', 20), ('tie-b', 10), ('tie-a', 10);",
    )
    .unwrap();
    let expr = legacy_speed_dial_index_expression("speed_dial_item");
    let src = legacy_table_source_expression("speed_dial_item", true);
    conn.execute_batch(&format!(
        "INSERT INTO speed_dial (id, \"index\") SELECT id, {expr} FROM {src};"
    ))
    .unwrap();

    let mut stmt = conn
        .prepare("SELECT id, \"index\" FROM speed_dial ORDER BY \"index\"")
        .unwrap();
    let rows: Vec<(String, i32)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("tie-a".into(), 0),
            ("tie-b".into(), 1),
            ("later".into(), 2)
        ]
    );
}
