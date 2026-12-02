use std::collections::{HashMap, HashSet};

use reqwest::Client;
use serde_json::Value;

use crate::error::{InnerTubeError, Result};

pub mod ump_part_type {
    pub const MEDIA_HEADER: i32 = 20;
    pub const MEDIA: i32 = 21;
    pub const MEDIA_END: i32 = 22;
    pub const NEXT_REQUEST_POLICY: i32 = 35;
    pub const FORMAT_INITIALIZATION_METADATA: i32 = 42;
    pub const SABR_REDIRECT: i32 = 43;
    pub const SABR_ERROR: i32 = 44;
    pub const RELOAD_PLAYER_RESPONSE: i32 = 46;
    pub const SABR_CONTEXT_UPDATE: i32 = 57;
    pub const STREAM_PROTECTION_STATUS: i32 = 58;
    pub const SABR_CONTEXT_SENDING_POLICY: i32 = 59;
    pub const END_OF_TRACK: i32 = 62;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SabrFormatId {
    pub itag: i32,
    pub last_modified: i64,
    pub xtags: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SabrMediaHeader {
    pub header_id: i32,
    pub video_id: Option<String>,
    pub itag: i32,
    pub last_modified: i64,
    pub xtags: Option<String>,
    pub start_range: i64,
    pub is_init_segment: bool,
    pub sequence_number: i32,
    pub start_ms: i64,
    pub duration_ms: i64,
    pub content_length: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SabrBufferedRange {
    pub format: SabrFormatId,
    pub start_time_ms: i64,
    pub duration_ms: i64,
    pub start_segment_index: i32,
    pub end_segment_index: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SabrContext {
    pub kind: i32,
    pub value: Vec<u8>,
    pub send_by_default: bool,
    pub write_policy: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SabrBootstrap {
    pub video_id: String,
    pub server_abr_streaming_url: String,
    pub ustreamer_config: Vec<u8>,
    pub client_proto_id: i32,
    pub client_version: String,
    pub audio_format: SabrFormatId,
    pub discard_video_format: SabrFormatId,
    pub discard_video_height: i32,
    pub duration_ms: i64,
    pub is_drc: bool,
    pub audio_track_id: Option<String>,
    pub po_token: Option<Vec<u8>>,
    pub user_agent: String,
    pub origin: String,
}

#[derive(Debug, Clone)]
pub enum SabrEvent {
    MediaHeader(SabrMediaHeader),
    Segment {
        header: SabrMediaHeader,
        data: Vec<u8>,
    },
    FormatInitialized {
        itag: i32,
        last_modified: i64,
        xtags: Option<String>,
    },
    NextRequestPolicy {
        backoff_time_ms: i64,
        playback_cookie: Option<Vec<u8>>,
    },
    Redirect(String),
    ContextUpdate(SabrContext),
    ContextSendingPolicy {
        start: HashSet<i32>,
        stop: HashSet<i32>,
        discard: HashSet<i32>,
    },
    StreamProtectionStatus {
        status: i32,
        max_retries: i32,
    },
    Error {
        error_type: Option<String>,
        code: i32,
    },
    ReloadPlayerResponse,
    EndOfTrack,
}

/// Low-level protobuf wire reader for UMP control & `xtags` sub-messages.
pub struct ProtoReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ProtoReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn has_remaining(&self) -> bool {
        self.pos < self.data.len()
    }

    pub fn read_tag(&mut self) -> Result<(u32, u8)> {
        let raw = self.read_varint()? as u32;
        Ok((raw >> 3, (raw & 7) as u8))
    }

    pub fn read_varint(&mut self) -> Result<u64> {
        let mut out = 0u64;
        let mut shift = 0u32;
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            self.pos += 1;
            out |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                return Ok(out);
            }
            shift += 7;
            if shift >= 64 {
                return Err(InnerTubeError::Sabr("Protobuf varint overflow".into()));
            }
        }
        Err(InnerTubeError::Sabr("Truncated protobuf varint".into()))
    }

    pub fn read_bytes(&mut self) -> Result<&'a [u8]> {
        let len = self.read_varint()? as usize;
        if self.pos + len > self.data.len() {
            return Err(InnerTubeError::Sabr("Truncated protobuf bytes".into()));
        }
        let slice = &self.data[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    pub fn read_string(&mut self) -> Result<String> {
        let slice = self.read_bytes()?;
        Ok(String::from_utf8_lossy(slice).into_owned())
    }

    pub fn skip(&mut self, wire_type: u8) -> Result<()> {
        match wire_type {
            0 => {
                let _ = self.read_varint()?;
            }
            1 => {
                if self.pos + 8 > self.data.len() {
                    return Err(InnerTubeError::Sabr("Truncated 64-bit wire value".into()));
                }
                self.pos += 8;
            }
            2 => {
                let _ = self.read_bytes()?;
            }
            5 => {
                if self.pos + 4 > self.data.len() {
                    return Err(InnerTubeError::Sabr("Truncated 32-bit wire value".into()));
                }
                self.pos += 4;
            }
            other => {
                return Err(InnerTubeError::Sabr(format!(
                    "Unsupported wire type {other}"
                )));
            }
        }
        Ok(())
    }
}

/// Low-level protobuf wire writer for SABR requests.
#[derive(Default)]
pub struct ProtoWriter {
    buf: Vec<u8>,
}

impl ProtoWriter {
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    fn write_varint(&mut self, mut val: u64) {
        loop {
            let byte = (val & 0x7f) as u8;
            val >>= 7;
            if val == 0 {
                self.buf.push(byte);
                break;
            }
            self.buf.push(byte | 0x80);
        }
    }

    fn write_tag(&mut self, field: u32, wire_type: u8) {
        self.write_varint(((field as u64) << 3) | (wire_type as u64));
    }

    pub fn int32(&mut self, field: u32, val: i32) {
        self.write_tag(field, 0);
        self.write_varint(val as u64);
    }

    pub fn int64(&mut self, field: u32, val: i64) {
        self.write_tag(field, 0);
        self.write_varint(val as u64);
    }

    pub fn bool(&mut self, field: u32, val: bool) {
        self.int32(field, val as i32);
    }

    pub fn float(&mut self, field: u32, val: f32) {
        self.write_tag(field, 5);
        self.buf.extend_from_slice(&val.to_le_bytes());
    }

    pub fn bytes(&mut self, field: u32, val: &[u8]) {
        self.write_tag(field, 2);
        self.write_varint(val.len() as u64);
        self.buf.extend_from_slice(val);
    }

    pub fn string(&mut self, field: u32, val: &str) {
        self.bytes(field, val.as_bytes());
    }

    pub fn message(&mut self, field: u32, f: impl FnOnce(&mut ProtoWriter)) {
        let mut sub = ProtoWriter::default();
        f(&mut sub);
        self.bytes(field, &sub.buf);
    }

    fn write_format_id(&mut self, fmt: &SabrFormatId) {
        self.int32(1, fmt.itag);
        self.int64(2, fmt.last_modified);
        if let Some(x) = &fmt.xtags {
            self.string(3, x);
        }
    }
}

pub fn encode_sabr_request(
    bootstrap: &SabrBootstrap,
    player_time_ms: i64,
    initialized: bool,
    buffered_ranges: &[SabrBufferedRange],
    playback_cookie: Option<&[u8]>,
    contexts: &[SabrContext],
    active_context_types: &HashSet<i32>,
) -> Vec<u8> {
    let mut w = ProtoWriter::default();
    w.message(1, |m| {
        if bootstrap.discard_video_height != 0 {
            m.int32(21, bootstrap.discard_video_height);
        }
        if player_time_ms != 0 {
            m.int64(28, player_time_ms);
        }
        m.int32(34, 1);
        m.float(35, 1.0);
        m.int32(40, 1);
        if bootstrap.is_drc {
            m.bool(46, true);
        }
        if let Some(track_id) = bootstrap
            .audio_track_id
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            m.string(69, track_id);
        }
    });
    if initialized {
        w.message(2, |m| m.write_format_id(&bootstrap.audio_format));
    }
    w.message(2, |m| m.write_format_id(&bootstrap.discard_video_format));

    for range in buffered_ranges {
        w.message(3, |m| {
            m.message(1, |f| f.write_format_id(&range.format));
            if range.start_time_ms != 0 {
                m.int64(2, range.start_time_ms);
            }
            m.int64(3, range.duration_ms);
            m.int32(4, range.start_segment_index);
            m.int32(5, range.end_segment_index);
            m.message(6, |tr| {
                if range.start_time_ms != 0 {
                    tr.int64(1, range.start_time_ms);
                }
                tr.int64(2, range.duration_ms);
                tr.int32(3, 1000);
            });
        });
    }
    w.message(3, |m| {
        m.message(1, |f| f.write_format_id(&bootstrap.discard_video_format));
        m.int64(3, i32::MAX as i64);
        m.int32(4, i32::MAX);
        m.int32(5, i32::MAX);
        m.message(6, |tr| {
            tr.int64(2, i32::MAX as i64);
            tr.int32(3, 1000);
        });
    });
    w.bytes(5, &bootstrap.ustreamer_config);
    w.message(16, |m| m.write_format_id(&bootstrap.audio_format));
    w.message(17, |m| m.write_format_id(&bootstrap.discard_video_format));
    w.message(19, |m| {
        m.message(1, |c| {
            c.int32(16, bootstrap.client_proto_id);
            c.string(17, &bootstrap.client_version);
        });
        if let Some(po) = &bootstrap.po_token {
            m.bytes(2, po);
        }
        if let Some(cookie) = playback_cookie {
            m.bytes(3, cookie);
        }
        let mut inactive = Vec::new();
        for ctx in contexts {
            if active_context_types.contains(&ctx.kind) {
                m.message(5, |cm| {
                    cm.int32(1, ctx.kind);
                    cm.bytes(2, &ctx.value);
                });
            } else {
                inactive.push(ctx.kind);
            }
        }
        if !inactive.is_empty() {
            let mut packed = ProtoWriter::default();
            for k in inactive {
                packed.write_varint(k as u64);
            }
            m.bytes(6, &packed.buf);
        }
    });
    w.into_bytes()
}

/// Reads Google UMP varint (`<0x80` 1B, `<0xc0` 2B, `<0xe0` 3B, `<0xf0` 4B, else 5B).
pub fn read_ump_varint(data: &[u8], offset: usize) -> Option<(usize, usize)> {
    if offset >= data.len() {
        return None;
    }
    let first = data[offset] as usize;
    let byte_len = if first < 0x80 {
        1
    } else if first < 0xc0 {
        2
    } else if first < 0xe0 {
        3
    } else if first < 0xf0 {
        4
    } else {
        5
    };
    if offset + byte_len > data.len() {
        return None;
    }
    let val = match byte_len {
        1 => first,
        2 => (first & 0x3f) + 64 * (data[offset + 1] as usize),
        3 => {
            (first & 0x1f) + 32 * ((data[offset + 1] as usize) + 256 * (data[offset + 2] as usize))
        }
        4 => {
            (first & 0x0f)
                + 16 * ((data[offset + 1] as usize)
                    + 256 * ((data[offset + 2] as usize) + 256 * (data[offset + 3] as usize)))
        }
        _ => {
            (data[offset + 1] as usize)
                + 256
                    * ((data[offset + 2] as usize)
                        + 256 * ((data[offset + 3] as usize) + 256 * (data[offset + 4] as usize)))
        }
    };
    Some((val, offset + byte_len))
}

/// Decodes a framed UMP payload slice into `(part_type, slice)` pairs and converts into `SabrEvent`s.
pub fn parse_ump_response(raw: &[u8]) -> Result<Vec<SabrEvent>> {
    let mut pos = 0usize;
    let mut headers: HashMap<i32, SabrMediaHeader> = HashMap::new();
    let mut media_chunks: HashMap<i32, Vec<u8>> = HashMap::new();
    let mut events = Vec::new();

    while pos < raw.len() {
        let Some((part_type, next_pos)) = read_ump_varint(raw, pos) else {
            return Err(InnerTubeError::Sabr("Truncated UMP part type".into()));
        };
        let Some((part_size, data_start)) = read_ump_varint(raw, next_pos) else {
            return Err(InnerTubeError::Sabr("Truncated UMP part size".into()));
        };
        let data_end = data_start + part_size;
        if data_end > raw.len() {
            return Err(InnerTubeError::Sabr("Truncated UMP part payload".into()));
        }
        let payload = &raw[data_start..data_end];
        pos = data_end;

        match part_type as i32 {
            ump_part_type::MEDIA_HEADER => {
                let mh = decode_media_header(payload)?;
                headers.insert(mh.header_id, mh.clone());
                events.push(SabrEvent::MediaHeader(mh));
            }
            ump_part_type::MEDIA => {
                let Some((hid, media_start)) = read_ump_varint(payload, 0) else {
                    continue;
                };
                let entry = media_chunks.entry(hid as i32).or_default();
                entry.extend_from_slice(&payload[media_start..]);
            }
            ump_part_type::MEDIA_END => {
                if let Some((hid, _)) = read_ump_varint(payload, 0)
                    && let Some(header) = headers.remove(&(hid as i32))
                {
                    let data = media_chunks.remove(&(hid as i32)).unwrap_or_default();
                    events.push(SabrEvent::Segment { header, data });
                }
            }
            ump_part_type::NEXT_REQUEST_POLICY => {
                events.push(decode_next_request_policy(payload)?);
            }
            ump_part_type::SABR_REDIRECT => {
                let mut r = ProtoReader::new(payload);
                while r.has_remaining() {
                    let (f, w) = r.read_tag()?;
                    if f == 1 && w == 2 {
                        events.push(SabrEvent::Redirect(r.read_string()?));
                    } else {
                        r.skip(w)?;
                    }
                }
            }
            ump_part_type::SABR_ERROR => {
                let mut r = ProtoReader::new(payload);
                let mut error_type = None;
                let mut code = 0;
                while r.has_remaining() {
                    let (f, w) = r.read_tag()?;
                    match (f, w) {
                        (1, 2) => error_type = Some(r.read_string()?),
                        (2, 0) => code = r.read_varint()? as i32,
                        _ => r.skip(w)?,
                    }
                }
                events.push(SabrEvent::Error { error_type, code });
            }
            ump_part_type::STREAM_PROTECTION_STATUS => {
                let mut r = ProtoReader::new(payload);
                let mut status = 0;
                let mut max_retries = -1;
                while r.has_remaining() {
                    let (f, w) = r.read_tag()?;
                    match (f, w) {
                        (1, 0) => status = r.read_varint()? as i32,
                        (2, 0) => max_retries = r.read_varint()? as i32,
                        _ => r.skip(w)?,
                    }
                }
                events.push(SabrEvent::StreamProtectionStatus {
                    status,
                    max_retries,
                });
            }
            ump_part_type::FORMAT_INITIALIZATION_METADATA => {
                let mut r = ProtoReader::new(payload);
                let mut itag = 0i32;
                let mut last_modified = 0i64;
                let mut xtags = None;
                while r.has_remaining() {
                    let (f, w) = r.read_tag()?;
                    if f == 2 && w == 2 {
                        let bytes = r.read_bytes()?;
                        let mut fr = ProtoReader::new(bytes);
                        while fr.has_remaining() {
                            let (sf, sw) = fr.read_tag()?;
                            match (sf, sw) {
                                (1, 0) => itag = fr.read_varint()? as i32,
                                (2, 0) => last_modified = fr.read_varint()? as i64,
                                (3, 2) => xtags = Some(fr.read_string()?),
                                _ => fr.skip(sw)?,
                            }
                        }
                    } else {
                        r.skip(w)?;
                    }
                }
                if itag > 0 {
                    events.push(SabrEvent::FormatInitialized {
                        itag,
                        last_modified,
                        xtags,
                    });
                }
            }
            ump_part_type::SABR_CONTEXT_UPDATE => {
                let mut r = ProtoReader::new(payload);
                let mut kind = 0;
                let mut value = Vec::new();
                let mut send_by_default = false;
                let mut write_policy = 0;
                while r.has_remaining() {
                    let (f, w) = r.read_tag()?;
                    match (f, w) {
                        (1, 0) => kind = r.read_varint()? as i32,
                        (2, 2) if value.is_empty() => value = r.read_bytes()?.to_vec(),
                        (3, 2) => value = r.read_bytes()?.to_vec(),
                        (4, 0) => send_by_default = r.read_varint()? != 0,
                        (5, 0) => write_policy = r.read_varint()? as i32,
                        _ => r.skip(w)?,
                    }
                }
                if !value.is_empty() {
                    events.push(SabrEvent::ContextUpdate(SabrContext {
                        kind,
                        value,
                        send_by_default,
                        write_policy,
                    }));
                }
            }
            ump_part_type::SABR_CONTEXT_SENDING_POLICY => {
                let mut r = ProtoReader::new(payload);
                let mut start = HashSet::new();
                let mut stop = HashSet::new();
                let mut discard = HashSet::new();
                while r.has_remaining() {
                    let (f, w) = r.read_tag()?;
                    let target = match f {
                        1 => Some(&mut start),
                        2 => Some(&mut stop),
                        3 => Some(&mut discard),
                        _ => None,
                    };
                    if let Some(set) = target {
                        if w == 2 {
                            let packed = r.read_bytes()?;
                            let mut pr = ProtoReader::new(packed);
                            while pr.has_remaining() {
                                set.insert(pr.read_varint()? as i32);
                            }
                        } else if w == 0 {
                            set.insert(r.read_varint()? as i32);
                        } else {
                            r.skip(w)?;
                        }
                    } else {
                        r.skip(w)?;
                    }
                }
                events.push(SabrEvent::ContextSendingPolicy {
                    start,
                    stop,
                    discard,
                });
            }
            ump_part_type::RELOAD_PLAYER_RESPONSE => {
                events.push(SabrEvent::ReloadPlayerResponse);
            }
            ump_part_type::END_OF_TRACK => {
                events.push(SabrEvent::EndOfTrack);
            }
            _ => {}
        }
    }

    Ok(events)
}

pub fn decode_media_header(payload: &[u8]) -> Result<SabrMediaHeader> {
    let mut r = ProtoReader::new(payload);
    let mut out = SabrMediaHeader {
        header_id: 0,
        video_id: None,
        itag: 0,
        last_modified: 0,
        xtags: None,
        start_range: 0,
        is_init_segment: false,
        sequence_number: 0,
        start_ms: 0,
        duration_ms: 0,
        content_length: 0,
    };
    let mut has_time_range = false;
    let mut range_start_ticks = 0i64;
    let mut range_duration_ticks = 0i64;
    let mut range_timescale = 0i64;
    while r.has_remaining() {
        let (f, w) = r.read_tag()?;
        match (f, w) {
            (1, 0) => out.header_id = r.read_varint()? as i32,
            (2, 2) => out.video_id = Some(r.read_string()?),
            (3, 0) => out.itag = r.read_varint()? as i32,
            (4, 0) => out.last_modified = r.read_varint()? as i64,
            (5, 2) => out.xtags = Some(r.read_string()?),
            (6, 0) => out.start_range = r.read_varint()? as i64,
            (8, 0) => out.is_init_segment = r.read_varint()? != 0,
            (9, 0) => out.sequence_number = r.read_varint()? as i32,
            (11, 0) => out.start_ms = r.read_varint()? as i64,
            (12, 0) => out.duration_ms = r.read_varint()? as i64,
            (13, 2) => {
                let bytes = r.read_bytes()?;
                let mut fr = ProtoReader::new(bytes);
                while fr.has_remaining() {
                    let (sf, sw) = fr.read_tag()?;
                    match (sf, sw) {
                        (1, 0) => out.itag = fr.read_varint()? as i32,
                        (2, 0) => out.last_modified = fr.read_varint()? as i64,
                        (3, 2) => out.xtags = Some(fr.read_string()?),
                        _ => fr.skip(sw)?,
                    }
                }
            }
            (14, 0) => out.content_length = r.read_varint()? as i64,
            (15, 2) => {
                has_time_range = true;
                let bytes = r.read_bytes()?;
                let mut tr = ProtoReader::new(bytes);
                while tr.has_remaining() {
                    let (tf, tw) = tr.read_tag()?;
                    match (tf, tw) {
                        (1, 0) => range_start_ticks = tr.read_varint()? as i64,
                        (2, 0) => range_duration_ticks = tr.read_varint()? as i64,
                        (3, 0) => range_timescale = tr.read_varint()? as i64,
                        _ => tr.skip(tw)?,
                    }
                }
            }
            _ => r.skip(w)?,
        }
    }
    if has_time_range && range_timescale > 0 {
        if out.start_ms == 0 {
            out.start_ms = range_start_ticks.saturating_mul(1000) / range_timescale;
        }
        if out.duration_ms == 0 {
            out.duration_ms = range_duration_ticks.saturating_mul(1000) / range_timescale;
        }
    }
    Ok(out)
}

fn decode_next_request_policy(payload: &[u8]) -> Result<SabrEvent> {
    let mut r = ProtoReader::new(payload);
    let mut backoff_time_ms = 0i64;
    let mut playback_cookie = None;
    while r.has_remaining() {
        let (f, w) = r.read_tag()?;
        match (f, w) {
            (4, 0) => backoff_time_ms = r.read_varint()? as i64,
            (7, 2) => playback_cookie = Some(r.read_bytes()?.to_vec()),
            _ => r.skip(w)?,
        }
    }
    Ok(SabrEvent::NextRequestPolicy {
        backoff_time_ms,
        playback_cookie,
    })
}

/// Incremental SABR UMP session state machine yielding properly ordered init + media bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SabrStreamSession {
    bootstrap: SabrBootstrap,
    streaming_url: String,
    playback_cookie: Option<Vec<u8>>,
    contexts: Vec<SabrContext>,
    active_contexts: HashSet<i32>,
    buffered_start_ms: Option<i64>,
    buffered_end_ms: i64,
    first_seq: Option<i32>,
    last_emitted_seq: Option<i32>,
    init_emitted: bool,
    pending_media: std::collections::BTreeMap<i32, (SabrMediaHeader, Vec<u8>)>,
    player_time_ms: i64,
    initialized: bool,
    turn: usize,
    no_media_turns: usize,
    ended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SabrPrefetch {
    pub session: SabrStreamSession,
    pub initial_bytes: Vec<u8>,
}

impl SabrStreamSession {
    pub fn new(bootstrap: SabrBootstrap) -> Self {
        let streaming_url = bootstrap.server_abr_streaming_url.clone();
        Self {
            bootstrap,
            streaming_url,
            playback_cookie: None,
            contexts: Vec::new(),
            active_contexts: HashSet::new(),
            buffered_start_ms: None,
            buffered_end_ms: 0,
            first_seq: None,
            last_emitted_seq: None,
            init_emitted: false,
            pending_media: std::collections::BTreeMap::new(),
            player_time_ms: 0,
            initialized: false,
            turn: 0,
            no_media_turns: 0,
            ended: false,
        }
    }

    pub fn is_ended(&self) -> bool {
        self.ended
    }

    fn buffered_ranges(&self) -> Vec<SabrBufferedRange> {
        if let (Some(start_ms), Some(first_seq), Some(last_seq)) = (
            self.buffered_start_ms,
            self.first_seq,
            self.last_emitted_seq,
        ) {
            vec![SabrBufferedRange {
                format: self.bootstrap.audio_format.clone(),
                start_time_ms: start_ms,
                duration_ms: (self.buffered_end_ms - start_ms).max(0),
                start_segment_index: first_seq,
                end_segment_index: last_seq,
            }]
        } else {
            Vec::new()
        }
    }

    /// Executes the next SABR UMP turn and returns newly ready contiguous media bytes.
    pub async fn fetch_next_bytes(&mut self, http: &Client) -> Result<Vec<u8>> {
        if self.ended {
            return Ok(Vec::new());
        }
        for _attempt in 0..8 {
            if self.ended || self.turn >= 128 {
                self.ended = true;
                return Ok(Vec::new());
            }
            let ranges = self.buffered_ranges();
            let body = encode_sabr_request(
                &self.bootstrap,
                self.player_time_ms,
                self.initialized,
                &ranges,
                self.playback_cookie.as_deref(),
                &self.contexts,
                &self.active_contexts,
            );
            let sep = if self.streaming_url.contains('?') {
                '&'
            } else {
                '?'
            };
            let req_url = format!("{}{sep}rn={}", self.streaming_url, self.turn);
            self.turn += 1;

            let resp = http
                .post(&req_url)
                .header("Content-Type", "application/x-protobuf")
                .header("Accept", "application/vnd.yt-ump")
                .header("User-Agent", &self.bootstrap.user_agent)
                .header("Origin", &self.bootstrap.origin)
                .header("Referer", format!("{}/", self.bootstrap.origin))
                .body(body)
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(InnerTubeError::Sabr(format!(
                    "SABR HTTP {} on turn {}",
                    resp.status(),
                    self.turn - 1
                )));
            }
            let raw = resp.bytes().await?;
            let events = parse_ump_response(&raw)?;
            if std::env::var_os("SABR_TRACE").is_some() {
                eprintln!(
                    "[SABR turn={} attempt={_attempt}] raw={}B events={} pt={}ms br={:?}",
                    self.turn - 1,
                    raw.len(),
                    events.len(),
                    self.player_time_ms,
                    (
                        self.buffered_start_ms,
                        self.buffered_end_ms,
                        self.first_seq,
                        self.last_emitted_seq
                    )
                );
                for ev in &events {
                    match ev {
                        SabrEvent::Segment { header, data } => eprintln!(
                            "  seg itag={} init={} seq={} start={}ms dur={}ms len={}",
                            header.itag,
                            header.is_init_segment,
                            header.sequence_number,
                            header.start_ms,
                            header.duration_ms,
                            data.len()
                        ),
                        SabrEvent::MediaHeader(_) => {}
                        other => eprintln!("  ev: {other:?}"),
                    }
                }
            }

            let mut out = Vec::new();
            let mut backoff_ms = 0i64;
            let mut got_media = false;

            for ev in events {
                match ev {
                    SabrEvent::Redirect(url) if !url.is_empty() => {
                        self.streaming_url = url;
                    }
                    SabrEvent::FormatInitialized { itag, .. }
                        if itag == self.bootstrap.audio_format.itag =>
                    {
                        self.initialized = true;
                    }
                    SabrEvent::NextRequestPolicy {
                        backoff_time_ms,
                        playback_cookie,
                    } => {
                        if backoff_time_ms > 0 {
                            backoff_ms = backoff_time_ms;
                        }
                        if playback_cookie.is_some() {
                            self.playback_cookie = playback_cookie;
                        }
                    }
                    SabrEvent::ContextUpdate(ctx) => {
                        const KEEP_EXISTING: i32 = 2;
                        let existing = self.contexts.iter().position(|c| c.kind == ctx.kind);
                        if ctx.write_policy != KEEP_EXISTING || existing.is_none() {
                            let kind = ctx.kind;
                            let send_default = ctx.send_by_default;
                            if let Some(idx) = existing {
                                self.contexts[idx] = ctx;
                            } else {
                                self.contexts.push(ctx);
                            }
                            if send_default {
                                self.active_contexts.insert(kind);
                            }
                        }
                    }
                    SabrEvent::ContextSendingPolicy {
                        start,
                        stop,
                        discard,
                    } => {
                        for k in start {
                            self.active_contexts.insert(k);
                        }
                        for k in stop {
                            self.active_contexts.remove(&k);
                        }
                        for k in discard {
                            self.active_contexts.remove(&k);
                            self.contexts.retain(|c| c.kind != k);
                        }
                    }
                    SabrEvent::StreamProtectionStatus { status, .. } if status >= 3 => {
                        return Err(InnerTubeError::Sabr(format!(
                            "SABR stream protection blocked playback (status {status})"
                        )));
                    }
                    SabrEvent::Error { error_type, code } => {
                        return Err(InnerTubeError::Sabr(format!(
                            "SABR error {code}: {}",
                            error_type.unwrap_or_default()
                        )));
                    }
                    SabrEvent::ReloadPlayerResponse => {
                        return Err(InnerTubeError::Sabr(
                            "Server requested reload player response".into(),
                        ));
                    }
                    SabrEvent::Segment { header, data } => {
                        if header.itag != self.bootstrap.audio_format.itag {
                            continue;
                        }
                        if header.is_init_segment {
                            self.initialized = true;
                            if !self.init_emitted {
                                out.extend_from_slice(&data);
                                self.init_emitted = true;
                                got_media = true;
                            }
                        } else if !data.is_empty() {
                            let already = self
                                .last_emitted_seq
                                .is_some_and(|last| header.sequence_number <= last);
                            if !already {
                                self.pending_media
                                    .entry(header.sequence_number)
                                    .or_insert((header, data));
                            }
                        }
                    }
                    SabrEvent::EndOfTrack => {
                        self.ended = true;
                    }
                    _ => {}
                }
            }

            if self.init_emitted {
                loop {
                    let next_seq = self
                        .last_emitted_seq
                        .map(|s| s + 1)
                        .or_else(|| self.pending_media.keys().next().copied());
                    let Some(seq) = next_seq else { break };
                    let Some((header, data)) = self.pending_media.remove(&seq) else {
                        break;
                    };
                    if self.first_seq.is_none() {
                        self.first_seq = Some(seq);
                    }
                    self.last_emitted_seq = Some(seq);
                    if self.buffered_start_ms.is_none() {
                        self.buffered_start_ms = Some(header.start_ms);
                    }
                    let end_ms = header.start_ms.saturating_add(header.duration_ms);
                    self.buffered_end_ms = self.buffered_end_ms.max(end_ms);
                    self.player_time_ms = self.buffered_end_ms;
                    out.extend_from_slice(&data);
                    got_media = true;
                }
            }

            if !out.is_empty() {
                self.no_media_turns = 0;
                return Ok(out);
            }
            if !got_media {
                self.no_media_turns += 1;
                if self.ended {
                    return Ok(Vec::new());
                }
                if self.no_media_turns >= 6 {
                    return Err(InnerTubeError::Sabr(format!(
                        "SABR stream stopped making progress at {}ms without EndOfTrack (attestation/PO token required)",
                        self.buffered_end_ms
                    )));
                }
                if backoff_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(
                        (backoff_ms as u64).min(3000),
                    ))
                    .await;
                }
            }
        }
        if self.ended {
            Ok(Vec::new())
        } else {
            Err(InnerTubeError::Sabr(format!(
                "SABR turn exhausted attempts without media at {}ms",
                self.buffered_end_ms
            )))
        }
    }
}

