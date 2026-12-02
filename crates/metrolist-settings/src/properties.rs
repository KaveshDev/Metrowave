use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PropertiesError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Malformed unicode escape in properties file")]
    MalformedEscape,
}

/// Parses Java `.properties` content compatible with `java.util.Properties.load`.
pub fn parse_properties(input: &str) -> Result<BTreeMap<String, String>, PropertiesError> {
    let mut map = BTreeMap::new();
    let lines = logical_lines(input);

    for line in lines {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            continue;
        }
        let (raw_key, raw_val) = split_key_value(&line);
        let key = unescape_property(raw_key)?;
        let val = unescape_property(raw_val)?;
        map.insert(key, val);
    }

    Ok(map)
}

/// Serializes entries in sorted order using Java `.properties` escaping.
pub fn serialize_properties(map: &BTreeMap<String, String>, comment: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(c) = comment {
        for line in c.lines() {
            out.push('#');
            out.push_str(line);
            out.push('\n');
        }
    }
    for (k, v) in map {
        out.push_str(&escape_property(k, true));
        out.push('=');
        out.push_str(&escape_property(v, false));
        out.push('\n');
    }
    out
}

fn logical_lines(input: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut continuing = false;

    for raw_line in input.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if !continuing {
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
                continue;
            }
            current.clear();
            current.push_str(line);
        } else {
            current.push_str(line.trim_start());
        }

        let trailing_backslashes = current.chars().rev().take_while(|&c| c == '\\').count();
        if trailing_backslashes % 2 == 1 {
            current.pop();
            continuing = true;
        } else {
            continuing = false;
            result.push(std::mem::take(&mut current));
        }
    }
    if continuing {
        result.push(current);
    }
    result
}

fn split_key_value(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut escaped = false;
    let mut key_end = line.len();
    let mut val_start = line.len();

    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            i += 1;
            continue;
        }
        if b == b'=' || b == b':' || b == b' ' || b == b'\t' || b == 0x0C {
            key_end = i;
            let mut j = i;
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t' || bytes[j] == 0x0C) {
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == b'=' || bytes[j] == b':') {
                j += 1;
                while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t' || bytes[j] == 0x0C)
                {
                    j += 1;
                }
            }
            val_start = j;
            break;
        }
        i += 1;
    }

    (&line[..key_end], &line[val_start..])
}

fn unescape_property(raw: &str) -> Result<String, PropertiesError> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('f') => out.push('\u{000C}'),
            Some('u') => {
                let code = read_hex_u16(&mut chars)?;
                if (0xD800..=0xDBFF).contains(&code) {
                    if chars.next() != Some('\\') || chars.next() != Some('u') {
                        return Err(PropertiesError::MalformedEscape);
                    }
                    let low = read_hex_u16(&mut chars)?;
                    if !(0xDC00..=0xDFFF).contains(&low) {
                        return Err(PropertiesError::MalformedEscape);
                    }
                    let cp = 0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                    let ch = char::from_u32(cp).ok_or(PropertiesError::MalformedEscape)?;
                    out.push(ch);
                } else {
                    let ch = char::from_u32(code as u32).ok_or(PropertiesError::MalformedEscape)?;
                    out.push(ch);
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    Ok(out)
}

fn read_hex_u16(chars: &mut std::str::Chars<'_>) -> Result<u16, PropertiesError> {
    let mut hex = String::with_capacity(4);
    for _ in 0..4 {
        hex.push(chars.next().ok_or(PropertiesError::MalformedEscape)?);
    }
    u16::from_str_radix(&hex, 16).map_err(|_| PropertiesError::MalformedEscape)
}

fn escape_property(raw: &str, escape_space: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    for (idx, c) in raw.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{000C}' => out.push_str("\\f"),
            '=' | ':' | '#' | '!' => {
                out.push('\\');
                out.push(c);
            }
            ' ' if escape_space || idx == 0 => out.push_str("\\ "),
            c if (c as u32) < 0x20 || (c as u32) > 0x7E => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
            _ => out.push(c),
        }
    }
    out
}

pub fn pending_path(file: &Path) -> PathBuf {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    file.with_file_name(format!(".{name}.pending"))
}

pub fn load_properties_with_pending(
    file: &Path,
) -> Result<BTreeMap<String, String>, PropertiesError> {
    let pending = pending_path(file);
    if pending.exists() {
        match fs::read_to_string(&pending).and_then(|s| parse_properties(&s).map_err(io_from_prop))
        {
            Ok(map) => return Ok(map),
            Err(_) => {
                let _ = preserve_corrupt_file(&pending);
            }
        }
    }
    if !file.exists() {
        return Ok(BTreeMap::new());
    }
    match fs::read_to_string(file) {
        Ok(content) => match parse_properties(&content) {
            Ok(map) => Ok(map),
            Err(e) => {
                let _ = preserve_corrupt_file(file);
                Err(e)
            }
        },
        Err(e) => Err(PropertiesError::Io(e)),
    }
}

fn io_from_prop(err: PropertiesError) -> std::io::Error {
    match err {
        PropertiesError::Io(e) => e,
        PropertiesError::MalformedEscape => {
            std::io::Error::new(std::io::ErrorKind::InvalidData, err)
        }
    }
}

/// Writes bytes via temp file + sync + pending staging matching `PlatformSettings.desktop.kt`.
pub fn atomic_write_bytes(
    file: &Path,
    bytes: &[u8],
    use_pending_stage: bool,
) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("settings");
    let tmp = file.with_file_name(format!(".{name}.{stamp}.tmp"));

    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }

    if use_pending_stage {
        let pending = pending_path(file);
        fs::rename(&tmp, &pending)?;
        match fs::rename(&pending, file) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                // Leave the staged `.pending` snapshot intact so the next startup recovers it.
                tracing::warn!("Deferred settings file replacement due to permission error: {err}");
            }
            Err(err) => return Err(err),
        }
    } else {
        fs::rename(&tmp, file)?;
        let pending = pending_path(file);
        if pending.exists() {
            let _ = fs::remove_file(pending);
        }
    }
    Ok(())
}

pub fn preserve_corrupt_file(file: &Path) -> std::io::Result<PathBuf> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("corrupt");
    let backup = file.with_file_name(format!("{name}.corrupt-{stamp}.bak"));
    fs::rename(file, &backup)?;
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_java_properties_escaping() {
        let mut map = BTreeMap::new();
        map.insert("themeMode".into(), "2".into());
        map.insert(
            "equalizerCurrentProfileJson".into(),
            "{\"name\":\"Rock = Pop: 100%\"}".into(),
        );
        map.insert("unicodeKey".into(), "日本語🎵".into());
        map.insert("multiline".into(), "line1\nline2\\end".into());

        let text = serialize_properties(&map, Some("Metrolist desktop settings"));
        let parsed = parse_properties(&text).unwrap();
        assert_eq!(parsed, map);
    }

    #[test]
    fn parses_legacy_java_continuation_and_colon() {
        let raw = "# header\nkey1 : value1\nkey2=hello \\\n   world\n";
        let parsed = parse_properties(raw).unwrap();
        assert_eq!(parsed.get("key1").unwrap(), "value1");
        assert_eq!(parsed.get("key2").unwrap(), "hello world");
    }
}
