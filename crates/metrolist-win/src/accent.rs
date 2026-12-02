use crate::error::{Result, WinError};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, REG_DWORD, RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW,
    RegOpenKeyExW,
};
use windows::core::HSTRING;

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

fn read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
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

/// Reads Windows DWM `AccentColor` from `HKCU\SOFTWARE\Microsoft\Windows\DWM`
/// and converts Windows `ABGR` DWORD into standard `ARGB` `0xFFRRGGBB`.
pub fn read_windows_accent_color() -> Option<u32> {
    let abgr = read_hkcu_dword(r"SOFTWARE\Microsoft\Windows\DWM", "AccentColor")?;
    let r = abgr & 0xff;
    let g = (abgr >> 8) & 0xff;
    let b = (abgr >> 16) & 0xff;
    Some(0xff00_0000 | (r << 16) | (g << 8) | b)
}

/// Reads Windows Personalize `AppsUseLightTheme` (returns `true` for dark mode).
pub fn prefers_dark_mode() -> bool {
    match read_hkcu_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    ) {
        Some(0) => true,
        Some(_) => false,
        None => true,
    }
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
