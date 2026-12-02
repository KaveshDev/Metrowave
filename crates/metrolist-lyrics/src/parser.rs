use std::collections::{BTreeMap, HashMap};

use quick_xml::Reader;
use quick_xml::events::Event;
use regex::Regex;

use crate::error::{LyricsError, Result};
use crate::models::{
    AgentInfo, AgentType, LyricsEntry, LyricsTimingKind, MlxColors, MlxDocument, MlxMeta, MlxSong,
    MlxSongPart, WordTimestamp,
};

const MAX_DOCUMENT_CHARS: usize = 8 * 1024 * 1024;
const MAX_TTML_NODES: usize = 50_000;

pub fn format_mlx_time(ms: i64) -> String {
    let clamped = ms.max(0);
    let mins = clamped / 60_000;
    let secs = (clamped % 60_000) / 1_000;
    let millis = clamped % 1_000;
    format!("{mins:02}:{secs:02}.{millis:03}")
}

pub fn parse_time_str_ms(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if let Some((min_str, rest)) = trimmed.split_once(':') {
        let (sec_str, frac_str) = rest
            .split_once('.')
            .or_else(|| rest.split_once(':'))
            .unwrap_or((rest, "0"));
        let mins: i64 = min_str.parse().ok()?;
        let secs: i64 = sec_str.parse().ok()?;
        let ms = match frac_str.len() {
            0 => 0,
            1 => frac_str.parse::<i64>().ok()? * 100,
            2 => frac_str.parse::<i64>().ok()? * 10,
            _ => frac_str[..3].parse::<i64>().ok()?,
        };
        return Some(mins * 60_000 + secs * 1_000 + ms);
    }
    // Plain seconds like TTML `"10.000"` or `"125.5s"`.
    let clean = trimmed.trim_end_matches('s');
    let secs: f64 = clean.parse().ok()?;
    Some((secs * 1000.0).round() as i64)
}

pub fn lrc_offset_ms(text: &str) -> i64 {
    let re = Regex::new(r"(?im)^[ \t]*\[offset:[ \t]*([+-]?\d+)[ \t]*\][ \t]*\r?$").unwrap();
    re.find_iter(text)
        .filter_map(|m| {
            re.captures(m.as_str())?
                .get(1)?
                .as_str()
                .parse::<i64>()
                .ok()
        })
        .last()
        .unwrap_or(0)
}

pub struct MlxWordInput {
    pub text: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub has_trailing_space: bool,
}

#[derive(Default)]
pub struct MlxBuilder {
    meta_lines: Vec<String>,
    song_lines: Vec<String>,
    agent_lines: Vec<String>,
    lyric_lines: Vec<String>,
    roman_lines: Vec<String>,
    translated_lines: Vec<String>,
}