/// Downloads the full SABR audio stream by walking UMP segment turns until `EndOfTrack`.
pub async fn download_sabr_audio(
    http: &Client,
    bootstrap: &SabrBootstrap,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let mut session = SabrStreamSession::new(bootstrap.clone());
    let mut output = Vec::new();
    while !session.is_ended() {
        let chunk = session.fetch_next_bytes(http).await?;
        if chunk.is_empty() {
            break;
        }
        if output.len() + chunk.len() > max_bytes {
            return Err(InnerTubeError::ResponseTooLarge { limit: max_bytes });
        }
        output.extend_from_slice(&chunk);
    }
    if output.is_empty() {
        return Err(InnerTubeError::Sabr(
            "SABR session produced zero audio bytes".into(),
        ));
    }
    Ok(output)
}

/// Decodes `xtags` base64url key=value protobuf to check `acont=original`.
pub fn format_xtags_acont(xtags: &str) -> Option<String> {
    let raw = decode_base64url(xtags)?;
    let mut r = ProtoReader::new(&raw);
    while r.has_remaining() {
        let (f, w) = r.read_tag().ok()?;
        if f != 1 || w != 2 {
            r.skip(w).ok()?;
            continue;
        }
        let entry = r.read_bytes().ok()?;
        let mut er = ProtoReader::new(entry);
        let mut key = None;
        let mut val = None;
        while er.has_remaining() {
            let (ef, ew) = er.read_tag().ok()?;
            match (ef, ew) {
                (1, 2) => key = er.read_string().ok(),
                (2, 2) => val = er.read_string().ok(),
                _ => er.skip(ew).ok()?,
            }
        }
        if key.as_deref() == Some("acont") {
            return val;
        }
    }
    None
}

fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let table = |c: u8| -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'-' | b'+' => Some(62),
            b'_' | b'/' => Some(63),
            _ => None,
        }
    };
    let clean: Vec<u8> = input
        .bytes()
        .filter(|&b| b != b'=' && !b.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    for chunk in clean.chunks(4) {
        let vals: Vec<u8> = chunk.iter().copied().map(table).collect::<Option<_>>()?;
        if vals.len() >= 2 {
            out.push((vals[0] << 2) | (vals[1] >> 4));
        }
        if vals.len() >= 3 {
            out.push((vals[1] << 4) | (vals[2] >> 2));
        }
        if vals.len() == 4 {
            out.push((vals[2] << 6) | vals[3]);
        }
    }
    Some(out)
}

pub fn decode_base64url_bytes(input: &str) -> Option<Vec<u8>> {
    decode_base64url(input)
}

pub fn decode_ustreamer_config_base64(encoded: &str) -> Option<Vec<u8>> {
    decode_base64url(encoded)
}

pub fn extract_base_js_url_from_watch_html(html: &str) -> Option<String> {
    let re = regex::Regex::new(r#"(/s/player/[A-Za-z0-9_-]+/[^"']+/base\.js)"#).unwrap();
    let m = re.captures(html)?.get(1)?.as_str();
    Some(format!("https://www.youtube.com{m}"))
}

pub fn json_value_i64(v: Option<&Value>) -> Option<i64> {
    v.and_then(|x| x.as_i64().or_else(|| x.as_str()?.parse().ok()))
}
