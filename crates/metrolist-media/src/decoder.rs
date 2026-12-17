use std::fs::File;
use std::io::Cursor;
use std::path::Path;
use std::sync::OnceLock;

use symphonia::core::codecs::audio::{AudioDecoder as SymphoniaAudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;
use symphonia_opus::OpusDecoder;

use crate::error::{MediaError, Result};
use crate::stream_source::load_hls_audio_source;

fn shared_codecs() -> &'static CodecRegistry {
    static REGISTRY: OnceLock<CodecRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
        codecs
    })
}

pub struct AudioDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn SymphoniaAudioDecoder>,
    track_id: u32,
    pub sample_rate: u32,
    pub channels: usize,
    pub duration_ms: Option<i64>,
    time_base: Option<symphonia::core::units::TimeBase>,
    pub last_pts_ms: Option<i64>,
}

impl AudioDecoder {
    pub fn from_path(path: &Path) -> Result<Self> {
        let ext = path.extension().and_then(|e| e.to_str());
        if ext.is_some_and(|e| e.eq_ignore_ascii_case("m3u8")) {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| MediaError::Stream(e.to_string()))?;
            let http = metrolist_innertube::build_http_client(
                std::time::Duration::from_secs(30),
                std::time::Duration::from_secs(10),
                false,
            )?;
            let (source, hint_ext) =
                rt.block_on(load_hls_audio_source(&http, &path.to_string_lossy(), &[]))?;
            return Self::from_media_source(source, Some(hint_ext));
        }
        let file = File::open(path)?;
        Self::from_media_source(Box::new(file), ext)
    }

    pub fn from_bytes(bytes: Vec<u8>, ext_hint: Option<&str>) -> Result<Self> {
        Self::from_media_source(Box::new(Cursor::new(bytes)), ext_hint)
    }

    pub fn from_media_source(source: Box<dyn MediaSource>, ext_hint: Option<&str>) -> Result<Self> {
        let mss = MediaSourceStream::new(source, Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = ext_hint {
            hint.with_extension(ext);
        }

        let probed = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| MediaError::Decode(e.to_string()))?;

        let track = probed
            .default_track(TrackType::Audio)
            .ok_or_else(|| MediaError::Decode("No audio track found".into()))?;
        let track_id = track.id;
        let audio_params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| MediaError::Decode("Track has no audio codec params".into()))?
            .clone();

        let time_base = track.time_base;
        let duration_ms = track
            .time_base
            .zip(track.duration)
            .and_then(|(tb, dur)| tb.calc_duration(dur))
            .map(|t| t.as_millis() as i64);

        let decoder = shared_codecs()
            .make_audio_decoder(&audio_params, &AudioDecoderOptions::default().gapless(true))
            .map_err(|e| MediaError::Decode(e.to_string()))?;

        let sample_rate = audio_params.sample_rate.unwrap_or(48_000);
        let channels = audio_params
            .channels
            .as_ref()
            .map(|c| c.count())
            .unwrap_or(2)
            .max(1);

        Ok(Self {
            format: probed,
            decoder,
            track_id,
            sample_rate,
            channels,
            duration_ms,
            time_base,
            last_pts_ms: Some(0),
        })
    }

    pub fn seek_ms(&mut self, position_ms: i64) -> Result<()> {
        let pos_ms = position_ms.max(0);
        let target = Time::from_millis(pos_ms);
        self.format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: target,
                    track_id: Some(self.track_id),
                },
            )
            .map_err(|e| MediaError::Decode(e.to_string()))?;
        self.decoder.reset();
        self.last_pts_ms = Some(pos_ms);
        Ok(())
    }

    /// Decodes next audio packet into interleaved `f32` PCM samples; returns `Ok(None)` at EOF.
    pub fn next_pcm_f32(&mut self) -> Result<Option<Vec<f32>>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(pkt)) => pkt,
                Ok(None) => return Ok(None),
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(SymphoniaError::IoError(err))
                    if err.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(MediaError::Decode(e.to_string())),
            };

            if packet.track_id != self.track_id {
                continue;
            }
            if let Some(tb) = self.time_base
                && let Some(t) = tb.calc_time(packet.pts)
            {
                self.last_pts_ms = Some(t.as_millis() as i64);
            }

            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    if decoded.is_empty() {
                        continue;
                    }
                    self.sample_rate = decoded.spec().rate();
                    self.channels = decoded.spec().channels().count().max(1);
                    let mut out = Vec::with_capacity(decoded.samples_interleaved());
                    decoded.copy_to_vec_interleaved(&mut out);
                    return Ok(Some(out));
                }
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return Err(MediaError::Decode(e.to_string())),
            }
        }
    }

    pub fn next_pcm_i16(&mut self) -> Result<Option<Vec<i16>>> {
        let Some(f) = self.next_pcm_f32()? else {
            return Ok(None);
        };
        Ok(Some(
            f.into_iter()
                .map(|s| (s * 32768.0).clamp(-32768.0, 32767.0) as i16)
                .collect(),
        ))
    }

    pub fn decode_all_i16(&mut self) -> Result<Vec<i16>> {
        let mut all = Vec::new();
        while let Some(chunk) = self.next_pcm_i16()? {
            all.extend_from_slice(&chunk);
        }
        Ok(all)
    }
}

