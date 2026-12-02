pub mod backup;
pub mod dao_cache;
pub mod dao_history;
pub mod dao_playlist;
pub mod dao_song;
pub mod db;
pub mod error;
pub mod migrations;
pub mod models;
pub mod schema;

pub use backup::{
    BackupManifest, BackupPlatform, ForeignImportSummary, ForeignLibraryFamily,
    apply_pending_restore, detect_foreign_library_family, ensure_safe_backup_destination,
    export_backup, import_foreign_sqlite_library, stage_restore_archive,
};
pub use db::MusicDatabase;
pub use error::{DbError, Result};
pub use models::*;
pub use schema::{DATABASE_VERSION, IDENTITY_HASH};
