use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use quick_xml::Reader;
use quick_xml::events::Event;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum I18nError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("XML parse error: {0}")]
    Xml(#[from] quick_xml::Error),
}

#[derive(Debug, Clone, Default)]
pub struct StringCatalog {
    strings: HashMap<String, String>,
    plurals: HashMap<String, BTreeMap<String, String>>,
}

impl StringCatalog {
    pub fn parse_xml(xml: &str) -> Result<Self, I18nError> {
        let mut reader = Reader::from_str(xml);
        reader.config_mut().trim_text(false);

        let mut catalog = Self::default();
        let mut current_string_key: Option<String> = None;
        let mut current_plural_key: Option<String> = None;
        let mut current_plural_qty: Option<String> = None;
        let mut text_buf = String::new();

        loop {
            match reader.read_event()? {
                Event::Start(e) => match e.name().as_ref() {
                    "string" => {
                        current_string_key = attr_value(&e, "name");
                        text_buf.clear();
                    }
                    "plurals" => {
                        current_plural_key = attr_value(&e, "name");
                    }
                    "item" if current_plural_key.is_some() => {
                        current_plural_qty = attr_value(&e, "quantity");
                        text_buf.clear();
                    }
                    _ => {}
                },
                Event::Text(t) => {
                    if current_string_key.is_some() || current_plural_qty.is_some() {
                        text_buf.push_str(&t);
                    }
                }
                Event::GeneralRef(g) => {
                    if current_string_key.is_some() || current_plural_qty.is_some() {
                        match &*g {
                            "amp" => text_buf.push('&'),
                            "lt" => text_buf.push('<'),
                            "gt" => text_buf.push('>'),
                            "apos" => text_buf.push('\''),
                            "quot" => text_buf.push('"'),
                            raw => {
                                if let Some(ch) = raw
                                    .strip_prefix("#x")
                                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                                    .or_else(|| raw.strip_prefix('#').and_then(|d| d.parse().ok()))
                                    .and_then(char::from_u32)
                                {
                                    text_buf.push(ch);
                                }
                            }
                        }
                    }
                }
                Event::End(e) => match e.name().as_ref() {
                    "string" => {
                        if let Some(key) = current_string_key.take() {
                            catalog.strings.insert(key, unescape_android_xml(&text_buf));
                        }
                        text_buf.clear();
                    }
                    "item" => {
                        if let (Some(plural_key), Some(qty)) =
                            (current_plural_key.as_ref(), current_plural_qty.take())
                        {
                            catalog
                                .plurals
                                .entry(plural_key.clone())
                                .or_default()
                                .insert(qty, unescape_android_xml(&text_buf));
                        }
                        text_buf.clear();
                    }
                    "plurals" => {
                        current_plural_key = None;
                    }
                    _ => {}
                },
                Event::Eof => break,
                _ => {}
            }
        }

        Ok(catalog)
    }

    pub fn is_empty(&self) -> bool {
        self.strings.is_empty() && self.plurals.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.strings.get(key).map(String::as_str)
    }

    pub fn get_plural(&self, key: &str, count: i64) -> Option<&str> {
        let forms = self.plurals.get(key)?;
        let qty = if count == 0 && forms.contains_key("zero") {
            "zero"
        } else if count == 1 && forms.contains_key("one") {
            "one"
        } else if count == 2 && forms.contains_key("two") {
            "two"
        } else if (3..=10).contains(&(count % 100)) && forms.contains_key("few") {
            "few"
        } else if (11..=99).contains(&(count % 100)) && forms.contains_key("many") {
            "many"
        } else {
            "other"
        };
        forms
            .get(qty)
            .or_else(|| forms.get("other"))
            .map(String::as_str)
    }
}

#[derive(Debug, Clone)]
pub struct Localizer {
    base: StringCatalog,
    locales: BTreeMap<String, StringCatalog>,
    active_tag: String,
}

impl Localizer {
    /// Loads bundled catalogs from `composeResources` without hardcoding supported language lists.
    pub fn load_from_resources_dir(resources_dir: &Path, configured_language: &str) -> Self {
        let mut locales = BTreeMap::new();
        let base_path = resources_dir.join("values/strings.xml");
        let base = fs::read_to_string(&base_path)
            .ok()
            .and_then(|s| StringCatalog::parse_xml(&s).ok())
            .unwrap_or_default();

        if let Ok(entries) = fs::read_dir(resources_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let Some(dir_name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if !dir_name.starts_with("values-") || dir_name == "values-xml" {
                    continue;
                }
                let Some(tag) = qualifier_to_bcp47(dir_name.trim_start_matches("values-")) else {
                    continue;
                };
                let xml_path = path.join("strings.xml");
                if let Ok(xml) = fs::read_to_string(&xml_path)
                    && let Ok(cat) = StringCatalog::parse_xml(&xml)
                    && !cat.is_empty()
                {
                    locales.insert(tag, cat);
                }
            }
        }

        let active_tag = resolve_language_tag(configured_language, &locales);
        Self {
            base,
            locales,
            active_tag,
        }
    }

    pub fn discover_default() -> Self {
        let dir = discover_resources_dir();
        let system = current_system_locale_tag();
        match dir {
            Some(path) => Self::load_from_resources_dir(&path, &system),
            None => Self {
                base: StringCatalog::default(),
                locales: BTreeMap::new(),
                active_tag: system,
            },
        }
    }

    pub fn set_configured_language(&mut self, configured: &str) {
        self.active_tag = resolve_language_tag(configured, &self.locales);
    }

