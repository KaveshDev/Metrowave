use crate::error::{MediaError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpusPacket {
    pub bytes: Vec<u8>,
    pub samples: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebmOpusAudio {
    pub channels: usize,
    pub pre_skip: usize,
    pub input_sample_rate: u32,
    pub output_gain: i16,
    pub packets: Vec<OpusPacket>,
    pub discard_samples: usize,
}

impl WebmOpusAudio {
    pub fn duration_samples(&self) -> i64 {
        let total: i64 = self.packets.iter().map(|p| i64::from(p.samples)).sum();
        total - self.pre_skip as i64 - self.discard_samples as i64
    }
}

/// RFC 6716 section 3.1 packet duration at the Opus 48 kHz clock.
pub fn opus_packet_samples(packet: &[u8]) -> Result<i32> {
    if packet.is_empty() {
        return Err(MediaError::WebmOpus("Empty Opus packet".into()));
    }
    let toc = packet[0];
    let frame_samples = if toc & 0x80 != 0 {
        120i32 << ((toc >> 3) & 3)
    } else if toc & 0x60 == 0x60 {
        if toc & 8 != 0 { 960 } else { 480 }
    } else if (toc >> 3) & 3 == 3 {
        2880
    } else {
        480i32 << ((toc >> 3) & 3)
    };

    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => {
            if packet.len() <= 1 {
                return Err(MediaError::WebmOpus("Truncated Opus frame count".into()));
            }
            (packet[1] & 0x3f) as i32
        }
    };

    let total = frame_samples * frames;
    if frames <= 0 || total > 5760 {
        return Err(MediaError::WebmOpus("Invalid Opus packet duration".into()));
    }
    Ok(total)
}

#[derive(Debug, Clone, Copy)]
struct Element {
    id: u64,
    start: usize,
    end: usize,
    unknown: bool,
}

struct EbmlReader<'a> {
    data: &'a [u8],
    position: usize,
}

const SEGMENT_ID: u64 = 0x1853_8067;
const CLUSTER_ID: u64 = 0x1F43_B675;
const SEGMENT_CHILDREN: &[u64] = &[
    0x114D_9B74,
    0x1549_A966,
    0x1654_AE6B,
    CLUSTER_ID,
    0x1C53_BB6B,
    0x1941_A469,
    0x1043_A770,
    0x1254_C367,
];

