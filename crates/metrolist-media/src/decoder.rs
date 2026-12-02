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
            let http = reqwest::Client::new();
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
