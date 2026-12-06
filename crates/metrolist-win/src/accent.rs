use crate::error::{Result, WinError};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatugenColorScheme {
    pub primary: u32,
    pub on_primary: u32,
    pub primary_container: u32,
    pub on_primary_container: u32,
    pub inverse_primary: u32,
    pub secondary: u32,
    pub on_secondary: u32,
    pub secondary_container: u32,
    pub on_secondary_container: u32,
    pub tertiary: u32,
    pub on_tertiary: u32,
    pub tertiary_container: u32,
    pub on_tertiary_container: u32,
    pub background: u32,
    pub on_background: u32,
    pub surface: u32,
    pub on_surface: u32,
    pub surface_variant: u32,
    pub on_surface_variant: u32,
    pub outline: u32,
    pub outline_variant: u32,
    pub error: u32,
    pub on_error: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatugenPalette {
    pub source_color: u32,
    pub light: MatugenColorScheme,
    pub dark: MatugenColorScheme,
}

#[cfg(windows)]
fn read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_READ, REG_DWORD, RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW,
        RegOpenKeyExW,
    };
    use windows::core::HSTRING;
    unsafe {
        let mut hkey = Default::default();
        let subkey_w = HSTRING::from(subkey);
        if RegOpenKeyExW(HKEY_CURRENT_USER, &subkey_w, Some(0), KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let val_w = HSTRING::from(value_name);
        let mut data: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_DWORD;
        let res = RegGetValueW(
            hkey,
            None,
            &val_w,
            RRF_RT_REG_DWORD,
            Some(&raw mut kind),
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        res.is_ok().then_some(data)
    }
}

/// Reads system accent color (`ARGB` `0xFFRRGGBB`): DWM `AccentColor` on Windows,
/// XDG Desktop Portal / GNOME / KDE accent on Linux.
pub fn read_windows_accent_color() -> Option<u32> {
    #[cfg(windows)]
    {
        let abgr = read_hkcu_dword(r"SOFTWARE\Microsoft\Windows\DWM", "AccentColor")?;
        let r = abgr & 0xff;
        let g = (abgr >> 8) & 0xff;
        let b = (abgr >> 16) & 0xff;
        Some(0xff00_0000 | (r << 16) | (g << 8) | b)
    }
    #[cfg(target_os = "linux")]
    {
        read_linux_accent_color()
    }
    #[cfg(target_os = "macos")]
    {
        read_macos_accent_color()
    }
    #[cfg(target_os = "android")]
    {
        let v = ANDROID_ACCENT_COLOR.load(std::sync::atomic::Ordering::Relaxed);
        (v != 0).then_some(v)
    }
}

/// Reads OS dark mode preference (returns `true` for dark mode).
pub fn prefers_dark_mode() -> bool {
    #[cfg(windows)]
    {
        match read_hkcu_dword(
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "AppsUseLightTheme",
        ) {
            Some(0) => true,
            Some(_) => false,
            None => true,
        }
    }
    #[cfg(target_os = "linux")]
    {
        linux_prefers_dark_mode()
    }
    #[cfg(target_os = "macos")]
    {
        macos_prefers_dark_mode()
    }
    #[cfg(target_os = "android")]
    {
        ANDROID_DARK_MODE.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(target_os = "android")]
static ANDROID_ACCENT_COLOR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(target_os = "android")]
static ANDROID_DARK_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[cfg(target_os = "android")]
pub fn set_android_theme_hints(accent_argb: Option<u32>, dark_mode: bool) {
    ANDROID_ACCENT_COLOR.store(
        accent_argb.unwrap_or(0),
        std::sync::atomic::Ordering::Relaxed,
    );
    ANDROID_DARK_MODE.store(dark_mode, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(target_os = "macos")]
fn read_macos_default(key: &str) -> Option<String> {
    let out = std::process::Command::new("defaults")
        .args(["read", "-g", key])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(target_os = "macos")]
fn read_macos_accent_color() -> Option<u32> {
    let raw = read_macos_default("AppleAccentColor")?;
    match raw.as_str() {
        "-1" => Some(0xff8e_8e93), // Graphite
        "0" => Some(0xffe0_383e),  // Red
        "1" => Some(0xfff7_821b),  // Orange
        "2" => Some(0xffff_c726),  // Yellow
        "3" => Some(0xff62_ba46),  // Green
        "4" => Some(0xff00_7aff),  // Blue
        "5" => Some(0xffa5_50a7),  // Purple
        "6" => Some(0xfff7_4f9e),  // Pink
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn macos_prefers_dark_mode() -> bool {
    read_macos_default("AppleInterfaceStyle").is_some_and(|v| v.eq_ignore_ascii_case("Dark"))
}

#[cfg(target_os = "linux")]
fn read_gsettings(schema: &str, key: &str) -> Option<String> {
    let out = std::process::Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Some(val.trim_matches('\'').to_string())
}

#[cfg(target_os = "linux")]
fn read_linux_accent_color() -> Option<u32> {
    // 1. GNOME 47+ accent-color setting
    if let Some(name) = read_gsettings("org.gnome.desktop.interface", "accent-color") {
        let argb = match name.as_str() {
            "blue" => Some(0xff35_84e4),
            "teal" => Some(0xff21_90a4),
            "green" => Some(0xff3a_944a),
            "yellow" => Some(0xffc8_8800),
            "orange" => Some(0xffed_5b00),
            "red" => Some(0xffe6_2d42),
            "pink" => Some(0xffd5_6199),
            "purple" => Some(0xff91_41ac),
            "slate" => Some(0xff6f_8396),
            _ => None,
        };
        if argb.is_some() {
            return argb;
        }
    }
    // 2. KDE Plasma kdeglobals [General] AccentColor=R,G,B
    if let Some(cfg) = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    {
        let kde = cfg.join("kdeglobals");
        if let Ok(text) = fs::read_to_string(kde) {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("AccentColor=") {
                    let parts: Vec<u32> = rest
                        .split(',')
                        .filter_map(|p| p.trim().parse::<u32>().ok())
                        .collect();
                    if parts.len() >= 3 {
                        return Some(
                            0xff00_0000
                                | ((parts[0] & 0xff) << 16)
                                | ((parts[1] & 0xff) << 8)
                                | (parts[2] & 0xff),
                        );
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn linux_prefers_dark_mode() -> bool {
    if let Some(scheme) = read_gsettings("org.gnome.desktop.interface", "color-scheme") {
        if scheme == "prefer-dark" {
            return true;
        }
        if scheme == "prefer-light" {
            return false;
        }
    }
    if let Some(theme) = read_gsettings("org.gnome.desktop.interface", "gtk-theme")
        && theme.to_ascii_lowercase().contains("dark")
    {
        return true;
    }
    if let Ok(gtk_theme) = std::env::var("GTK_THEME")
        && gtk_theme.to_ascii_lowercase().contains("dark")
    {
        return true;
    }
    true
}

pub fn default_matugen_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg)
            .join("metrolist")
            .join("matugen.properties");
    }
    if let Ok(appdata) = std::env::var("APPDATA")
        && !appdata.trim().is_empty()
    {
        return PathBuf::from(appdata)
            .join("metrolist")
            .join("matugen.properties");
    }
    PathBuf::from("matugen.properties")
}

pub fn parse_matugen_palette(text: &str) -> Result<MatugenPalette> {
    let mut map: HashMap<String, u32> = HashMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        let Some((k, v)) = line.split_once('=').or_else(|| line.split_once(':')) else {
            continue;
        };
        let hex = v.trim().trim_start_matches('#');
        if hex.len() == 6
            && hex.bytes().all(|b| b.is_ascii_hexdigit())
            && let Ok(rgb) = u32::from_str_radix(hex, 16)
        {
            map.insert(k.trim().to_string(), 0xff00_0000 | rgb);
        }
    }

    let req = |key: &str| -> Result<u32> {
        map.get(key)
            .copied()
            .ok_or_else(|| WinError::Palette(format!("Missing Matugen color '{key}'")))
    };
    let opt = |key: &str, fallback: u32| -> u32 { map.get(key).copied().unwrap_or(fallback) };

    let parse_mode = |mode: &str| -> Result<MatugenColorScheme> {
        let primary = req(&format!("{mode}.primary"))?;
        let surface = req(&format!("{mode}.surface"))?;
        let on_surface = req(&format!("{mode}.on_surface"))?;
        Ok(MatugenColorScheme {
            primary,
            on_primary: req(&format!("{mode}.on_primary"))?,
            primary_container: req(&format!("{mode}.primary_container"))?,
            on_primary_container: req(&format!("{mode}.on_primary_container"))?,
            inverse_primary: opt(&format!("{mode}.inverse_primary"), primary),
            secondary: req(&format!("{mode}.secondary"))?,
            on_secondary: req(&format!("{mode}.on_secondary"))?,
            secondary_container: req(&format!("{mode}.secondary_container"))?,
            on_secondary_container: req(&format!("{mode}.on_secondary_container"))?,
            tertiary: req(&format!("{mode}.tertiary"))?,
            on_tertiary: req(&format!("{mode}.on_tertiary"))?,
            tertiary_container: req(&format!("{mode}.tertiary_container"))?,
            on_tertiary_container: req(&format!("{mode}.on_tertiary_container"))?,
            background: opt(&format!("{mode}.background"), surface),
            on_background: opt(&format!("{mode}.on_background"), on_surface),
            surface,
            on_surface,
            surface_variant: opt(&format!("{mode}.surface_variant"), surface),
            on_surface_variant: opt(&format!("{mode}.on_surface_variant"), on_surface),
            outline: opt(&format!("{mode}.outline"), on_surface),
            outline_variant: opt(&format!("{mode}.outline_variant"), surface),
            error: opt(&format!("{mode}.error"), 0xffb3_261e),
            on_error: opt(&format!("{mode}.on_error"), 0xffff_ffff),
        })
    };

    Ok(MatugenPalette {
        source_color: opt("source_color", opt("dark.primary", 0xff67_50a4)),
        light: parse_mode("light")?,
        dark: parse_mode("dark")?,
    })
}

/// Watches `matugen.properties` for changes and emits updated palettes over `tx`.
pub fn spawn_matugen_watcher(
    path: PathBuf,
    tx: mpsc::UnboundedSender<Option<MatugenPalette>>,
) -> Result<RecommendedWatcher> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let initial = fs::read_to_string(&path)
        .ok()
        .and_then(|txt| parse_matugen_palette(&txt).ok());
    let _ = tx.send(initial);

    let target_name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    let watched_path = path.clone();
    let mut watcher = notify::recommended_watcher(move |res: std::result::Result<Event, _>| {
        let Ok(event) = res else { return };
        let relevant = matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
        ) && event
            .paths
            .iter()
            .any(|p| p.file_name() == Some(&target_name));
        if !relevant {
            return;
        }
        if !watched_path.is_file() {
            let _ = tx.send(None);
            return;
        }
        if let Ok(text) = fs::read_to_string(&watched_path)
            && let Ok(palette) = parse_matugen_palette(&text)
        {
            let _ = tx.send(Some(palette));
        }
    })?;

    let dir: &Path = path.parent().unwrap_or_else(|| Path::new("."));
    watcher.watch(dir, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}