impl<'a> EbmlReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    fn err(msg: impl Into<String>) -> MediaError {
        MediaError::WebmOpus(msg.into())
    }

    fn integer(&mut self, size: usize, end: usize) -> Result<u64> {
        if !(1..=8).contains(&size)
            || end > self.data.len()
            || self.position > end
            || size > end - self.position
        {
            return Err(Self::err("Truncated WebM integer"));
        }
        let mut val = 0u64;
        for _ in 0..size {
            val = (val << 8) | u64::from(self.data[self.position]);
            self.position += 1;
        }
        Ok(val)
    }

    fn vint(&mut self, end: usize, id: bool) -> Result<(u64, usize)> {
        if self.position >= end || end > self.data.len() {
            return Err(Self::err("Truncated EBML variable integer"));
        }
        let first = self.data[self.position];
        if first == 0 {
            return Err(Self::err("Invalid EBML variable integer"));
        }
        let width = first.leading_zeros() as usize + 1;
        let max_width = if id { 4 } else { 8 };
        if !(1..=max_width).contains(&width) {
            return Err(Self::err("Invalid EBML integer width"));
        }
        let raw = self.integer(width, end)?;
        let val = if id {
            raw
        } else {
            let mask = if width == 8 {
                u64::MAX >> 8
            } else {
                (1u64 << (7 * width)) - 1
            };
            raw & mask
        };
        Ok((val, width))
    }

    fn element(&mut self, end: usize) -> Result<Element> {
        let (id, _) = self.vint(end, true)?;
        let (size, width) = self.vint(end, false)?;
        let unknown = size
            == (if width == 8 {
                u64::MAX >> 8
            } else {
                (1u64 << (7 * width)) - 1
            });
        if unknown && id != SEGMENT_ID && id != CLUSTER_ID {
            return Err(Self::err("Unknown size on a WebM leaf"));
        }
        if !unknown && size > (end - self.position) as u64 {
            return Err(Self::err("Truncated WebM element"));
        }
        let elem_end = if unknown {
            end
        } else {
            self.position + size as usize
        };
        Ok(Element {
            id,
            start: self.position,
            end: elem_end,
            unknown,
        })
    }

    fn children<F>(&mut self, parent: Element, cluster: bool, mut consume: F) -> Result<()>
    where
        F: FnMut(&mut Self, Element) -> Result<()>,
    {
        self.position = parent.start;
        while self.position < parent.end {
            let start = self.position;
            let child = self.element(parent.end)?;
            if cluster && parent.unknown && SEGMENT_CHILDREN.contains(&child.id) {
                self.position = start;
                return Ok(());
            }
            consume(self, child)?;
            if !child.unknown {
                self.position = child.end;
            }
        }
        if self.position != parent.end {
            return Err(Self::err("Invalid WebM container length"));
        }
        Ok(())
    }

    fn bytes(&self, elem: Element) -> &'a [u8] {
        &self.data[elem.start..elem.end]
    }

    fn unsigned(&mut self, elem: Element) -> Result<u64> {
        self.position = elem.start;
        let val = self.integer(elem.end - elem.start, elem.end)?;
        if val > i64::MAX as u64 {
            return Err(Self::err("WebM integer overflow"));
        }
        Ok(val)
    }

    fn signed(&mut self, elem: Element) -> Result<i64> {
        self.position = elem.start;
        let size = elem.end - elem.start;
        let val = self.integer(size, elem.end)?;
        let shift = 64 - size * 8;
        Ok(((val as i64) << shift) >> shift)
    }

    fn float(&mut self, elem: Element) -> Result<f64> {
        self.position = elem.start;
        match elem.end - elem.start {
            4 => {
                let raw = self.integer(4, elem.end)? as u32;
                Ok(f64::from(f32::from_bits(raw)))
            }
            8 => {
                let raw = self.integer(8, elem.end)?;
                Ok(f64::from_bits(raw))
            }
            _ => Err(Self::err("Invalid WebM float")),
        }
    }

    fn remaining(&mut self, end: usize) -> Result<Vec<u8>> {
        if self.position >= end || end > self.data.len() {
            return Err(Self::err("Empty or truncated Opus packet"));
        }
        let slice = self.data[self.position..end].to_vec();
        self.position = end;
        Ok(slice)
    }
}

struct OpusTrackInfo {
    number: u64,
    channels: usize,
    pre_skip: usize,
    rate: u32,
    gain: i16,
}

fn read_track(reader: &mut EbmlReader<'_>, entry: Element) -> Result<Option<OpusTrackInfo>> {
    let mut number = 0u64;
    let mut track_type = 0u64;
    let mut codec = Vec::new();
    let mut private_data = Vec::new();
    let mut delay: Option<u64> = None;
    let mut channels = 1u64;
    let mut encoded = false;
    let mut timestamp_scale = 1.0f64;

    reader.children(entry, false, |r, child| {
        match child.id {
            0xD7 => number = r.unsigned(child)?,
            0x83 => track_type = r.unsigned(child)?,
            0x86 => codec = r.bytes(child).to_vec(),
            0x63A2 => private_data = r.bytes(child).to_vec(),
            0x56AA => delay = Some(r.unsigned(child)?),
            0x6D80 => encoded = true,
            0x23314F => timestamp_scale = r.float(child)?,
            0xE1 => r.children(child, false, |rr, audio| {
                if audio.id == 0x9F {
                    channels = rr.unsigned(audio)?;
                }
                Ok(())
            })?,
            _ => {}
        }
        Ok(())
    })?;

    if track_type != 2 || codec != b"A_OPUS" {
        return Ok(None);
    }
    if number == 0 || encoded || timestamp_scale != 1.0 {
        return Err(MediaError::WebmOpus(
            "Unsupported Opus track encoding".into(),
        ));
    }
    if private_data.len() != 19 || &private_data[0..8] != b"OpusHead" {
        return Err(MediaError::WebmOpus("Invalid OpusHead".into()));
    }
    if private_data[8] != 1 || private_data[18] != 0 {
        return Err(MediaError::WebmOpus(
            "Unsupported Opus channel mapping".into(),
        ));
    }
    if !(1..=2).contains(&channels) || u64::from(private_data[9]) != channels {
        return Err(MediaError::WebmOpus(
            "Unsupported Opus channel count".into(),
        ));
    }

    let pre_skip = u16::from_le_bytes([private_data[10], private_data[11]]) as usize;
    let rate = u32::from_le_bytes([
        private_data[12],
        private_data[13],
        private_data[14],
        private_data[15],
    ]);
    let gain = i16::from_le_bytes([private_data[16], private_data[17]]);

    if let Some(d) = delay {
        let expected_ns = (pre_skip as i64) * 1_000_000_000 / 48_000;
        if (d as i64 - expected_ns).abs() > 20_834 {
            return Err(MediaError::WebmOpus(
                "Opus codec delay differs from pre-skip".into(),
            ));
        }
    }

    Ok(Some(OpusTrackInfo {
        number,
        channels: channels as usize,
        pre_skip,
        rate,
        gain,
    }))
}