impl MlxBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn meta(
        mut self,
        source: &str,
        ignore_retiming: bool,
        source_id: Option<&str>,
        curator: Option<&str>,
        curator_id: Option<&str>,
    ) -> Self {
        self.meta_lines.clear();
        self.meta_lines.push("mlx_version=1.0".into());
        self.meta_lines.push(format!("lyric_source={source}"));
        self.meta_lines
            .push(format!("ignore_retiming={ignore_retiming}"));
        if let Some(id) = source_id {
            self.meta_lines.push(format!("source_id={id}"));
        }
        if let Some(c) = curator {
            self.meta_lines.push(format!("lyrics_curator={c}"));
        }
        if let Some(cid) = curator_id {
            self.meta_lines.push(format!("lyrics_curator_id={cid}"));
        }
        self
    }

    pub fn song(
        mut self,
        title: Option<&str>,
        artist: Option<&str>,
        youtube_id: Option<&str>,
        songwriters: &[&str],
    ) -> Self {
        self.song_lines.clear();
        if let Some(t) = title {
            self.song_lines.push(format!("title={t}"));
        }
        if let Some(a) = artist {
            self.song_lines.push(format!("artist={a}"));
        }
        if let Some(y) = youtube_id {
            self.song_lines.push(format!("youtube_id={y}"));
        }
        if !songwriters.is_empty() {
            self.song_lines
                .push(format!("songwriters={}", songwriters.join(", ")));
        }
        self
    }

    pub fn agent(mut self, id: &str, kind: AgentType) -> Self {
        self.agent_lines.push(format!("{id}={}", kind.as_lower()));
        self
    }

    pub fn song_part(mut self, name: &str, start_ms: Option<i64>, end_ms: Option<i64>) -> Self {
        let header = match (start_ms, end_ms) {
            (Some(s), Some(e)) => {
                format!("[part:{}~{}]{name}", format_mlx_time(s), format_mlx_time(e))
            }
            (Some(s), None) => format!("[part:{}]{name}", format_mlx_time(s)),
            _ => format!("[part]{name}"),
        };
        self.lyric_lines.push(header);
        self
    }

    pub fn line(
        mut self,
        start_ms: i64,
        end_ms: Option<i64>,
        agent_id: Option<&str>,
        text: &str,
    ) -> Self {
        let ts = match end_ms {
            Some(e) => format!("{}~{}", format_mlx_time(start_ms), format_mlx_time(e)),
            None => format_mlx_time(start_ms),
        };
        let hdr = match agent_id {
            Some(a) => format!("[{ts}|{a}]"),
            None => format!("[{ts}]"),
        };
        self.lyric_lines.push(format!("{hdr}{text}"));
        self
    }

    pub fn word_line(
        mut self,
        start_ms: i64,
        end_ms: Option<i64>,
        agent_id: Option<&str>,
        words: &[MlxWordInput],
    ) -> Self {
        let ts = match end_ms {
            Some(e) => format!("{}~{}", format_mlx_time(start_ms), format_mlx_time(e)),
            None => format_mlx_time(start_ms),
        };
        let hdr = match agent_id {
            Some(a) => format!("[{ts}|{a}]"),
            None => format!("[{ts}]"),
        };
        let mut body = String::new();
        let mut last_emitted_ms: Option<i64> = None;
        for w in words {
            if last_emitted_ms != Some(w.start_ms) {
                body.push_str(&format!("<{}>", format_mlx_time(w.start_ms)));
            }
            body.push_str(&w.text);
            if w.has_trailing_space {
                body.push(' ');
            }
            body.push_str(&format!("<{}>", format_mlx_time(w.end_ms)));
            last_emitted_ms = Some(w.end_ms);
        }
        self.lyric_lines.push(format!("{hdr}{body}"));
        self
    }

    pub fn unsynced_line(mut self, text: &str) -> Self {
        self.lyric_lines.push(text.to_string());
        self
    }

    pub fn build(self) -> String {
        let mut out = String::new();
        if !self.meta_lines.is_empty() {
            out.push_str("[meta]\n");
            for l in self.meta_lines {
                out.push_str(&l);
                out.push('\n');
            }
            out.push('\n');
        }
        if !self.song_lines.is_empty() {
            out.push_str("[song]\n");
            for l in self.song_lines {
                out.push_str(&l);
                out.push('\n');
            }
            out.push('\n');
        }
        if !self.agent_lines.is_empty() {
            out.push_str("[agents]\n");
            for l in self.agent_lines {
                out.push_str(&l);
                out.push('\n');
            }
            out.push('\n');
        }
        if !self.lyric_lines.is_empty() {
            out.push_str("[lyrics]\n");
            for l in self.lyric_lines {
                out.push_str(&l);
                out.push('\n');
            }
        }
        if !self.roman_lines.is_empty() {
            out.push_str("\n[romanlyrics]\n");
            for l in self.roman_lines {
                out.push_str(&l);
                out.push('\n');
            }
        }
        if !self.translated_lines.is_empty() {
            out.push_str("\n[translatedlyrics]\n");
            for l in self.translated_lines {
                out.push_str(&l);
                out.push('\n');
            }
        }
        out.trim().to_string()
    }
}

pub struct MlxParser;

impl MlxParser {
    pub fn is_mlx_format(text: &str) -> bool {
        if text.len() > MAX_DOCUMENT_CHARS {
            return false;
        }
        let trimmed = text.trim_start();
        let has_hdr = trimmed.starts_with('{')
            || trimmed.starts_with("[meta]")
            || text
                .lines()
                .any(|l| l.trim().eq_ignore_ascii_case("[lyrics]"));
        has_hdr && !Self::parse(text).lines.is_empty()
    }