/// Parse a ReplayGain dB string like `"-4.25 dB"` or `"+1.5"` into `f64`.
pub fn parse_replaygain_db(raw: &str) -> Option<f64> {
    let cleaned = raw
        .trim()
        .trim_end_matches("dB")
        .trim_end_matches("db")
        .trim();
    let val: f64 = cleaned.parse().ok()?;
    val.is_finite().then_some(val)
}

/// Inspect container tags for ReplayGain / R128 track gain first, falling back to
/// bounded RMS loudness integration over decoded PCM frames so local files get
/// consistent `perceptual_loudness_db` (LUFS estimate) with low CPU cost.
pub fn scan_local_loudness_db(path: &Path) -> Result<(f64, f64)> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let mut probed = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| MediaError::Decode(e.to_string()))?;

    let mut replaygain_db: Option<f64> = None;
    let mut r128_q78: Option<f64> = None;

    let mut scan_tags = |tags: &[symphonia::core::meta::Tag]| {
        for t in tags {
            let k = t.raw.key.to_ascii_uppercase();
            let v = t.raw.value.to_string();
            if (k == "REPLAYGAIN_TRACK_GAIN" || k == "TXXX:REPLAYGAIN_TRACK_GAIN")
                && let Some(db) = parse_replaygain_db(&v)
            {
                replaygain_db = Some(db);
            } else if k == "R128_TRACK_GAIN"
                && let Ok(q78) = v.trim().parse::<f64>()
                && q78.is_finite()
            {
                r128_q78 = Some(q78 / 256.0);
            }
        }
    };

    if let Some(rev) = probed.metadata().current() {
        scan_tags(&rev.media.tags);
    }

    if let Some(gain_db) = replaygain_db {
        // ReplayGain reference level is -18 LUFS; a +gain_db boost implies source at (-18 - gain_db).
        let lufs = (-18.0 - gain_db).clamp(-40.0, 0.0);
        return Ok((lufs + 7.0, lufs));
    }
    if let Some(r128_db) = r128_q78 {
        let lufs = (-23.0 - r128_db).clamp(-40.0, 0.0);
        return Ok((lufs + 7.0, lufs));
    }

    let mut dec = AudioDecoder::from_path(path)?;
    // Cap scan at ~90 seconds of frames so background scans finish fast with tiny CPU impact.
    let max_samples = usize::from(dec.channels as u16) * (dec.sample_rate as usize).max(8000) * 90;
    let mut sum_sq: f64 = 0.0;
    let mut total_samples: usize = 0;

    while total_samples < max_samples {
        let Some(chunk) = dec.next_pcm_f32()? else {
            break;
        };
        for &s in &chunk {
            let v = f64::from(s);
            sum_sq += v * v;
        }
        total_samples += chunk.len();
    }

    if total_samples == 0 || sum_sq <= 1e-12 {
        return Ok((-7.0, -14.0));
    }
    let rms = (sum_sq / total_samples as f64).sqrt().max(1e-6);
    // Approximate ITU-R BS.1770 integrated loudness offset from full-scale RMS
    let lufs = (20.0 * rms.log10() - 0.691).clamp(-40.0, 0.0);
    Ok((lufs + 7.0, lufs))
}

#[cfg(test)]
mod replaygain_tests {
    use super::parse_replaygain_db;

    #[test]
    fn parses_standard_replaygain_strings() {
        assert_eq!(parse_replaygain_db("-4.50 dB"), Some(-4.5));
        assert_eq!(parse_replaygain_db("+2.1 db"), Some(2.1));
        assert_eq!(parse_replaygain_db("0"), Some(0.0));
        assert_eq!(parse_replaygain_db("invalid"), None);
    }
}