fn read_laces(reader: &mut EbmlReader<'_>, end: usize, flags: u8) -> Result<Vec<Vec<u8>>> {
    let mode = flags & 6;
    if mode == 0 {
        return Ok(vec![reader.remaining(end)?]);
    }
    let count = reader.integer(1, end)? as usize + 1;
    let mut sizes = Vec::with_capacity(count);
    match mode {
        2 => {
            for _ in 0..(count - 1) {
                let mut size = 0usize;
                loop {
                    let part = reader.integer(1, end)? as usize;
                    size = size
                        .checked_add(part)
                        .ok_or_else(|| MediaError::WebmOpus("Xiph lace overflow".into()))?;
                    if part != 255 {
                        break;
                    }
                }
                sizes.push(size);
            }
        }
        4 => {
            let rem = end.saturating_sub(reader.position);
            if count == 0 || !rem.is_multiple_of(count) {
                return Err(MediaError::WebmOpus("Invalid fixed Opus lacing".into()));
            }
            let fixed = rem / count;
            for _ in 0..(count - 1) {
                sizes.push(fixed);
            }
        }
        6 => {
            if count > 1 {
                let (first, _) = reader.vint(end, false)?;
                if first > usize::MAX as u64 {
                    return Err(MediaError::WebmOpus("Opus lace size overflow".into()));
                }
                sizes.push(first as usize);
                for _ in 0..(count - 2) {
                    let (value, width) = reader.vint(end, false)?;
                    let bias = (1i64 << (7 * width - 1)) - 1;
                    let prev = *sizes.last().unwrap() as i64;
                    let next = prev + (value as i64) - bias;
                    if next <= 0 || next > i32::MAX as i64 {
                        return Err(MediaError::WebmOpus("Invalid EBML Opus lace size".into()));
                    }
                    sizes.push(next as usize);
                }
            }
        }
        _ => unreachable!(),
    }

    let remaining = end.saturating_sub(reader.position);
    let used: usize = sizes.iter().sum();
    if used >= remaining {
        return Err(MediaError::WebmOpus("Opus laces exceed block".into()));
    }
    sizes.push(remaining - used);

    let mut out = Vec::with_capacity(sizes.len());
    for size in sizes {
        if size == 0 {
            return Err(MediaError::WebmOpus("Empty Opus lace".into()));
        }
        out.push(reader.remaining(reader.position + size)?);
    }
    Ok(out)
}