    pub fn parse(text: &str) -> MlxDocument {
        Self::parse_inner(text, true)
    }

    pub fn parse_without_lrc_offset(text: &str) -> MlxDocument {
        Self::parse_inner(text, false)
    }

    fn parse_inner(text: &str, apply_offset: bool) -> MlxDocument {
        if text.len() > MAX_DOCUMENT_CHARS || text.trim().is_empty() {
            return MlxDocument::default();
        }
        let trimmed = text.trim_start();
        if trimmed.starts_with('{')
            && let Ok(doc) = serde_json::from_str::<MlxDocument>(trimmed)
        {
            return doc;
        }

        let cleaned = text.replace("&#x27;", "'");
        let section_re = Regex::new(r"^\[([a-zA-Z_]+)\]$").unwrap();
        let mut sections: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut current = "lyrics".to_string();
        sections.insert(current.clone(), Vec::new());

        for line in cleaned.lines() {
            let t = line.trim();
            if let Some(cap) = section_re.captures(t) {
                let sec = cap[1].to_ascii_lowercase();
                if matches!(
                    sec.as_str(),
                    "meta"
                        | "song"
                        | "agents"
                        | "agentcolors"
                        | "lyrics"
                        | "romanlyrics"
                        | "roman_lyrics"
                        | "translatedlyrics"
                        | "translated_lyrics"
                        | "colors"
                        | "songparts"
                        | "song_parts"
                ) {
                    current = sec;
                    sections.entry(current.clone()).or_default();
                    continue;
                }
            }
            sections
                .entry(current.clone())
                .or_default()
                .push(line.to_string());
        }

        let meta_kv = parse_kv(sections.get("meta").map(Vec::as_slice).unwrap_or(&[]));
        let song_kv = parse_kv(sections.get("song").map(Vec::as_slice).unwrap_or(&[]));
        let agents_kv = parse_kv(sections.get("agents").map(Vec::as_slice).unwrap_or(&[]));
        let agent_colors = parse_kv(
            sections
                .get("agentcolors")
                .map(Vec::as_slice)
                .unwrap_or(&[]),
        );

        let agents: Vec<AgentInfo> = agents_kv
            .iter()
            .map(|(id, kind)| AgentInfo {
                id: id.clone(),
                r#type: AgentType::from_str_name(kind),
                name: None,
                color: agent_colors.get(id).cloned(),
            })
            .collect();

        let meta = MlxMeta {
            version: meta_kv
                .get("mlx_version")
                .cloned()
                .unwrap_or_else(|| "1.0".into()),
            lyric_source: meta_kv.get("lyric_source").cloned(),
            last_fetched: meta_kv.get("last_fetched").cloned(),
            ignore_retiming: meta_kv.get("ignore_retiming").is_some_and(|v| v == "true"),
            provider: meta_kv.get("provider").cloned(),
            subprovider: meta_kv.get("subprovider").cloned(),
            source_format: meta_kv.get("source_format").cloned(),
            sync_type: meta_kv.get("sync_type").cloned(),
            source_id: meta_kv.get("source_id").cloned(),
            curator: meta_kv.get("curator").cloned(),
            lyrics_curator: meta_kv.get("lyrics_curator").cloned(),
            lyrics_curator_id: meta_kv.get("lyrics_curator_id").cloned(),
            copyright: meta_kv.get("copyright").cloned(),
        };

        let song = MlxSong {
            title: song_kv.get("title").cloned(),
            artist: song_kv.get("artist").cloned(),
            youtube_id: song_kv.get("youtube_id").cloned(),
            songwriters: song_kv
                .get("songwriters")
                .map(|s| {
                    s.split(',')
                        .map(|w| w.trim().to_string())
                        .filter(|w| !w.is_empty())
                        .collect()
                })
                .unwrap_or_default(),
            album: song_kv.get("album").cloned(),
            duration_ms: song_kv.get("duration_ms").and_then(|s| s.parse().ok()),
            isrc: song_kv.get("isrc").cloned(),
            platform_id: song_kv.get("platform_id").cloned(),
            language: song_kv.get("language").cloned(),
            romanization_language: song_kv.get("romanization_language").cloned(),
            translation_language: song_kv.get("translation_language").cloned(),
        };

        let colors_kv = parse_kv(sections.get("colors").map(Vec::as_slice).unwrap_or(&[]));
        let colors = (!colors_kv.is_empty()).then(|| MlxColors {
            background: colors_kv.get("background").cloned(),
            text: colors_kv.get("text").cloned(),
            highlight: colors_kv.get("highlight").cloned(),
        });

        let mut song_parts = Vec::new();
        let mut lines = parse_lyrics_section(
            sections.get("lyrics").map(Vec::as_slice).unwrap_or(&[]),
            &mut song_parts,
        );

        let offset = if apply_offset { lrc_offset_ms(text) } else { 0 };
        if offset != 0 {
            for l in &mut lines {
                l.time = (l.time + offset).max(0);
                if let Some(ref mut e) = l.end_time {
                    *e = (*e + offset).max(0);
                }
                if let Some(ref mut ws) = l.words {
                    for w in ws {
                        w.start_time = (w.start_time + offset as f64 / 1000.0).max(0.0);
                        w.end_time = (w.end_time + offset as f64 / 1000.0).max(0.0);
                    }
                }
            }
            for p in &mut song_parts {
                p.start_ms = (p.start_ms + offset).max(0);
                if let Some(ref mut e) = p.end_ms {
                    *e = (*e + offset).max(0);
                }
            }
        }

        let is_synced = lines.iter().any(|l| l.time > 0 || l.end_time.is_some());
        let has_word_sync = lines
            .iter()
            .any(|l| l.words.as_ref().is_some_and(|w| !w.is_empty()));

        MlxDocument {
            meta,
            song,
            agents,
            lines,
            colors,
            song_parts,
            is_synced,
            has_word_sync,
        }
    }
}

