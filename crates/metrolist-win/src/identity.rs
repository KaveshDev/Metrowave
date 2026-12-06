use crate::error::Result;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

pub const DEFAULT_AUMID: &str = "com.metrolist.desktop";

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW,
        RegSetValueExW,
    };
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use windows::core::{HSTRING, PCWSTR};

    pub fn set_process_aumid(aumid: &str) -> Result<()> {
        let w = HSTRING::from(aumid);
        unsafe {
            SetCurrentProcessExplicitAppUserModelID(&w)?;
        }
        Ok(())
    }

    fn reg_set_hkcu_string(subkey: &str, name: &str, value: &str) -> Result<()> {
        unsafe {
            let mut hkey = Default::default();
            let sub_w = HSTRING::from(subkey);
            let err = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &sub_w,
                Some(0),
                None,
                REG_OPTION_NON_VOLATILE,
                windows::Win32::System::Registry::KEY_WRITE,
                None,
                &mut hkey,
                None,
            );
            err.ok()?;
            let name_w = HSTRING::from(name);
            let val_utf16: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(
                val_utf16.as_ptr().cast::<u8>(),
                val_utf16.len() * std::mem::size_of::<u16>(),
            );
            let set_res = RegSetValueExW(
                hkey,
                if name.is_empty() {
                    PCWSTR::null()
                } else {
                    PCWSTR::from_raw(name_w.as_ptr())
                },
                Some(0),
                REG_SZ,
                Some(bytes),
            );
            let _ = RegCloseKey(hkey);
            set_res.ok()?;
        }
        Ok(())
    }

    pub fn register_windows_identity(
        aumid: &str,
        display_name: &str,
        icon_path: Option<&Path>,
    ) -> Result<()> {
        let key = format!(r"Software\Classes\AppUserModelId\{aumid}");
        reg_set_hkcu_string(&key, "DisplayName", display_name)?;
        if let Some(icon) = icon_path {
            reg_set_hkcu_string(&key, "IconUri", &icon.to_string_lossy())?;
        }
        Ok(())
    }

    pub fn register_uri_scheme(scheme: &str, display_name: &str, exe_path: &Path) -> Result<()> {
        if !exe_path.is_absolute() || !exe_path.is_file() {
            return Ok(());
        }
        let exe_str = exe_path.to_string_lossy();
        let key = format!(r"Software\Classes\{scheme}");
        reg_set_hkcu_string(&key, "", display_name)?;
        reg_set_hkcu_string(&key, "URL Protocol", "")?;
        reg_set_hkcu_string(
            &format!(r"{key}\DefaultIcon"),
            "",
            &format!(r#""{exe_str}",0"#),
        )?;
        reg_set_hkcu_string(
            &format!(r"{key}\shell\open\command"),
            "",
            &format!(r#""{exe_str}" "%1""#),
        )?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::sync::Mutex;

    static REGISTERED_SCHEMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

    pub fn set_process_aumid(_aumid: &str) -> Result<()> {
        Ok(())
    }

    pub fn register_windows_identity(
        aumid: &str,
        display_name: &str,
        icon_path: Option<&Path>,
    ) -> Result<()> {
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join(".local/share")
            });
        let apps_dir = data_home.join("applications");
        fs::create_dir_all(&apps_dir)?;
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("metrowave"));
        let icon_value = icon_path
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| aumid.to_string());
        let schemes = REGISTERED_SCHEMES
            .lock()
            .ok()
            .map(|s| {
                s.iter()
                    .map(|sc| format!("x-scheme-handler/{sc};"))
                    .collect::<String>()
            })
            .unwrap_or_default();
        let desktop_content = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name={display_name}\n\
             Exec=\"{}\" %u\n\
             Icon={icon_value}\n\
             Terminal=false\n\
             Categories=AudioVideo;Audio;Music;Player;\n\
             StartupWMClass={aumid}\n\
             {}\n",
            exe.display(),
            if schemes.is_empty() {
                String::new()
            } else {
                format!("MimeType={schemes}")
            }
        );
        let desktop_file = apps_dir.join(format!("{aumid}.desktop"));
        let _ = fs::write(desktop_file, desktop_content);
        Ok(())
    }

    pub fn register_uri_scheme(scheme: &str, display_name: &str, exe_path: &Path) -> Result<()> {
        if !exe_path.is_absolute() {
            return Ok(());
        }
        if let Ok(mut list) = REGISTERED_SCHEMES.lock()
            && !list.iter().any(|s| s == scheme)
        {
            list.push(scheme.to_string());
        }
        let _ = register_windows_identity("com.kavesh.metrowave", display_name, None);
        let scheme_mime = format!("x-scheme-handler/{scheme}");
        let desktop_name = "com.kavesh.metrowave.desktop";
        let _ = std::process::Command::new("xdg-mime")
            .args(["default", desktop_name, &scheme_mime])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;

    pub fn set_process_aumid(_aumid: &str) -> Result<()> {
        Ok(())
    }

    pub fn register_windows_identity(
        _aumid: &str,
        _display_name: &str,
        _icon_path: Option<&Path>,
    ) -> Result<()> {
        Ok(())
    }

    pub fn register_uri_scheme(_scheme: &str, _display_name: &str, _exe_path: &Path) -> Result<()> {
        // URI schemes (`metrolist://`, `metrolist-auth://`) are declared via `Info.plist` CFBundleURLTypes.
        Ok(())
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;

    pub fn set_process_aumid(_aumid: &str) -> Result<()> {
        Ok(())
    }

    pub fn register_windows_identity(
        _aumid: &str,
        _display_name: &str,
        _icon_path: Option<&Path>,
    ) -> Result<()> {
        Ok(())
    }

    pub fn register_uri_scheme(_scheme: &str, _display_name: &str, _exe_path: &Path) -> Result<()> {
        Ok(())
    }
}

pub use imp::{register_uri_scheme, register_windows_identity, set_process_aumid};

/// Exclusive single-instance file lock + restore signal directory matching `DesktopSingleInstance`.
pub struct SingleInstanceGuard {
    _lock_file: File,
    _watcher: Option<RecommendedWatcher>,
    directory: PathBuf,
    prefix: String,
}

impl SingleInstanceGuard {
    /// Tries to acquire single-instance ownership.
    /// Returns `Ok(Some(guard))` if this process is primary, or `Ok(None)` after signaling the running instance.
    pub fn try_acquire(
        directory: impl AsRef<Path>,
        identifier: &str,
        forward_payload: Option<&str>,
        restore_tx: mpsc::UnboundedSender<Option<String>>,
    ) -> Result<Option<Self>> {
        let dir = directory.as_ref().to_path_buf();
        fs::create_dir_all(&dir)?;
        let lock_path = dir.join(format!("{identifier}.lock"));
        let prefix = format!("{identifier}.restore-");

        let lock_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;

        match lock_file.try_lock() {
            Ok(()) => {}
            Err(_) => {
                drop(lock_file);
                Self::write_restore_signal(&dir, &prefix, forward_payload)?;
                return Ok(None);
            }
        }

        Self::drain_restore_signals(&dir, &prefix, &restore_tx);

        let watch_dir = dir.clone();
        let watch_prefix = prefix.clone();
        let watcher = notify::recommended_watcher(move |res: std::result::Result<Event, _>| {
            let Ok(ev) = res else { return };
            if matches!(ev.kind, EventKind::Create(_) | EventKind::Modify(_)) {
                Self::drain_restore_signals(&watch_dir, &watch_prefix, &restore_tx);
            }
        })?;
        let mut guard = Self {
            _lock_file: lock_file,
            _watcher: None,
            directory: dir,
            prefix,
        };
        let mut w = watcher;
        w.watch(&guard.directory, RecursiveMode::NonRecursive)?;
        guard._watcher = Some(w);
        Ok(Some(guard))
    }

    fn write_restore_signal(dir: &Path, prefix: &str, payload: Option<&str>) -> Result<()> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = dir.join(format!("{prefix}{nanos}.tmp"));
        let ready = dir.join(format!("{prefix}{nanos}.ready"));
        {
            let mut f = File::create(&tmp)?;
            if let Some(p) = payload.filter(|s| !s.trim().is_empty()) {
                f.write_all(p.trim().as_bytes())?;
            }
            f.sync_all()?;
        }
        fs::rename(&tmp, &ready)?;
        Ok(())
    }

    fn drain_restore_signals(dir: &Path, prefix: &str, tx: &mpsc::UnboundedSender<Option<String>>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with(prefix) && name.ends_with(".ready") {
                let text = fs::read_to_string(&path).ok().map(|s| s.trim().to_string());
                let _ = fs::remove_file(&path);
                let _ = tx.send(text.filter(|s| !s.is_empty()));
            }
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if let Ok(entries) = fs::read_dir(&self.directory) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&self.prefix))
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }
}

/// Opts the process out of background throttling so audio playback stays glitch-free when minimized.
pub fn disable_background_throttling() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{
            ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess,
            PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetPriorityClass,
            SetProcessInformation,
        };
        let proc = GetCurrentProcess();
        let _ = SetPriorityClass(proc, ABOVE_NORMAL_PRIORITY_CLASS);
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        let _ = SetProcessInformation(
            proc,
            ProcessPowerThrottling,
            (&raw const state).cast(),
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
    }
}