pub fn demux_webm_opus(bytes: &[u8]) -> Result<WebmOpusAudio> {
    let mut reader = EbmlReader::new(bytes);
    let header = reader.element(bytes.len())?;
    if header.id != 0x1A45_DFA3 {
        return Err(MediaError::WebmOpus("Missing EBML header".into()));
    }
    let mut webm = false;
    reader.children(header, false, |r, el| {
        if el.id == 0x4282 {
            webm = r.bytes(el) == b"webm";
        }
        Ok(())
    })?;
    if !webm {
        return Err(MediaError::WebmOpus("Not a WebM document".into()));
    }

    let segment = reader.element(bytes.len())?;
    if segment.id != SEGMENT_ID {
        return Err(MediaError::WebmOpus("Missing WebM segment".into()));
    }

    let mut scale: i64 = 1_000_000;
    let mut track: Option<OpusTrackInfo> = None;
    let mut packets = Vec::new();
    let mut first_timestamp: Option<i64> = None;
    let mut decoded_samples: i64 = 0;
    let mut discard_samples: usize = 0;

    reader.children(segment, false, |r, element| {
        match element.id {
            0x1549_A966 => {
                r.children(element, false, |rr, info| {
                    if info.id == 0x2AD7B1 {
                        let s = rr.unsigned(info)? as i64;
                        if !(1..=1_000_000_000).contains(&s) {
                            return Err(MediaError::WebmOpus(
                                "Invalid WebM timestamp scale".into(),
                            ));
                        }
                        scale = s;
                    }
                    Ok(())
                })?;
            }
            0x1654_AE6B => {
                r.children(element, false, |rr, entry| {
                    if entry.id == 0xAE
                        && let Some(parsed) = read_track(rr, entry)?
                    {
                        if track.is_some() {
                            return Err(MediaError::WebmOpus("Multiple Opus tracks".into()));
                        }
                        track = Some(parsed);
                    }
                    Ok(())
                })?;
            }
            CLUSTER_ID => {
                let selected = track.as_ref().ok_or_else(|| {
                    MediaError::WebmOpus("WebM tracks must precede clusters".into())
                })?;
                let mut cluster_time: i64 = 0;
                r.children(element, true, |rr, child| {
                    match child.id {
                        0xE7 => cluster_time = rr.unsigned(child)? as i64,
                        0xA3 | 0xA0 => {
                            let mut block = (child.id == 0xA3).then_some(child);
                            let mut padding_ns = 0i64;
                            if child.id == 0xA0 {
                                rr.children(child, false, |r3, group| {
                                    match group.id {
                                        0xA1 => {
                                            if block.is_some() {
                                                return Err(MediaError::WebmOpus(
                                                    "Multiple blocks in a block group".into(),
                                                ));
                                            }
                                            block = Some(group);
                                        }
                                        0x75A2 => padding_ns = r3.signed(group)?,
                                        _ => {}
                                    }
                                    Ok(())
                                })?;
                            }
                            let data = block
                                .ok_or_else(|| MediaError::WebmOpus("Missing WebM block".into()))?;
                            rr.position = data.start;
                            let (track_num, _) = rr.vint(data.end, false)?;
                            if track_num == selected.number {
                                if discard_samples != 0 {
                                    return Err(MediaError::WebmOpus(
                                        "Discard padding before the final block".into(),
                                    ));
                                }
                                let rel = rr.integer(2, data.end)? as u16 as i16 as i64;
                                let flags = rr.integer(1, data.end)? as u8;
                                let total_ts = cluster_time + rel;
                                let timestamp = total_ts.checked_mul(scale).ok_or_else(|| {
                                    MediaError::WebmOpus("WebM timestamp overflow".into())
                                })?;
                                let origin = *first_timestamp.get_or_insert(timestamp);
                                let expected = (decoded_samples / 48_000) * 1_000_000_000
                                    + (decoded_samples % 48_000) * 1_000_000_000 / 48_000;
                                let elapsed = timestamp - origin;
                                if elapsed < 0 || (elapsed - expected).abs() > scale.max(1_000_000)
                                {
                                    return Err(MediaError::WebmOpus(
                                        "Discontinuous Opus timestamps".into(),
                                    ));
                                }
                                for pkt in read_laces(rr, data.end, flags)? {
                                    let samples = opus_packet_samples(&pkt)?;
                                    decoded_samples += i64::from(samples);
                                    packets.push(OpusPacket {
                                        bytes: pkt,
                                        samples,
                                    });
                                }
                                if padding_ns < 0 {
                                    return Err(MediaError::WebmOpus(
                                        "Leading Opus discard padding is unsupported".into(),
                                    ));
                                }
                                if padding_ns > 120_000_000 {
                                    return Err(MediaError::WebmOpus(
                                        "Invalid Opus discard padding".into(),
                                    ));
                                }
                                discard_samples =
                                    ((padding_ns * 48_000 + 500_000_000) / 1_000_000_000) as usize;
                                if let Some(last) = packets.last()
                                    && discard_samples >= last.samples as usize
                                {
                                    return Err(MediaError::WebmOpus(
                                        "Opus discard padding exceeds final packet".into(),
                                    ));
                                }
                            }
                        }
                        _ => {}
                    }
                    Ok(())
                })?;
            }
            _ => {}
        }
        Ok(())
    })?;

    let selected = track.ok_or_else(|| MediaError::WebmOpus("No Opus audio track".into()))?;
    if packets.is_empty() {
        return Err(MediaError::WebmOpus("No Opus packets".into()));
    }
    let audio = WebmOpusAudio {
        channels: selected.channels,
        pre_skip: selected.pre_skip,
        input_sample_rate: selected.rate,
        output_gain: selected.gain,
        packets,
        discard_samples,
    };
    if audio.duration_samples() <= 0 {
        return Err(MediaError::WebmOpus("Empty Opus presentation".into()));
    }
    Ok(audio)
}