fn parse_kv(lines: &[String]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                map.insert(key.to_string(), v.trim().to_string());
            }
        }
    }
    map
}

fn parse_lyrics_section(
    raw_lines: &[String],
    song_parts: &mut Vec<MlxSongPart>,
) -> Vec<LyricsEntry> {
    let line_hdr_re = Regex::new(
        r"^\[(\d+:\d{2}(?:[.:]\d{1,3})?)(?:~(\d+:\d{2}(?:[.:]\d{1,3})?))?(?:\|([^\]|]+))?\](.*)$",
    )
    .unwrap();
    let multi_ts_re = Regex::new(r"^((?:\[\d+:\d{2}(?:[.:]\d{1,3})?\])+)(.*)$").unwrap();
    let single_ts_re = Regex::new(r"\[(\d+:\d{2}(?:[.:]\d{1,3})?)\]").unwrap();
    let part_re = Regex::new(
        r"(?i)^\[(?:part|songpart):?(?:(\d+:\d{2}[.:]\d{2,3})(?:~(\d+:\d{2}[.:]\d{2,3}))?)?\]\s*(.*)$",
    )
    .unwrap();
    let lrc_meta_re = Regex::new(r"(?i)^\[(?:ar|al|ti|au|by|re|ve|length|offset):.*\]$").unwrap();
    let word_ts_re = Regex::new(r"<(\d+:\d{2}(?:[.:]\d{1,3})?)>").unwrap();
    let inline_bg_re = Regex::new(r"\s*\[bg:(.*)\]$").unwrap();

    let mut entries = Vec::new();
    let mut active_part: Option<String> = None;

    for raw in raw_lines {
        let line = raw.trim();
        if line.is_empty() || lrc_meta_re.is_match(line) {
            continue;
        }
        if let Some(cap) = part_re.captures(line) {
            let name = cap[3].trim().to_string();
            let start_ms = cap
                .get(1)
                .and_then(|m| parse_time_str_ms(m.as_str()))
                .unwrap_or(0);
            let end_ms = cap.get(2).and_then(|m| parse_time_str_ms(m.as_str()));
            if !name.is_empty() {
                song_parts.push(MlxSongPart {
                    name: name.clone(),
                    start_ms,
                    end_ms,
                });
                active_part = Some(name);
            }
            continue;
        }

        if let Some(cap) = line_hdr_re.captures(line) {
            let start_ms = parse_time_str_ms(&cap[1]).unwrap_or(0);
            let end_ms = cap.get(2).and_then(|m| parse_time_str_ms(m.as_str()));
            let agent = cap.get(3).map(|m| m.as_str().to_string());
            let mut body = cap[4].trim().to_string();
            let bg_text = if let Some(bcap) = inline_bg_re.captures(&body) {
                let bg = bcap[1].trim().to_string();
                let start_pos = bcap.get(0).unwrap().start();
                body.truncate(start_pos);
                Some(bg)
            } else {
                None
            };

            let (plain_text, words) = parse_inline_words(&body, &word_ts_re, end_ms);
            entries.push(LyricsEntry {
                time: start_ms,
                text: plain_text,
                words,
                agent,
                end_time: end_ms,
                is_background: false,
                translated_text: None,
                romanized_text: None,
                romanized_words: None,
                song_part: active_part.clone(),
                background_text: bg_text,
                background_translated_text: None,
                translation_language: None,
                translation_mode: "Literal".into(),
            });
            continue;
        }

        if let Some(cap) = multi_ts_re.captures(line) {
            let text_part = cap[2].trim().to_string();
            let (plain_text, words) = parse_inline_words(&text_part, &word_ts_re, None);
            for tcap in single_ts_re.captures_iter(&cap[1]) {
                let ms = parse_time_str_ms(&tcap[1]).unwrap_or(0);
                entries.push(LyricsEntry {
                    time: ms,
                    text: plain_text.clone(),
                    words: words.clone(),
                    agent: None,
                    end_time: None,
                    is_background: false,
                    translated_text: None,
                    romanized_text: None,
                    romanized_words: None,
                    song_part: active_part.clone(),
                    background_text: None,
                    background_translated_text: None,
                    translation_language: None,
                    translation_mode: "Literal".into(),
                });
            }
            continue;
        }

        entries.push(LyricsEntry {
            time: 0,
            text: line.to_string(),
            words: None,
            agent: None,
            end_time: None,
            is_background: false,
            translated_text: None,
            romanized_text: None,
            romanized_words: None,
            song_part: active_part.clone(),
            background_text: None,
            background_translated_text: None,
            translation_language: None,
            translation_mode: "Literal".into(),
        });
    }

    entries.sort_by_key(|e| e.time);
    entries
}

