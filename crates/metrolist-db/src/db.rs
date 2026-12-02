use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, OpenFlags};

use crate::error::{DbError, Result};
use crate::migrations::{copy_legacy_backup_tables, validate_database_file};
use crate::schema::{
    DATABASE_VERSION, IDENTITY_HASH, apply_v68_schema, recover_legacy_user_lyrics,
};

/// Thread-safe handle to the SQLite v68 Metrolist database.
pub struct MusicDatabase {
    conn: Mutex<Connection>,
    path: Option<PathBuf>,
}

impl MusicDatabase {
    /// Opens or creates the database at `path`, upgrading older compatible schemas in place.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let existing_version = inspect_existing_version(&path)?;
        if let Some(version) = existing_version {
            if version > DATABASE_VERSION {
                return Err(DbError::DatabaseDowngrade {
                    found: version,
                    supported: DATABASE_VERSION,
                });
            }
            if version > 0 && version < DATABASE_VERSION {
                upgrade_database_in_place(&path, version)?;
            }
        }

        let conn = Connection::open(&path)?;
        configure_connection(&conn)?;
        ensure_initialized(&conn)?;
        recover_legacy_user_lyrics(&conn)?;

        Ok(Self {
            conn: Mutex::new(conn),
            path: Some(path),
        })
    }

    /// Opens a fresh in-memory v68 database for isolated unit tests.
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        configure_connection(&conn)?;
        apply_v68_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: None,
        })
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Executes `f` under an exclusive lock on the underlying SQLite connection.
    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let guard = self.lock_conn();
        f(&guard)
    }

    /// Runs `f` inside an immediate SQLite transaction, rolling back automatically on error.
    pub fn transaction<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut guard = self.lock_conn();
        let tx = guard.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    /// Exports a consistent snapshot via `VACUUM main INTO` to `destination`.
    pub fn vacuum_into(&self, destination: impl AsRef<Path>) -> Result<()> {
        let destination = destination.as_ref();
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if destination.exists() {
            std::fs::remove_file(destination)?;
        }
        let escaped = destination.to_string_lossy().replace('\'', "''");
        self.with_conn(|conn| {
            conn.execute_batch(&format!("VACUUM main INTO '{escaped}';"))?;
            Ok(())
        })
    }

    fn lock_conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn configure_connection(conn: &Connection) -> Result<()> {
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    Ok(())
}

fn ensure_initialized(conn: &Connection) -> Result<()> {
    let user_version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let has_song_table: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'song')",
        [],
        |r| r.get(0),
    )?;
    if user_version == 0 && !has_song_table {
        apply_v68_schema(conn)?;
        return Ok(());
    }
    if !has_song_table {
        return Err(DbError::InvalidData(
            "Database exists without required `song` table".to_string(),
        ));
    }
    let identity: Option<String> = conn
        .query_row(
            "SELECT identity_hash FROM room_master_table WHERE id = 42",
            [],
            |r| r.get(0),
        )
        .ok();
    if user_version != DATABASE_VERSION || identity.as_deref() != Some(IDENTITY_HASH) {
        return Err(DbError::InvalidData(format!(
            "Unsupported schema version {user_version} or identity hash {identity:?}"
        )));
    }
    Ok(())
}

fn inspect_existing_version(path: &Path) -> Result<Option<i32>> {
    if !path.is_file() || std::fs::metadata(path)?.len() == 0 {
        return Ok(None);
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let has_tables: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'song')",
        [],
        |r| r.get(0),
    )?;
    if !has_tables {
        return Ok(None);
    }
    let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    Ok(Some(version))
}

fn upgrade_database_in_place(path: &Path, legacy_version: i32) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| DbError::InvalidData("Database path has no parent".into()))?;
    let temp_target = parent.join(format!(
        "{}.upgrade-{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let _ = std::fs::remove_file(&temp_target);

    {
        let conn = Connection::open(&temp_target)?;
        configure_connection(&conn)?;
        apply_v68_schema(&conn)?;
        copy_legacy_backup_tables(&conn, path, legacy_version)?;
    }

    let upgraded_ver = validate_database_file(&temp_target)?;
    if upgraded_ver != DATABASE_VERSION {
        let _ = std::fs::remove_file(&temp_target);
        return Err(DbError::InvalidData(format!(
            "Upgraded database version {upgraded_ver} != {DATABASE_VERSION}"
        )));
    }

    // Remove WAL/SHM sidecars of the old database before atomic replacement.
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    let shm = PathBuf::from(format!("{}-shm", path.display()));
    let _ = std::fs::remove_file(&wal);
    let _ = std::fs::remove_file(&shm);
    std::fs::rename(&temp_target, path)?;
    Ok(())
}