struct Mp4Writer(Vec<u8>);

impl Mp4Writer {
    fn new() -> Self {
        Self(Vec::with_capacity(4096))
    }

    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }

    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }

    fn zeros(&mut self, count: usize) {
        self.0.resize(self.0.len() + count, 0);
    }

    fn text(&mut self, s: &[u8; 4]) {
        self.0.extend_from_slice(s);
    }

    fn matrix(&mut self) {
        self.u32(0x10000);
        self.u32(0);
        self.u32(0);
        self.u32(0);
        self.u32(0x10000);
        self.u32(0);
        self.u32(0);
        self.u32(0);
        self.u32(0x4000_0000);
    }

    fn patch32(&mut self, offset: usize, val: u32) {
        self.0[offset..offset + 4].copy_from_slice(&val.to_be_bytes());
    }

    fn write_box(&mut self, tag: &[u8; 4], f: impl FnOnce(&mut Self)) {
        let start = self.0.len();
        self.u32(0);
        self.text(tag);
        f(self);
        let len = (self.0.len() - start) as u32;
        self.patch32(start, len);
    }

    fn full_box(&mut self, tag: &[u8; 4], version: u8, flags: u32, f: impl FnOnce(&mut Self)) {
        self.write_box(tag, |w| {
            w.u8(version);
            w.u8(((flags >> 16) & 0xff) as u8);
            w.u8(((flags >> 8) & 0xff) as u8);
            w.u8((flags & 0xff) as u8);
            f(w);
        });
    }
}