fn parse_inline_words(
    body: &str,
    word_ts_re: &Regex,
    line_end_ms: Option<i64>,
) -> (String, Option<Vec<WordTimestamp>>) {
    let matches: Vec<_> = word_ts_re.captures_iter(body).collect();
    if matches.is_empty() {
        return (body.trim().to_string(), None);
    }
    let mut words = Vec::new();
    let mut assembled = String::new();
    for i in 0..matches.len() {
        let m = matches[i].get(0).unwrap();
        let start_ms = parse_time_str_ms(&matches[i][1]).unwrap_or(0);
        let text_start = m.end();
        let text_end = matches
            .get(i + 1)
            .map(|nm| nm.get(0).unwrap().start())
            .unwrap_or(body.len());
        let raw_seg = &body[text_start..text_end];
        if raw_seg.is_empty() {
            continue;
        }
        let trailing_space = raw_seg.ends_with(' ');
        let word_text = raw_seg.trim_end().to_string();
        if word_text.is_empty() {
            continue;
        }
        let end_ms = matches
            .get(i + 1)
            .and_then(|nm| parse_time_str_ms(&nm[1]))
            .or(line_end_ms)
            .unwrap_or(start_ms + 300);

        assembled.push_str(&word_text);
        if trailing_space {
            assembled.push(' ');
        }
        words.push(WordTimestamp {
            text: word_text,
            start_time: start_ms as f64 / 1000.0,
            end_time: end_ms as f64 / 1000.0,
            has_trailing_space: trailing_space,
            is_background: false,
            is_line_timed: false,
        });
    }
    (
        assembled.trim().to_string(),
        (!words.is_empty()).then_some(words),
    )
}

