use std::env;
use std::path::{Path, PathBuf};

/// Selects between the isolated development profile and the standard Metrolist Windows profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileMode {
    DevIsolated,
    CompatMetrolist,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub mode: ProfileMode,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub state_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub local_app_data_dir: PathBuf,
}

impl AppPaths {
    /// Resolves application directories respecting `METROLIST_PROFILE_DIR` and `METROLIST_COMPAT_PROFILE`.
    pub fn resolve() -> Self {
        if let Ok(custom_root) = env::var("METROLIST_PROFILE_DIR") {
            let root = PathBuf::from(custom_root);
            if root.is_absolute() {
                return Self::from_isolated_root(root);
            }
        }

        let compat = env::var("METROLIST_COMPAT_PROFILE")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);

        if compat {
            Self::compat_metrolist()
        } else {
            #[cfg(windows)]
            let base = windows_local_app_data()
                .unwrap_or_else(|| user_home_dir().join(".local/share"))
                .join("Metrolist-Rust-Dev");
            #[cfg(target_os = "macos")]
            let base = user_home_dir()
                .join("Library/Application Support")
                .join("com.kavesh.metrowave");
            #[cfg(all(not(windows), not(target_os = "macos")))]
            let base = xdg_or_home("XDG_DATA_HOME", ".local/share").join("metrowave");
            Self::from_isolated_root(base)
        }
    }

    pub fn from_isolated_root(root: PathBuf) -> Self {
        Self {
            mode: ProfileMode::DevIsolated,
            config_dir: root.join("config"),
            data_dir: root.join("data"),
            state_dir: root.join("state"),
            cache_dir: root.join("cache"),
            local_app_data_dir: root,
        }
    }

    /// Matches `XdgUtils.kt` and `PlatformSettings.desktop.kt` directory layout.
    pub fn compat_metrolist() -> Self {
        let xdg_dir = |var: &str, fallback_rel: &str| -> PathBuf {
            xdg_or_home(var, fallback_rel).join("metrolist")
        };
        #[cfg(windows)]
        let local_app_data = windows_local_app_data()
            .unwrap_or_else(|| user_home_dir().join("AppData/Local"))
            .join("Metrolist");
        #[cfg(not(windows))]
        let local_app_data = xdg_or_home("XDG_DATA_HOME", ".local/share").join("metrolist");

        Self {
            mode: ProfileMode::CompatMetrolist,
            config_dir: xdg_dir("XDG_CONFIG_HOME", ".config"),
            data_dir: xdg_dir("XDG_DATA_HOME", ".local/share"),
            state_dir: xdg_dir("XDG_STATE_HOME", ".local/state"),
            cache_dir: xdg_dir("XDG_CACHE_HOME", ".cache"),
            local_app_data_dir: local_app_data,
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.properties")
    }

    pub fn settings_blobs_dir(&self) -> PathBuf {
        self.config_dir.join("settings-blobs")
    }

    pub fn secrets_file(&self) -> PathBuf {
        self.state_dir.join("secrets.properties")
    }

    pub fn database_file(&self) -> PathBuf {
        self.data_dir.join("metrolist.db")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.state_dir.join("logs")
    }

    pub fn pending_restore_dir(&self) -> PathBuf {
        self.state_dir.join("pending-restore")
    }

    pub fn webview_data_dir(&self) -> PathBuf {
        #[cfg(windows)]
        {
            self.local_app_data_dir.join("WebView2")
        }
        #[cfg(not(windows))]
        {
            self.local_app_data_dir.join("webkit")
        }
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.data_dir.join("downloads")
    }

    pub fn audio_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("audio")
    }

    pub fn image_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("images")
    }

    pub fn video_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("video")
    }

    pub fn animated_artwork_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("animated-artwork")
    }

    pub fn matugen_palette_file(&self) -> PathBuf {
        self.config_dir.join("matugen.properties")
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        for dir in [
            &self.config_dir,
            &self.data_dir,
            &self.state_dir,
            &self.cache_dir,
            &self.logs_dir(),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }
}

fn xdg_or_home(var: &str, fallback_rel: &str) -> PathBuf {
    env::var(var)
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| user_home_dir().join(fallback_rel))
}

fn user_home_dir() -> PathBuf {
    #[cfg(windows)]
    {
        env::var_os("USERPROFILE")
            .or_else(|| env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(".").to_path_buf())
    }
    #[cfg(not(windows))]
    {
        env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(".").to_path_buf())
    }
}

#[cfg(windows)]
fn windows_local_app_data() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_root_places_files_under_expected_subdirs() {
        let root = PathBuf::from(r"C:\Temp\MetrolistTest");
        let paths = AppPaths::from_isolated_root(root.clone());
        assert_eq!(paths.mode, ProfileMode::DevIsolated);
        assert_eq!(
            paths.settings_file(),
            root.join("config").join("settings.properties")
        );
        assert_eq!(
            paths.secrets_file(),
            root.join("state").join("secrets.properties")
        );
        assert_eq!(
            paths.database_file(),
            root.join("data").join("metrolist.db")
        );
    }
}