    pub fn active_language_tag(&self) -> &str {
        &self.active_tag
    }

    /// Lists bundled BCP-47 language tags discovered from `values-*` directories.
    pub fn bundled_language_tags(&self) -> Vec<String> {
        self.locales.keys().cloned().collect()
    }

    pub fn str(&self, key: &str) -> String {
        self.lookup_str(key).unwrap_or(key).to_string()
    }

    pub fn format(&self, key: &str, args: &[&str]) -> String {
        let template = self.lookup_str(key).unwrap_or(key);
        format_android_placeholders(template, args)
    }

    pub fn plural(&self, key: &str, count: i64) -> String {
        let template = self.lookup_plural(key, count).unwrap_or(key);
        format_android_placeholders(template, &[&count.to_string()])
    }

    fn lookup_str(&self, key: &str) -> Option<&str> {
        for candidate in tag_fallback_chain(&self.active_tag) {
            if let Some(val) = self.locales.get(&candidate).and_then(|c| c.get(key)) {
                return Some(val);
            }
        }
        self.base.get(key)
    }

    fn lookup_plural(&self, key: &str, count: i64) -> Option<&str> {
        for candidate in tag_fallback_chain(&self.active_tag) {
            if let Some(val) = self
                .locales
                .get(&candidate)
                .and_then(|c| c.get_plural(key, count))
            {
                return Some(val);
            }
        }
        self.base.get_plural(key, count)
    }
}

pub fn current_system_locale_tag() -> String {
    sys_locale::get_locale().unwrap_or_else(|| "und".to_string())
}

pub fn resolve_language_tag(configured: &str, locales: &BTreeMap<String, StringCatalog>) -> String {
    let raw = if configured.trim().is_empty() || configured.eq_ignore_ascii_case("SYSTEM") {
        current_system_locale_tag()
    } else {
        canonicalize_tag(configured)
    };
    for candidate in tag_fallback_chain(&raw) {
        if locales.contains_key(&candidate) {
            return candidate;
        }
    }
    raw
}

fn tag_fallback_chain(tag: &str) -> Vec<String> {
    let norm = canonicalize_tag(tag);
    let mut chain = Vec::new();
    if !norm.is_empty() {
        chain.push(norm.clone());
        if let Some((lang, _)) = norm.split_once('-') {
            chain.push(lang.to_string());
        }
    }
    chain
}

fn qualifier_to_bcp47(qualifier: &str) -> Option<String> {
    if qualifier.is_empty() {
        return None;
    }
    let tag = if let Some(rest) = qualifier.strip_prefix("b+") {
        rest.replace('+', "-")
    } else if let Some((lang, region)) = qualifier.split_once("-r") {
        let mapped_lang = match lang {
            "in" => "id",
            "iw" => "he",
            other => other,
        };
        format!("{mapped_lang}-{region}")
    } else {
        match qualifier {
            "in" => "id".to_string(),
            "iw" => "he".to_string(),
            other => other.to_string(),
        }
    };
    Some(canonicalize_tag(&tag))
}

fn canonicalize_tag(tag: &str) -> String {
    let parts: Vec<&str> = tag
        .trim()
        .split(['-', '_'])
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (idx, part) in parts.iter().enumerate() {
        if idx > 0 {
            out.push('-');
        }
        if idx == 0 {
            out.push_str(&part.to_ascii_lowercase());
        } else if part.len() == 4 {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                out.push(first.to_ascii_uppercase());
                out.push_str(&chars.as_str().to_ascii_lowercase());
            }
        } else if part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            out.push_str(&part.to_ascii_uppercase());
        } else {
            out.push_str(part);
        }
    }
    out
}

fn attr_value(e: &quick_xml::events::BytesStart<'_>, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok())
        .map(|s| s.into_owned())
}

fn unescape_android_xml(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    let mut out = String::with_capacity(stripped.len());
    let mut chars = stripped.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\'') => out.push('\''),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => {}
        }
    }
    out
}

fn format_android_placeholders(template: &str, args: &[&str]) -> String {
    let mut result = template.to_string();
    for (idx, arg) in args.iter().enumerate() {
        let pos = idx + 1;
        result = result.replace(&format!("%{pos}$s"), arg);
        result = result.replace(&format!("%{pos}$d"), arg);
    }
    for arg in args {
        if let Some(idx) = result.find("%s").or_else(|| result.find("%d")) {
            result.replace_range(idx..idx + 2, arg);
        }
    }
    result
}

fn discover_resources_dir() -> Option<PathBuf> {
    if let Ok(env_dir) = std::env::var("METROLIST_I18N_DIR") {
        let p = PathBuf::from(env_dir);
        if p.join("values/strings.xml").is_file() {
            return Some(p);
        }
    }
    let rel = Path::new("metrolist-ref/shared/src/commonMain/composeResources");
    if rel.join("values/strings.xml").is_file() {
        return Some(rel.to_path_buf());
    }
    let manifest_rel = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../metrolist-ref/shared/src/commonMain/composeResources");
    if manifest_rel.join("values/strings.xml").is_file() {
        return Some(manifest_rel);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_real_metrolist_string_resources() {
        let loc = Localizer::discover_default();
        assert!(!loc.bundled_language_tags().is_empty());
        assert_eq!(loc.str("app_name"), "Metrolist");
        assert_eq!(loc.plural("n_selected", 1), "1 selected");
        assert_eq!(loc.plural("n_selected", 4), "4 selected");
    }
}