pub fn lrc_to_mlx(lrc: &str, title: Option<&str>, artist: Option<&str>, source: &str) -> String {
    let offset = lrc_offset_ms(lrc);
    let mut b = MlxBuilder::new()
        .meta(source, false, None, None, None)
        .song(title, artist, None, &[]);
    let mut doc = MlxParser::parse_without_lrc_offset(lrc);
    if offset != 0 {
        for l in &mut doc.lines {
            l.time = (l.time + offset).max(0);
        }
    }
    for entry in doc.lines {
        b = b.line(
            entry.time,
            entry.end_time,
            entry.agent.as_deref(),
            &entry.text,
        );
    }
    b.build()
}

/// Converts Apple/BetterLyrics/Unison TTML XML safely into MLX format, rejecting `DOCTYPE`/`ENTITY`.
#[allow(clippy::too_many_arguments)]
pub fn parse_ttml_to_mlx(
    ttml: &str,
    title: Option<&str>,
    artist: Option<&str>,
    source: &str,
    ignore_retiming: bool,
    source_id: Option<&str>,
    curator: Option<&str>,
    curator_id: Option<&str>,
) -> Result<String> {
    let low = ttml.to_ascii_lowercase();
    if low.contains("<!doctype") || low.contains("<!entity") {
        return Err(LyricsError::Invalid(
            "DOCTYPE and ENTITY declarations are not allowed in TTML".into(),
        ));
    }

    let mut reader = Reader::from_str(ttml);
    reader.config_mut().trim_text(false);

    let mut nodes = 0usize;
    let mut songwriters = Vec::new();
    let mut in_songwriter = false;
    let mut current_songwriter = String::new();
    let mut agents: Vec<(String, AgentType)> = Vec::new();

    #[derive(Default)]
    struct LineAcc {
        begin_ms: i64,
        end_ms: Option<i64>,
        agent: Option<String>,
        words: Vec<MlxWordInput>,
        plain: String,
    }

    #[derive(Default)]
    struct SpanAcc {
        begin_ms: Option<i64>,
        end_ms: Option<i64>,
        text: String,
    }

    let mut pending_part: Option<(String, Option<i64>, Option<i64>)> = None;
    let mut current_line: Option<LineAcc> = None;
    let mut current_span: Option<SpanAcc> = None;

    let mut builder =
        MlxBuilder::new().meta(source, ignore_retiming, source_id, curator, curator_id);
    let mut built_lines = Vec::new();

    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                nodes += 1;
                if nodes > MAX_TTML_NODES {
                    return Err(LyricsError::Invalid("TTML XML node limit exceeded".into()));
                }
                let qname = e.name();
                let local = local_tag(qname.as_ref());
                match local {
                    "songwriter" => {
                        in_songwriter = true;
                        current_songwriter.clear();
                    }
                    "agent" => {
                        let id = attr_str(&e, "id")
                            .or_else(|| attr_str(&e, "xml:id"))
                            .unwrap_or_else(|| "v1".into());
                        let kind = attr_str(&e, "type")
                            .map(|t| AgentType::from_str_name(&t))
                            .unwrap_or(AgentType::Person);
                        agents.push((id, kind));
                    }
                    "div" => {
                        let part =
                            attr_str(&e, "songPart").or_else(|| attr_str(&e, "itunes:songPart"));
                        let start_ms = attr_str(&e, "begin").and_then(|s| parse_time_str_ms(&s));
                        let end_ms = attr_str(&e, "end").and_then(|s| parse_time_str_ms(&s));
                        if let Some(name) = part {
                            pending_part = Some((name, start_ms, end_ms));
                        }
                    }
                    "p" => {
                        let begin_ms = attr_str(&e, "begin")
                            .and_then(|s| parse_time_str_ms(&s))
                            .unwrap_or(0);
                        let end_ms = attr_str(&e, "end").and_then(|s| parse_time_str_ms(&s));
                        let agent = attr_str(&e, "agent").or_else(|| attr_str(&e, "ttm:agent"));
                        current_line = Some(LineAcc {
                            begin_ms,
                            end_ms,
                            agent,
                            words: Vec::new(),
                            plain: String::new(),
                        });
                    }
                    "span" if current_line.is_some() => {
                        current_span = Some(SpanAcc {
                            begin_ms: attr_str(&e, "begin").and_then(|s| parse_time_str_ms(&s)),
                            end_ms: attr_str(&e, "end").and_then(|s| parse_time_str_ms(&s)),
                            text: String::new(),
                        });
                    }
                    _ => {}
                }
            }
            Event::Empty(e) => {
                nodes += 1;
                if local_tag(e.name().as_ref()) == "agent" {
                    let id = attr_str(&e, "id")
                        .or_else(|| attr_str(&e, "xml:id"))
                        .unwrap_or_else(|| "v1".into());
                    let kind = attr_str(&e, "type")
                        .map(|t| AgentType::from_str_name(&t))
                        .unwrap_or(AgentType::Person);
                    agents.push((id, kind));
                }
            }
            Event::Text(t) => {
                if in_songwriter {
                    current_songwriter.push_str(&t);
                } else if let Some(ref mut span) = current_span {
                    span.text.push_str(&t);
                } else if let Some(ref mut line) = current_line {
                    line.plain.push_str(&t);
                }
            }
            Event::End(e) => {
                let qname = e.name();
                let local = local_tag(qname.as_ref());
                match local {
                    "songwriter" => {
                        let s = current_songwriter.trim().to_string();
                        if !s.is_empty() {
                            songwriters.push(s);
                        }
                        in_songwriter = false;
                    }
                    "span" => {
                        if let (Some(span), Some(line)) =
                            (current_span.take(), current_line.as_mut())
                        {
                            let trailing = span.text.ends_with(' ');
                            let clean = span.text.trim().to_string();
                            if !clean.is_empty() {
                                if let (Some(s), Some(end)) = (span.begin_ms, span.end_ms) {
                                    line.words.push(MlxWordInput {
                                        text: clean.clone(),
                                        start_ms: s,
                                        end_ms: end,
                                        has_trailing_space: trailing,
                                    });
                                } else {
                                    line.plain.push_str(&span.text);
                                }
                            }
                        }
                    }
                    "p" => {
                        if let Some(line) = current_line.take() {
                            built_lines.push((pending_part.take(), line));
                        }
                    }
                    "div" => {
                        pending_part = None;
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    let sw_refs: Vec<&str> = songwriters.iter().map(String::as_str).collect();
    builder = builder.song(title, artist, None, &sw_refs);
    for (aid, kind) in agents {
        builder = builder.agent(&aid, kind);
    }
    for (part_opt, line) in built_lines {
        if let Some((pname, pstart, pend)) = part_opt {
            builder = builder.song_part(&pname, pstart, pend);
        }
        if !line.words.is_empty() {
            builder = builder.word_line(
                line.begin_ms,
                line.end_ms,
                line.agent.as_deref(),
                &line.words,
            );
        } else {
            let txt = line.plain.trim();
            if !txt.is_empty() {
                builder = builder.line(line.begin_ms, line.end_ms, line.agent.as_deref(), txt);
            }
        }
    }
    Ok(builder.build())
}

fn local_tag(full: &str) -> &str {
    full.rsplit_once(':').map_or(full, |(_, l)| l)
}

fn attr_str(e: &quick_xml::events::BytesStart<'_>, target: &str) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        let key = a.key.as_ref();
        if key == target || local_tag(key) == target {
            a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|c| c.into_owned())
        } else {
            None
        }
    })
}

pub fn lyrics_timing_kind(lines: &[LyricsEntry]) -> LyricsTimingKind {
    if lines
        .iter()
        .any(|l| l.words.as_ref().is_some_and(|w| !w.is_empty()))
    {
        LyricsTimingKind::WordSynced
    } else if lines.iter().any(|l| l.time > 0 || l.end_time.is_some()) {
        LyricsTimingKind::LineSynced
    } else {
        LyricsTimingKind::Plain
    }
}

pub fn to_plain_text(lines: &[LyricsEntry]) -> String {
    lines
        .iter()
        .map(
            |l| match l.background_text.as_deref().filter(|b| !b.is_empty()) {
                Some(bg) => format!("{}\n{bg}", l.text),
                None => l.text.clone(),
            },
        )
        .collect::<Vec<_>>()
        .join("\n")
}
