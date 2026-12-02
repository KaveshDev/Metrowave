use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::dpapi::{SecretStore, SecretStoreError};
use crate::enums::*;
use crate::keys::*;
use crate::paths::AppPaths;
use crate::properties::{
    PropertiesError, atomic_write_bytes, load_properties_with_pending, parse_properties,
    serialize_properties,
};

pub const DEFAULT_LISTEN_TOGETHER_SERVER_URL: &str = "wss://metroserverx.meowery.eu/ws";
pub const DEFAULT_FARADAY_PLAYER_CONFIG_URL: &str =
    "https://raw.githubusercontent.com/MetrolistGroup/faraday/master/registry/player_configs.json";
pub const DEFAULT_LYRICS_AI_MODEL: &str = "google/gemini-2.5-flash";

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Properties error: {0}")]
    Properties(#[from] PropertiesError),
    #[error("Secret store error: {0}")]
    Secret(#[from] SecretStoreError),
    #[error("Invalid portable settings: {0}")]
    InvalidPortable(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum SettingType {
    STRING,
    BOOLEAN,
    INT,
    LONG,
    FLOAT,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableSetting {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: SettingType,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableSettings {
    pub format_version: i32,
    pub entries: Vec<PortableSetting>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TempoPitchPreset {
    pub id: String,
    pub name: String,
    pub speed: f32,
    pub pitch: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedSong {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub artist_names: Vec<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedArtist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedContent {
    #[serde(default)]
    pub song_ids: Vec<String>,
    #[serde(default)]
    pub artists: Vec<BlockedArtist>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibrarySorting {
    pub sort: LibraryContentSort,
    pub direction: SortDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPlaylistSongSorting {
    pub sort: PlaylistSongSort,
    pub direction: SortDirection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPlaylistCollectionSorting {
    pub sort: CollectionSort,
    pub direction: SortDirection,
}

#[derive(Debug)]
struct InnerState {
    paths: AppPaths,
    public: BTreeMap<String, String>,
    secrets: SecretStore,
    blobs: BTreeMap<String, String>,
    dirty_public: bool,
    dirty_secrets: bool,
    dirty_blobs: BTreeMap<String, Option<String>>,
}

/// Thread-safe desktop settings store preserving 1:1 `.properties`, DPAPI secrets, and blob files.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    inner: Arc<RwLock<InnerState>>,
}

impl SettingsStore {
    pub fn open(paths: AppPaths) -> Result<Self, SettingsError> {
        paths.ensure_dirs()?;
        let mut public = load_properties_with_pending(&paths.settings_file())?;
        let mut secrets = SecretStore::load(&paths.secrets_file());

        // Migrate any legacy public secrets or inline large blobs just like `PlatformSettings.desktop.kt`.
        let mut migrated_secrets = false;
        let mut migrated_public = false;
        for &secret_key in SECRET_KEYS {
            if let Some(val) = public.remove(secret_key) {
                if !secrets.contains(secret_key) {
                    secrets.put(secret_key, val);
                    migrated_secrets = true;
                }
                migrated_public = true;
            }
        }
        if migrated_secrets {
            secrets.flush(&paths.secrets_file())?;
        }

        let blobs_dir = paths.settings_blobs_dir();
        let mut blobs = BTreeMap::new();
        for &blob_key in LARGE_SETTING_KEYS {
            let blob_path = blobs_dir.join(blob_key);
            if let Some(inline_val) = public.remove(blob_key) {
                if !blob_path.exists() {
                    atomic_write_bytes(&blob_path, inline_val.as_bytes(), false)?;
                }
                migrated_public = true;
            }
            if blob_path.exists()
                && let Ok(content) = fs::read_to_string(&blob_path)
            {
                blobs.insert(blob_key.to_string(), content);
            }
        }
        if migrated_public {
            let serialized = serialize_properties(&public, Some("Metrolist desktop settings"));
            atomic_write_bytes(&paths.settings_file(), serialized.as_bytes(), true)?;
        }

        Ok(Self {
            inner: Arc::new(RwLock::new(InnerState {
                paths,
                public,
                secrets,
                blobs,
                dirty_public: false,
                dirty_secrets: false,
                dirty_blobs: BTreeMap::new(),
            })),
        })
    }

    /// Creates an ephemeral in-memory store backed by `root` only if flushed explicitly.
    pub fn in_memory(root: impl Into<std::path::PathBuf>) -> Self {
        Self {
            inner: Arc::new(RwLock::new(InnerState {
                paths: AppPaths::from_isolated_root(root.into()),
                public: BTreeMap::new(),
                secrets: SecretStore::default(),
                blobs: BTreeMap::new(),
                dirty_public: false,
                dirty_secrets: false,
                dirty_blobs: BTreeMap::new(),
            })),
        }
    }

    pub fn paths(&self) -> AppPaths {
        self.inner.read().expect("settings lock").paths.clone()
    }

    pub fn get_string(&self, key: &str, default: &str) -> String {
        self.get_string_opt(key)
            .unwrap_or_else(|| default.to_string())
    }

    pub fn get_string_opt(&self, key: &str) -> Option<String> {
        let guard = self.inner.read().expect("settings lock");
        if is_secret_key(key) {
            return guard.secrets.get(key).map(ToString::to_string);
        }
        if is_large_blob_key(key) {
            if let Some(pending) = guard.dirty_blobs.get(key) {
                return pending.clone();
            }
            return guard.blobs.get(key).cloned();
        }
        guard.public.get(key).cloned()
    }

    pub fn set_string(&self, key: &str, value: impl Into<String>) {
        let value = value.into();
        let mut guard = self.inner.write().expect("settings lock");
        if is_secret_key(key) {
            if guard.secrets.get(key) == Some(value.as_str()) {
                return;
            }
            guard.secrets.put(key, value);
            guard.dirty_secrets = true;
            return;
        }
        if is_large_blob_key(key) {
            if guard.blobs.get(key).map(String::as_str) == Some(value.as_str()) {
                return;
            }
            guard.blobs.insert(key.to_string(), value.clone());
            guard.dirty_blobs.insert(key.to_string(), Some(value));
            return;
        }
        if guard.public.get(key).map(String::as_str) == Some(value.as_str()) {
            return;
        }
        guard.public.insert(key.to_string(), value);
        guard.dirty_public = true;
    }

    pub fn remove(&self, key: &str) {
        let mut guard = self.inner.write().expect("settings lock");
        if is_secret_key(key) {
            if guard.secrets.remove(key).is_some() {
                guard.dirty_secrets = true;
            }
        } else if is_large_blob_key(key) {
            guard.blobs.remove(key);
            guard.dirty_blobs.insert(key.to_string(), None);
        } else if guard.public.remove(key).is_some() {
            guard.dirty_public = true;
        }
    }

    pub fn has_key(&self, key: &str) -> bool {
        self.get_string_opt(key).is_some()
    }

    pub fn get_bool(&self, key: &str, default: bool) -> bool {
        self.get_string_opt(key)
            .and_then(|v| match v.trim() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            })
            .unwrap_or(default)
    }

    pub fn set_bool(&self, key: &str, value: bool) {
        self.set_string(key, if value { "true" } else { "false" });
    }

    pub fn get_i32(&self, key: &str, default: i32) -> i32 {
        self.get_string_opt(key)
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(default)
    }

    pub fn set_i32(&self, key: &str, value: i32) {
        self.set_string(key, value.to_string());
    }

    pub fn get_i64(&self, key: &str, default: i64) -> i64 {
        self.get_string_opt(key)
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(default)
    }

    pub fn set_i64(&self, key: &str, value: i64) {
        self.set_string(key, value.to_string());
    }

    pub fn get_f32(&self, key: &str, default: f32) -> f32 {
        self.get_string_opt(key)
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(default)
    }

    pub fn set_f32(&self, key: &str, value: f32) {
        self.set_string(key, value.to_string());
    }

    pub fn flush(&self) -> Result<(), SettingsError> {
        let mut guard = self.inner.write().expect("settings lock");
        let blobs_dir = guard.paths.settings_blobs_dir();
        let dirty_blobs = std::mem::take(&mut guard.dirty_blobs);
        for (key, value) in dirty_blobs {
            let file = blobs_dir.join(&key);
            match value {
                Some(content) => atomic_write_bytes(&file, content.as_bytes(), false)?,
                None => {
                    if file.exists() {
                        let _ = fs::remove_file(file);
                    }
                }
            }
        }
        if guard.dirty_secrets {
            let path = guard.paths.secrets_file();
            guard.secrets.flush(&path)?;
            guard.dirty_secrets = false;
        }
        if guard.dirty_public {
            let path = guard.paths.settings_file();
            let serialized =
                serialize_properties(&guard.public, Some("Metrolist desktop settings"));
            atomic_write_bytes(&path, serialized.as_bytes(), true)?;
            guard.dirty_public = false;
        }
        Ok(())
    }

    // Typed accessors matching `Settings.kt` defaults.
    pub fn theme_mode(&self) -> ThemeMode {
        ThemeMode::from_ordinal(self.get_i32("themeMode", ThemeMode::AUTO.ordinal()))
            .unwrap_or(ThemeMode::AUTO)
    }

    pub fn set_theme_mode(&self, mode: ThemeMode) {
        self.set_i32("themeMode", mode.ordinal());
    }

    pub fn auto_pure_black(&self) -> bool {
        self.get_bool(AUTO_PURE_BLACK, false)
    }

    pub fn material_you_enabled(&self) -> bool {
        self.get_bool("materialYouEnabled", true)
    }

    pub fn dynamic_theme(&self) -> bool {
        self.get_bool("dynamicTheme", true)
    }

    pub fn selected_theme_color(&self) -> i64 {
        self.get_i64("selectedThemeColor", 0)
    }

    pub fn theme_palette_style(&self) -> ThemePaletteStyle {
        ThemePaletteStyle::from_ordinal(
            self.get_i32("themePaletteStyle", ThemePaletteStyle::TONAL_SPOT.ordinal()),
        )
        .unwrap_or(ThemePaletteStyle::TONAL_SPOT)
    }

    pub fn matugen_theme(&self) -> bool {
        self.get_bool(MATUGEN_THEME, false)
    }

    pub fn app_language(&self) -> String {
        self.get_string(APP_LANGUAGE, "SYSTEM")
    }

    pub fn content_language(&self) -> String {
        self.get_string("contentLanguage", "SYSTEM")
    }

    pub fn set_content_language(&self, lang: &str) {
        self.set_string("contentLanguage", lang);
    }

    pub fn content_country(&self) -> String {
        self.get_string("contentCountry", "SYSTEM")
    }

    pub fn app_layout(&self) -> AppLayout {
        AppLayout::from_ordinal(self.get_i32("appLayout", AppLayout::EXPRESS.ordinal()))
            .unwrap_or(AppLayout::EXPRESS)
    }

    pub fn player_type(&self) -> PlayerType {
        PlayerType::from_ordinal(self.get_i32("playerType", PlayerType::MODERN.ordinal()))
            .unwrap_or(PlayerType::MODERN)
    }

    pub fn mini_player_type(&self) -> MiniPlayerType {
        MiniPlayerType::from_ordinal(
            self.get_i32("miniPlayerType", MiniPlayerType::EXPRESSIVE.ordinal()),
        )
        .unwrap_or(MiniPlayerType::EXPRESSIVE)
    }

    pub fn player_background_style(&self) -> PlayerBackgroundStyle {
        PlayerBackgroundStyle::from_ordinal(self.get_i32(
            "playerBackgroundStyle",
            PlayerBackgroundStyle::SOLID.ordinal(),
        ))
        .unwrap_or(PlayerBackgroundStyle::SOLID)
    }

    pub fn density_scale_factor(&self) -> f32 {
        self.get_f32(DENSITY_SCALE, 1.0)
    }

    pub fn volume(&self) -> f32 {
        self.get_f32("volume", 0.7).clamp(0.0, 1.0)
    }

    pub fn set_volume(&self, v: f32) {
        self.set_f32("volume", v.clamp(0.0, 1.0));
    }

    pub fn playback_speed(&self) -> f32 {
        self.get_f32(PLAYBACK_SPEED, 1.0)
    }

    pub fn playback_pitch(&self) -> f32 {
        self.get_f32(PLAYBACK_PITCH, 1.0)
    }

    pub fn varispeed(&self) -> bool {
        self.get_bool(VARISPEED, false)
    }

    pub fn use_legacy_shuffle(&self) -> bool {
        self.get_bool(USE_LEGACY_SHUFFLE, true)
    }

    pub fn keep_paused_on_song_change(&self) -> bool {
        self.get_bool(KEEP_PAUSED_ON_SONG_CHANGE, false)
    }

    pub fn crossfade_enabled(&self) -> bool {
        self.get_bool("crossfadeEnabled", false)
    }

    pub fn crossfade_duration(&self) -> f32 {
        self.get_f32("crossfadeDuration", 10.0)
    }

    pub fn crossfade_gapless(&self) -> bool {
        self.get_bool("crossfadeGapless", true)
    }

    pub fn audio_normalization(&self) -> bool {
        self.get_bool("audioNormalization", false)
    }

    pub fn loudness_level(&self) -> LoudnessLevel {
        LoudnessLevel::from_ordinal(self.get_i32(LOUDNESS_LEVEL, LoudnessLevel::BALANCED.ordinal()))
            .unwrap_or(LoudnessLevel::BALANCED)
    }

    pub fn equalizer_enabled(&self) -> bool {
        self.get_bool(EQUALIZER_ENABLED, false)
    }

    pub fn audio_boost_db(&self) -> f32 {
        self.get_f32(AUDIO_BOOST_DB, 0.0)
    }

    pub fn skip_silence(&self) -> bool {
        self.get_bool("skipSilence", false)
    }

    pub fn skip_silence_instant(&self) -> bool {
        self.get_bool("skipSilenceInstant", false)
    }

    pub fn sponsor_block_enabled(&self) -> bool {
        self.get_bool(SPONSOR_BLOCK_ENABLED, false)
    }

    pub fn song_cache_enabled(&self) -> bool {
        self.get_bool("songCacheEnabled", false)
    }

    pub fn max_song_cache_mb(&self) -> i32 {
        self.get_i32("maxSongCacheSize", 1024)
    }

    pub fn max_image_cache_mb(&self) -> i32 {
        self.get_i32("maxImageCacheSize", 512)
    }

    pub fn sidebar_nav_items(&self) -> Vec<NavItem> {
        let raw = self.get_string(
            "sidebarNavItems",
            "HOME:true,LIBRARY:true,HISTORY:true,STATISTICS:true,LISTEN_TOGETHER:true",
        );
        let parsed: Vec<NavItem> = raw
            .split(',')
            .filter_map(|item| {
                let (id, vis) = item.split_once(':')?;
                Some(NavItem {
                    id: id.trim().to_string(),
                    visible: vis.trim() == "true",
                })
            })
            .collect();
        if parsed.is_empty() {
            vec![
                NavItem {
                    id: navigation_id::HOME.into(),
                    visible: true,
                },
                NavItem {
                    id: navigation_id::LIBRARY.into(),
                    visible: true,
                },
                NavItem {
                    id: navigation_id::HISTORY.into(),
                    visible: true,
                },
                NavItem {
                    id: navigation_id::STATISTICS.into(),
                    visible: true,
                },
                NavItem {
                    id: navigation_id::LISTEN_TOGETHER.into(),
                    visible: true,
                },
            ]
        } else {
            parsed
        }
    }

    pub fn home_section_visibility_map(&self) -> BTreeMap<String, bool> {
        let raw = self.get_string("homeSectionVisibility", "");
        let trimmed = raw.trim_start();
        if trimmed.starts_with('{') {
            serde_json::from_str(trimmed).unwrap_or_default()
        } else {
            let mut map = BTreeMap::new();
            for pair in raw.split(',') {
                if let Some((k, v)) = pair.rsplit_once(':')
                    && (v == "true" || v == "false")
                {
                    map.insert(k.to_string(), v == "true");
                }
            }
            map
        }
    }

    pub fn should_show_home_section(&self, section_key: &str, legacy_title: &str) -> bool {
        let map = self.home_section_visibility_map();
        if let Some(&vis) = map.get(section_key) {
            return vis;
        }
        if let Some(&vis) = map.get(legacy_title) {
            return vis;
        }
        true
    }

    pub fn toggle_home_section_visibility(&self, section_key: &str, visible: bool) {
        let mut map = self.home_section_visibility_map();
        map.insert(section_key.to_string(), visible);
        if let Ok(json) = serde_json::to_string(&map) {
            self.set_string("homeSectionVisibility", json);
        }
    }

    pub fn saved_window_size(&self) -> (u32, u32) {
        let w = self.get_i32("savedWidth", 1080).max(640) as u32;
        let h = self.get_i32("savedHeight", 720).max(480) as u32;
        (w, h)
    }

    pub fn enable_system_window_frame(&self) -> bool {
        self.get_bool("enableSystemWindowFrame", false)
    }

    pub fn minimize_to_tray_on_close(&self) -> bool {
        self.get_bool("minimizeToTrayOnClose", false)
    }

    pub fn desktop_tray_toggle_on_click(&self) -> bool {
        self.get_bool("desktopTrayToggleOnClick", true)
    }

    pub fn listen_together_enabled(&self) -> bool {
        self.get_bool(LISTEN_TOGETHER_ENABLED, true)
    }

    pub fn listen_together_server_url(&self) -> String {
        self.get_string(
            "listenTogetherServerUrl",
            DEFAULT_LISTEN_TOGETHER_SERVER_URL,
        )
    }

    pub fn inner_tube_cookie(&self) -> String {
        self.get_string("innerTubeCookie", "")
    }

    pub fn visitor_data(&self) -> String {
        self.get_string("visitorData", "")
    }

    pub fn data_sync_id(&self) -> String {
        self.get_string("dataSyncId", "")
    }

    pub fn inner_tube_auth_user(&self) -> String {
        self.get_string("innerTubeAuthUser", "0")
    }

    pub fn artist_name_aliases(&self) -> BTreeMap<String, String> {
        let raw = self.get_string(ARTIST_NAME_ALIASES_JSON, "{}");
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn export_portable_settings(&self) -> PortableSettings {
        let excluded = backup_excluded_keys();
        let guard = self.inner.read().expect("settings lock");
        let mut entries = Vec::new();
        for (k, v) in &guard.public {
            if !excluded.contains(k.as_str()) {
                entries.push(PortableSetting {
                    key: k.clone(),
                    kind: infer_setting_type(k, v),
                    value: v.clone(),
                });
            }
        }
        for k in guard.secrets.keys() {
            if !excluded.contains(k)
                && let Some(v) = guard.secrets.get(k)
            {
                entries.push(PortableSetting {
                    key: k.to_string(),
                    kind: infer_setting_type(k, v),
                    value: v.to_string(),
                });
            }
        }
        entries.sort_by(|a, b| a.key.cmp(&b.key));
        PortableSettings {
            format_version: 1,
            entries,
        }
    }

    pub fn validate_portable_settings(backup: &PortableSettings) -> Result<(), SettingsError> {
        if !(1..=1).contains(&backup.format_version) {
            return Err(SettingsError::InvalidPortable(format!(
                "Unsupported backup settings version {}",
                backup.format_version
            )));
        }
        let mut seen = BTreeSet::new();
        for entry in &backup.entries {
            if !seen.insert(&entry.key) {
                return Err(SettingsError::InvalidPortable(format!(
                    "Duplicate backup setting {}",
                    entry.key
                )));
            }
        }
        Ok(())
    }

    pub fn import_portable_settings(&self, backup: &PortableSettings) -> Result<(), SettingsError> {
        Self::validate_portable_settings(backup)?;
        let excluded = backup_excluded_keys();
        for entry in &backup.entries {
            if excluded.contains(entry.key.as_str()) {
                continue;
            }
            self.set_string(&entry.key, &entry.value);
        }
        self.flush()
    }

    /// Restores an exact pre-restore snapshot when rolling back a failed backup installation.
    pub fn restore_backup_settings_snapshot(
        &self,
        snapshot: &PortableSettings,
    ) -> Result<(), SettingsError> {
        Self::validate_portable_settings(snapshot)?;
        {
            let mut guard = self.inner.write().expect("settings lock");
            guard.public.clear();
            guard.blobs.clear();
            guard.dirty_public = true;
            guard.dirty_secrets = true;
        }
        for entry in &snapshot.entries {
            self.set_string(&entry.key, &entry.value);
        }
        self.flush()
    }

    /// Reads legacy Java `.properties` or XML preferences into `PortableSettings`.
    pub fn parse_legacy_properties_bytes(
        &self,
        text: &str,
    ) -> Result<PortableSettings, SettingsError> {
        let props = parse_properties(text)?;
        let entries = props
            .into_iter()
            .map(|(key, value)| {
                let kind = infer_setting_type(&key, &value);
                PortableSetting { key, kind, value }
            })
            .collect();
        Ok(PortableSettings {
            format_version: 1,
            entries,
        })
    }
}

fn infer_setting_type(_key: &str, value: &str) -> SettingType {
    if value == "true" || value == "false" {
        SettingType::BOOLEAN
    } else if value.parse::<i32>().is_ok() {
        SettingType::INT
    } else if value.parse::<i64>().is_ok() {
        SettingType::LONG
    } else if value.parse::<f32>().is_ok() {
        SettingType::FLOAT
    } else {
        SettingType::STRING
    }
}

fn backup_excluded_keys() -> BTreeSet<&'static str> {
    let mut set = BTreeSet::new();
    for k in [
        DISCORD_PENDING_AUTH_SESSION,
        LYRICS_OPEN_ROUTER_OAUTH_SESSION,
        "spotifySession",
        "listenTogetherPairedRoomCode",
        "deviceConnectPairedDevices",
        "lastFmSessionExpired",
        AI_SLOP_BLOCKLIST_CACHE,
        AI_SLOP_BLOCKLIST_UPDATED_AT,
        SPEED_DIAL_ARTWORK_REFRESH_TIMES,
        "customDownloadPath",
        DOWNLOAD_QUEUE_JSON,
        KNOWN_UPLOAD_IDS_JSON,
        HAS_NEW_UPLOADS,
        "desktopOnboardingComplete",
        "desktopOnboardingInitialized",
        "desktopPendingOnboardingSentryConsent",
        SENTRY_ENABLED,
        COLLECTION_COVERS,
        "deviceConnectEnabled",
        DEVICE_CONNECT_EXPERIMENTAL_ENABLED,
        "deviceConnectDeviceId",
        "deviceConnectLastUsedDeviceId",
        "listenTogetherAutoJoinPairedRoom",
        "cachedAvailableUpdateJson",
        "cachedUpdateReleasesJson",
        "pendingUpdateReleaseJson",
        "installedNightlyDigest",
        "lastUpdateCheckTime",
        DEVTOOLS_UNLOCKED,
        DEVTOOLS_PLAYBACK_CLIENT,
        DEVTOOLS_BENCHMARK_CLIENTS,
        DESKTOP_RENDER_BACKEND,
        PLAYBACK_CLIENT_HEALTH_JSON,
        APPLE_MUSIC_ARTIST_CACHE_JSON,
        LASTFM_ARTIST_CACHE_JSON,
        LASTFM_PHOTO_CACHE_JSON,
        AUTO_BACKUP_ENABLED,
        AUTO_BACKUP_FREQUENCY,
        AUTO_BACKUP_LAST_SUCCESS_EPOCH,
    ] {
        set.insert(k);
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_paths(name: &str) -> AppPaths {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("metrolist_settings_test_{name}_{stamp}"));
        AppPaths::from_isolated_root(dir)
    }

    #[test]
    fn settings_persists_public_secrets_and_blobs() {
        let paths = temp_paths("persist");
        let store = SettingsStore::open(paths.clone()).unwrap();
        store.set_theme_mode(ThemeMode::PURE_BLACK);
        store.set_string("innerTubeCookie", "SAPISID=secret123");
        store.set_string("lastHomePageJson", "{\"sections\":[]}");
        store.flush().unwrap();

        let reloaded = SettingsStore::open(paths.clone()).unwrap();
        assert_eq!(reloaded.theme_mode(), ThemeMode::PURE_BLACK);
        assert_eq!(reloaded.inner_tube_cookie(), "SAPISID=secret123");
        assert_eq!(
            reloaded.get_string("lastHomePageJson", ""),
            "{\"sections\":[]}"
        );

        // Secrets must never appear in plaintext `settings.properties`.
        let public_raw = fs::read_to_string(paths.settings_file()).unwrap();
        assert!(!public_raw.contains("SAPISID=secret123"));
        let _ = fs::remove_dir_all(paths.local_app_data_dir);
    }
}