/// Remuxes WebM Opus directly into an ISO BMFF (`.mp4`) container preserving pre-skip and discard padding.
pub fn remux_webm_opus_to_mp4(webm: &[u8]) -> Result<Vec<u8>> {
    let audio = demux_webm_opus(webm)?;
    let duration = audio.duration_samples();
    let media_duration = duration + audio.pre_skip as i64;
    if media_duration > u32::MAX as i64 || duration < 0 {
        return Err(MediaError::WebmOpus("Opus presentation is too long".into()));
    }
    let min_pkt_samples = audio.packets.iter().map(|p| p.samples).min().unwrap_or(960);
    let roll = -(((3840 + min_pkt_samples - 1) / min_pkt_samples) as i16);

    let mut w = Mp4Writer::new();
    w.write_box(b"ftyp", |w| {
        w.text(b"iso6");
        w.u32(0);
        w.0.extend_from_slice(b"iso6iso2mp41");
    });

    let mut stco_chunk_offset_pos = 0usize;
    w.write_box(b"moov", |w| {
        w.full_box(b"mvhd", 0, 0, |w| {
            w.u32(0);
            w.u32(0);
            w.u32(48_000);
            w.u32(duration as u32);
            w.u32(0x10000);
            w.u16(0x100);
            w.zeros(10);
            w.matrix();
            w.zeros(24);
            w.u32(2);
        });
        w.write_box(b"trak", |w| {
            w.full_box(b"tkhd", 0, 7, |w| {
                w.u32(0);
                w.u32(0);
                w.u32(1);
                w.u32(0);
                w.u32(duration as u32);
                w.zeros(8);
                w.u16(0);
                w.u16(0);
                w.u16(0x100);
                w.u16(0);
                w.matrix();
                w.u32(0);
                w.u32(0);
            });
            w.write_box(b"edts", |w| {
                w.full_box(b"elst", 0, 0, |w| {
                    w.u32(1);
                    w.u32(duration as u32);
                    w.u32(audio.pre_skip as u32);
                    w.u16(1);
                    w.u16(0);
                });
            });
            w.write_box(b"mdia", |w| {
                w.full_box(b"mdhd", 0, 0, |w| {
                    w.u32(0);
                    w.u32(0);
                    w.u32(48_000);
                    w.u32(media_duration as u32);
                    w.u16(0x55c4);
                    w.u16(0);
                });
                w.full_box(b"hdlr", 0, 0, |w| {
                    w.u32(0);
                    w.text(b"soun");
                    w.zeros(12);
                    w.u8(0);
                });
                w.write_box(b"minf", |w| {
                    w.full_box(b"smhd", 0, 0, |w| w.zeros(4));
                    w.write_box(b"dinf", |w| {
                        w.full_box(b"dref", 0, 0, |w| {
                            w.u32(1);
                            w.full_box(b"url ", 0, 1, |_| {});
                        });
                    });
                    w.write_box(b"stbl", |w| {
                        w.full_box(b"stsd", 0, 0, |w| {
                            w.u32(1);
                            w.write_box(b"Opus", |w| {
                                w.zeros(6);
                                w.u16(1);
                                w.zeros(8);
                                w.u16(audio.channels as u16);
                                w.u16(16);
                                w.zeros(4);
                                w.u32(48_000 << 16);
                                w.write_box(b"dOps", |w| {
                                    w.u8(0);
                                    w.u8(audio.channels as u8);
                                    w.u16(audio.pre_skip as u16);
                                    w.u32(audio.input_sample_rate);
                                    w.u16(audio.output_gain as u16);
                                    w.u8(0);
                                });
                            });
                        });
                        w.full_box(b"stts", 0, 0, |w| {
                            w.u32(audio.packets.len() as u32);
                            for (i, pkt) in audio.packets.iter().enumerate() {
                                w.u32(1);
                                let d = if i + 1 == audio.packets.len() {
                                    pkt.samples - audio.discard_samples as i32
                                } else {
                                    pkt.samples
                                };
                                w.u32(d as u32);
                            }
                        });
                        w.full_box(b"stsc", 0, 0, |w| {
                            w.u32(1);
                            w.u32(1);
                            w.u32(audio.packets.len() as u32);
                            w.u32(1);
                        });
                        w.full_box(b"stsz", 0, 0, |w| {
                            w.u32(0);
                            w.u32(audio.packets.len() as u32);
                            for pkt in &audio.packets {
                                w.u32(pkt.bytes.len() as u32);
                            }
                        });
                        w.full_box(b"stco", 0, 0, |w| {
                            w.u32(1);
                            stco_chunk_offset_pos = w.0.len();
                            w.u32(0);
                        });
                        w.full_box(b"sgpd", 1, 0, |w| {
                            w.text(b"roll");
                            w.u32(2);
                            w.u32(1);
                            w.u16(roll as u16);
                        });
                        w.full_box(b"sbgp", 0, 0, |w| {
                            w.text(b"roll");
                            w.u32(1);
                            w.u32(audio.packets.len() as u32);
                            w.u32(1);
                        });
                    });
                });
            });
        });
    });

    let mdat_payload_offset = (w.0.len() + 8) as u32;
    w.patch32(stco_chunk_offset_pos, mdat_payload_offset);
    w.write_box(b"mdat", |w| {
        for pkt in &audio.packets {
            w.0.extend_from_slice(&pkt.bytes);
        }
    });

    Ok(w.0)
}
