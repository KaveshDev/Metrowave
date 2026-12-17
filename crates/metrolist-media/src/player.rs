#[cfg(not(target_os = "android"))]
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "android"))]
use std::sync::atomic::{AtomicBool, AtomicI64};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(not(target_os = "android"))]
use std::thread::{self, JoinHandle};
use std::time::Duration;
#[cfg(not(target_os = "android"))]
use std::time::Instant;

#[cfg(not(target_os = "android"))]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
#[cfg(not(target_os = "android"))]
use cpal::{BufferSize, ErrorKind, SampleFormat, Stream, StreamConfig};
use metrolist_settings::LoudnessLevel;

#[cfg(not(target_os = "android"))]
use crate::decoder::AudioDecoder;
use crate::dsp::EqualizerConfiguration;
#[cfg(not(target_os = "android"))]
use crate::dsp::{
    AudioResampler, AudioSpectrumMeter, ParametricEqualizer, PcmSilenceSkipper,
    instant_silence_seek_target, playback_crossfade_gains, playback_normalization_gain,
    playback_output_gain,
};
use crate::error::{MediaError, Result};
#[cfg(not(target_os = "android"))]
use crate::stream_source::{HttpRangeMediaSource, SabrMediaSource};

#[derive(Debug, Clone)]
pub enum MediaInput {
    File(PathBuf),
    Bytes {
        data: Vec<u8>,
        ext_hint: Option<String>,
    },
    HttpRange {
        url: String,
        headers: Vec<(String, String)>,
        known_size: Option<u64>,
        ext_hint: Option<String>,
    },
    Hls {
        url_or_path: String,
        headers: Vec<(String, String)>,
    },
    Sabr {
        bootstrap: Box<metrolist_innertube::sabr::SabrBootstrap>,
        prefetched: Option<Box<metrolist_innertube::sabr::SabrPrefetch>>,
        ext_hint: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct TrackLoadSpec {
    pub id: String,
    pub input: MediaInput,
    pub loudness_db: Option<f64>,
    pub perceptual_loudness_db: Option<f64>,
    pub duration_ms_hint: Option<i64>,
    pub start_position_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutputDeviceInfo {
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone)]
pub struct PlaybackTelemetry {
    pub track_id: Option<String>,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub is_playing: bool,
    pub is_buffering: bool,
    pub is_completed: bool,
    pub spectrum_levels: [f32; 18],
    pub gain_reduction_db: f32,
    pub error: Option<String>,
}

struct SharedDspState {
    eq_config: EqualizerConfiguration,
    normalization_enabled: bool,
    loudness_level: LoudnessLevel,
    skip_silence: bool,
    skip_silence_instant: bool,
    speed: f32,
    pitch: f32,
    volume: f32,
    sleep_timer_gain: f32,
}

impl Default for SharedDspState {
    fn default() -> Self {
        Self {
            eq_config: EqualizerConfiguration::default(),
            normalization_enabled: true,
            loudness_level: LoudnessLevel::BALANCED,
            skip_silence: false,
            skip_silence_instant: false,
            speed: 1.0,
            pitch: 1.0,
            volume: 1.0,
            sleep_timer_gain: 1.0,
        }
    }
}

#[cfg(not(target_os = "android"))]
struct RingOutputBuffer {
    samples: VecDeque<f32>,
    max_samples: usize,
    paused: bool,
    eof_reached: bool,
}

#[cfg(not(target_os = "android"))]
impl RingOutputBuffer {
    fn new(max_samples: usize) -> Self {
        Self {
            samples: VecDeque::with_capacity(max_samples),
            max_samples,
            paused: true,
            eof_reached: false,
        }
    }
}

#[cfg(not(target_os = "android"))]
struct OutputDeviceHandle {
    sample_rate: u32,
    channels: usize,
    _stream: Stream,
}

#[cfg(not(target_os = "android"))]
fn cpal_device_name(device: &cpal::Device) -> String {
    device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "Unknown Audio Device".into())
}

#[cfg(not(target_os = "android"))]
fn enumerate_output_devices() -> Vec<AudioOutputDeviceInfo> {
    let host = cpal::default_host();
    let default_name = host.default_output_device().map(|d| cpal_device_name(&d));
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dev in devices {
        let name = cpal_device_name(&dev);
        if out.iter().any(|d: &AudioOutputDeviceInfo| d.name == name) {
            continue;
        }
        let is_default = default_name.as_deref() == Some(name.as_str());
        out.push(AudioOutputDeviceInfo { name, is_default });
    }
    out
}

#[cfg(target_os = "android")]
fn enumerate_output_devices() -> Vec<AudioOutputDeviceInfo> {
    Vec::new()
}

#[cfg(not(target_os = "android"))]
fn open_wasapi_output(
    preferred_name: Option<&str>,
    ring: Arc<Mutex<RingOutputBuffer>>,
    device_lost: Arc<AtomicBool>,
    played_frames: Arc<AtomicI64>,
) -> Result<OutputDeviceHandle> {
    let host = cpal::default_host();
    let preferred = preferred_name.map(str::trim).filter(|s| !s.is_empty());
    let device = if let Some(target_name) = preferred {
        host.output_devices()
            .ok()
            .and_then(|mut devs| devs.find(|d| cpal_device_name(d) == target_name))
            .or_else(|| host.default_output_device())
    } else {
        host.default_output_device()
    }
    .ok_or_else(|| MediaError::Device("No audio output device available".into()))?;
    let default_cfg = device
        .default_output_config()
        .map_err(|e| MediaError::Device(e.to_string()))?;
    let sample_rate = default_cfg.sample_rate();
    let channels = usize::from(default_cfg.channels()).max(1);
    let sample_format = default_cfg.sample_format();
    let cfg = StreamConfig {
        channels: default_cfg.channels(),
        sample_rate,
        buffer_size: BufferSize::Default,
    };

    let err_flag = Arc::clone(&device_lost);
    let err_cb = move |err: cpal::Error| {
        if matches!(
            err.kind(),
            ErrorKind::DeviceNotAvailable | ErrorKind::DeviceChanged
        ) {
            err_flag.store(true, Ordering::Release);
        }
        tracing::warn!("Audio output stream error: {err}");
    };

    let stream = match sample_format {
        SampleFormat::F32 => {
            let r = Arc::clone(&ring);
            let pf = Arc::clone(&played_frames);
            let prio_once = Arc::new(std::sync::Once::new());
            device
                .build_output_stream(
                    cfg,
                    move |out: &mut [f32], _| {
                        prio_once.call_once(elevate_audio_callback_thread);
                        fill_f32_output(out, channels, &r, &pf);
                    },
                    err_cb,
                    None,
                )
                .map_err(|e| MediaError::Device(e.to_string()))?
        }
        SampleFormat::I16 => {
            let r = Arc::clone(&ring);
            let pf = Arc::clone(&played_frames);
            let prio_once = Arc::new(std::sync::Once::new());
            device
                .build_output_stream(
                    cfg,
                    move |out: &mut [i16], _| {
                        prio_once.call_once(elevate_audio_callback_thread);
                        let mut scratch = [0.0f32; 512];
                        for chunk in out.chunks_mut(scratch.len()) {
                            let slice = &mut scratch[..chunk.len()];
                            fill_f32_output(slice, channels, &r, &pf);
                            for (dst, &src) in chunk.iter_mut().zip(slice.iter()) {
                                *dst = (src * 32768.0).clamp(-32768.0, 32767.0) as i16;
                            }
                        }
                    },
                    err_cb,
                    None,
                )
                .map_err(|e| MediaError::Device(e.to_string()))?
        }
        _ => {
            return Err(MediaError::Device(format!(
                "Unsupported WASAPI sample format {sample_format:?}"
            )));
        }
    };

    stream
        .play()
        .map_err(|e| MediaError::Device(e.to_string()))?;
    Ok(OutputDeviceHandle {
        sample_rate,
        channels,
        _stream: stream,
    })
}

#[cfg(not(target_os = "android"))]
fn elevate_audio_callback_thread() {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
        };
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
}

#[cfg(not(target_os = "android"))]
fn elevate_audio_worker_thread() {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
}

#[cfg(not(target_os = "android"))]
fn fill_f32_output(
    out: &mut [f32],
    channels: usize,
    ring: &Mutex<RingOutputBuffer>,
    played_frames: &AtomicI64,
) {
    let Ok(mut guard) = ring.lock() else {
        out.fill(0.0);
        return;
    };
    if guard.paused || guard.samples.is_empty() {
        out.fill(0.0);
        return;
    }
    let avail = guard.samples.len().min(out.len());
    for dst in out.iter_mut().take(avail) {
        *dst = guard.samples.pop_front().unwrap_or(0.0);
    }
    for dst in out.iter_mut().skip(avail) {
        *dst = 0.0;
    }
    played_frames.fetch_add((avail / channels.max(1)) as i64, Ordering::Relaxed);
}

#[cfg_attr(target_os = "android", allow(dead_code))]
enum PlayerCommand {
    Load {
        spec: TrackLoadSpec,
        autoplay: bool,
    },
    CrossfadeTo {
        spec: TrackLoadSpec,
        duration_ms: i64,
    },
    Play,
    Pause,
    Seek(i64),
    SetOutputDevice(Option<String>),
    Stop,
    Shutdown,
}

/// Callback slot used to notify UI/event loops immediately when a track completes.
pub type CompletionWakerSlot = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

/// Real-time dual-deck Rust audio engine supporting WASAPI hot-recovery, EQ, speed/pitch, normalization, silence skip & crossfade.
pub struct MusicPlayer {
    tx: Mutex<std::sync::mpsc::Sender<PlayerCommand>>,
    #[cfg(not(target_os = "android"))]
    worker: Mutex<Option<JoinHandle<()>>>,
    dsp: Arc<Mutex<SharedDspState>>,
    telemetry: Arc<Mutex<PlaybackTelemetry>>,
    completion_waker: CompletionWakerSlot,
}

impl Default for MusicPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl MusicPlayer {
    pub fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<PlayerCommand>();
        let dsp = Arc::new(Mutex::new(SharedDspState::default()));
        let completion_waker: CompletionWakerSlot = Arc::new(Mutex::new(None));
        let telemetry = Arc::new(Mutex::new(PlaybackTelemetry {
            track_id: None,
            position_ms: 0,
            duration_ms: 0,
            is_playing: false,
            is_buffering: false,
            is_completed: false,
            spectrum_levels: [0.0; 18],
            gain_reduction_db: 0.0,
            error: None,
        }));

        #[cfg(not(target_os = "android"))]
        let worker = {
            let dsp_bg = Arc::clone(&dsp);
            let tel_bg = Arc::clone(&telemetry);
            let waker_bg = Arc::clone(&completion_waker);
            thread::Builder::new()
                .name("metrolist-audio-engine".into())
                .spawn(move || audio_worker_loop(rx, dsp_bg, tel_bg, waker_bg))
                .expect("spawn audio worker")
        };
        #[cfg(target_os = "android")]
        drop(rx);

        Self {
            tx: Mutex::new(tx),
            #[cfg(not(target_os = "android"))]
            worker: Mutex::new(Some(worker)),
            dsp,
            telemetry,
            completion_waker,
        }
    }

    pub fn set_completion_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        *self.completion_waker.lock().expect("waker") = Some(Arc::new(waker));
    }

    pub fn load(&self, spec: TrackLoadSpec, autoplay: bool) {
        let _ = self
            .tx
            .lock()
            .expect("tx")
            .send(PlayerCommand::Load { spec, autoplay });
    }

    pub fn crossfade_to(&self, spec: TrackLoadSpec, duration_ms: i64) {
        let _ = self
            .tx
            .lock()
            .expect("tx")
            .send(PlayerCommand::CrossfadeTo { spec, duration_ms });
    }

    pub fn set_output_device(&self, name: Option<String>) {
        let cleaned = name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let _ = self
            .tx
            .lock()
            .expect("tx")
            .send(PlayerCommand::SetOutputDevice(cleaned));
    }

    pub fn list_output_devices() -> Vec<AudioOutputDeviceInfo> {
        enumerate_output_devices()
    }

    pub fn play(&self) {
        let _ = self.tx.lock().expect("tx").send(PlayerCommand::Play);
    }

    pub fn pause(&self) {
        let _ = self.tx.lock().expect("tx").send(PlayerCommand::Pause);
    }

    pub fn seek_ms(&self, position_ms: i64) {
        let _ = self
            .tx
            .lock()
            .expect("tx")
            .send(PlayerCommand::Seek(position_ms));
    }

    pub fn stop(&self) {
        let _ = self.tx.lock().expect("tx").send(PlayerCommand::Stop);
    }

    pub fn set_volume(&self, volume: f32) {
        self.dsp.lock().expect("dsp").volume = volume.clamp(0.0, 1.0);
    }

    pub fn set_sleep_timer_gain(&self, gain: f32) {
        self.dsp.lock().expect("dsp").sleep_timer_gain = gain.clamp(0.0, 1.0);
    }

    pub fn set_tempo(&self, speed: f32, pitch: f32) {
        let mut g = self.dsp.lock().expect("dsp");
        g.speed = speed.clamp(0.25, 4.0);
        g.pitch = pitch.clamp(0.5, 2.0);
    }

    pub fn set_equalizer(&self, config: EqualizerConfiguration) {
        self.dsp.lock().expect("dsp").eq_config = config;
    }

    pub fn set_loudness_normalization(&self, enabled: bool, level: LoudnessLevel) {
        let mut g = self.dsp.lock().expect("dsp");
        g.normalization_enabled = enabled;
        g.loudness_level = level;
    }

    pub fn set_skip_silence(&self, enabled: bool, instant: bool) {
        let mut g = self.dsp.lock().expect("dsp");
        g.skip_silence = enabled;
        g.skip_silence_instant = instant;
    }

    pub fn telemetry(&self) -> PlaybackTelemetry {
        self.telemetry.lock().expect("tel").clone()
    }

    /// Atomically reads and clears the `is_completed` flag so completion triggers at most once.
    pub fn consume_completion(&self) -> bool {
        let mut t = self.telemetry.lock().expect("tel");
        let completed = t.is_completed;
        if completed {
            t.is_completed = false;
        }
        completed
    }
}

impl Drop for MusicPlayer {
    fn drop(&mut self) {
        let _ = self.tx.lock().expect("tx").send(PlayerCommand::Shutdown);
        #[cfg(not(target_os = "android"))]
        if let Some(handle) = self.worker.lock().expect("worker").take() {
            let _ = handle.join();
        }
    }
}

#[cfg(not(target_os = "android"))]
fn open_decoder_for_spec(spec: &TrackLoadSpec) -> Result<AudioDecoder> {
    match &spec.input {
        MediaInput::File(path) => AudioDecoder::from_path(path),
        MediaInput::Bytes { data, ext_hint } => {
            AudioDecoder::from_bytes(data.clone(), ext_hint.as_deref())
        }
        MediaInput::HttpRange {
            url,
            headers,
            known_size,
            ext_hint,
        } => {
            let src = HttpRangeMediaSource::new(url.clone(), headers.clone(), *known_size, None)?;
            AudioDecoder::from_media_source(Box::new(src), ext_hint.as_deref())
        }
        MediaInput::Hls {
            url_or_path,
            headers,
        } => {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| MediaError::Stream(e.to_string()))?;
            let http = metrolist_innertube::build_http_client(
                Duration::from_secs(30),
                Duration::from_secs(10),
                false,
            )?;
            let (src, ext) = rt.block_on(crate::stream_source::load_hls_audio_source(
                &http,
                url_or_path,
                headers,
            ))?;
            AudioDecoder::from_media_source(src, Some(ext))
        }
        MediaInput::Sabr {
            bootstrap,
            prefetched,
            ext_hint,
        } => {
            let src =
                SabrMediaSource::new(bootstrap.as_ref().clone(), prefetched.as_deref().cloned())?;
            AudioDecoder::from_media_source(Box::new(src), ext_hint.as_deref())
        }
    }
}

#[cfg(not(target_os = "android"))]
struct ActiveDeck {
    spec: TrackLoadSpec,
    decoder: AudioDecoder,
    resampler: AudioResampler,
    silence_skipper: PcmSilenceSkipper,
    position_anchor_ms: i64,
    rendered_frames_since_anchor: i64,
    eof: bool,
}

#[cfg(not(target_os = "android"))]
fn audio_worker_loop(
    rx: std::sync::mpsc::Receiver<PlayerCommand>,
    dsp_shared: Arc<Mutex<SharedDspState>>,
    tel_shared: Arc<Mutex<PlaybackTelemetry>>,
    completion_waker: CompletionWakerSlot,
) {
    elevate_audio_worker_thread();
    // 8 seconds of stereo 48 kHz PCM headroom prevents network/scheduling jitter from draining the output ring.
    let ring = Arc::new(Mutex::new(RingOutputBuffer::new(48_000 * 2 * 8)));
    let device_lost = Arc::new(AtomicBool::new(false));
    let played_frames = Arc::new(AtomicI64::new(0));
    let mut preferred_device: Option<String> = None;
    let mut output: Option<OutputDeviceHandle> = open_wasapi_output(
        preferred_device.as_deref(),
        Arc::clone(&ring),
        Arc::clone(&device_lost),
        Arc::clone(&played_frames),
    )
    .ok();

    let mut primary: Option<ActiveDeck> = None;
    let mut incoming: Option<ActiveDeck> = None;
    let mut crossfade_started_at: Option<Instant> = None;
    let mut crossfade_duration_ms: i64 = 0;

    let mut eq = output
        .as_ref()
        .map(|o| ParametricEqualizer::new(o.sample_rate, o.channels));
    let mut spectrum = AudioSpectrumMeter::new();
    let mut last_eq_config = EqualizerConfiguration::default();

    loop {
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                PlayerCommand::Shutdown => return,
                PlayerCommand::Stop => {
                    primary = None;
                    incoming = None;
                    crossfade_started_at = None;
                    let mut g = ring.lock().expect("ring");
                    g.samples.clear();
                    g.paused = true;
                    g.eof_reached = false;
                    let mut t = tel_shared.lock().expect("tel");
                    t.is_playing = false;
                    t.is_completed = false;
                    t.position_ms = 0;
                    t.track_id = None;
                }
                PlayerCommand::Play => {
                    ring.lock().expect("ring").paused = false;
                    tel_shared.lock().expect("tel").is_playing = true;
                    if output.is_none() {
                        output = open_wasapi_output(
                            preferred_device.as_deref(),
                            Arc::clone(&ring),
                            Arc::clone(&device_lost),
                            Arc::clone(&played_frames),
                        )
                        .ok();
                    }
                }
                PlayerCommand::SetOutputDevice(name) => {
                    if preferred_device != name {
                        preferred_device = name;
                        ring.lock().expect("ring").samples.clear();
                        output = None;
                        match open_wasapi_output(
                            preferred_device.as_deref(),
                            Arc::clone(&ring),
                            Arc::clone(&device_lost),
                            Arc::clone(&played_frames),
                        ) {
                            Ok(new_out) => {
                                let out_rate = new_out.sample_rate;
                                let out_ch = new_out.channels;
                                eq = Some(ParametricEqualizer::new(out_rate, out_ch));
                                if let Some(ref mut d) = primary
                                    && let Ok(rs) = AudioResampler::new(
                                        d.decoder.sample_rate,
                                        out_rate,
                                        d.decoder.channels,
                                    )
                                {
                                    d.resampler = rs;
                                }
                                if let Some(ref mut inc) = incoming
                                    && let Ok(rs) = AudioResampler::new(
                                        inc.decoder.sample_rate,
                                        out_rate,
                                        inc.decoder.channels,
                                    )
                                {
                                    inc.resampler = rs;
                                }
                                output = Some(new_out);
                                tel_shared.lock().expect("tel").error = None;
                            }
                            Err(e) => {
                                tel_shared.lock().expect("tel").error = Some(e.to_string());
                            }
                        }
                    }
                }
                PlayerCommand::Pause => {
                    ring.lock().expect("ring").paused = true;
                    tel_shared.lock().expect("tel").is_playing = false;
                }
                PlayerCommand::Seek(ms) => {
                    if let Some(ref mut d) = primary {
                        if let Err(e) = d.decoder.seek_ms(ms) {
                            tel_shared.lock().expect("tel").error = Some(e.to_string());
                        } else {
                            d.position_anchor_ms = ms;
                            d.rendered_frames_since_anchor = 0;
                            d.resampler.reset();
                            d.silence_skipper.reset();
                            d.eof = false;
                            ring.lock().expect("ring").samples.clear();
                            tel_shared.lock().expect("tel").position_ms = ms;
                        }
                    }
                }
                PlayerCommand::Load { spec, autoplay } => {
                    {
                        let mut g = ring.lock().expect("ring");
                        g.samples.clear();
                        g.paused = !autoplay;
                        g.eof_reached = false;
                    }
                    incoming = None;
                    crossfade_started_at = None;
                    match open_decoder_for_spec(&spec) {
                        Ok(mut dec) => {
                            if spec.start_position_ms > 0 {
                                let _ = dec.seek_ms(spec.start_position_ms);
                            }
                            let out_rate = output.as_ref().map(|o| o.sample_rate).unwrap_or(48_000);
                            let in_rate = dec.sample_rate;
                            let ch = dec.channels;
                            let dur = dec.duration_ms.or(spec.duration_ms_hint).unwrap_or(0);
                            if let Ok(resampler) = AudioResampler::new(in_rate, out_rate, ch) {
                                eq = Some(ParametricEqualizer::new(
                                    out_rate,
                                    output.as_ref().map(|o| o.channels).unwrap_or(ch),
                                ));
                                let id = spec.id.clone();
                                let start_ms = spec.start_position_ms;
                                primary = Some(ActiveDeck {
                                    spec,
                                    decoder: dec,
                                    resampler,
                                    silence_skipper: PcmSilenceSkipper::new(in_rate, ch),
                                    position_anchor_ms: start_ms,
                                    rendered_frames_since_anchor: 0,
                                    eof: false,
                                });
                                let mut t = tel_shared.lock().expect("tel");
                                t.track_id = Some(id);
                                t.duration_ms = dur;
                                t.position_ms = start_ms;
                                t.is_playing = autoplay;
                                t.is_completed = false;
                                t.error = None;
                            }
                        }
                        Err(e) => {
                            primary = None;
                            let mut t = tel_shared.lock().expect("tel");
                            t.error = Some(e.to_string());
                            t.is_playing = false;
                        }
                    }
                }
                PlayerCommand::CrossfadeTo { spec, duration_ms } => {
                    if primary.is_none() || duration_ms <= 0 {
                        let _ = open_decoder_for_spec(&spec);
                        continue;
                    }
                    if let Ok(dec) = open_decoder_for_spec(&spec) {
                        let out_rate = output.as_ref().map(|o| o.sample_rate).unwrap_or(48_000);
                        let in_rate = dec.sample_rate;
                        let ch = dec.channels;
                        if let Ok(resampler) = AudioResampler::new(in_rate, out_rate, ch) {
                            incoming = Some(ActiveDeck {
                                spec,
                                decoder: dec,
                                resampler,
                                silence_skipper: PcmSilenceSkipper::new(in_rate, ch),
                                position_anchor_ms: 0,
                                rendered_frames_since_anchor: 0,
                                eof: false,
                            });
                            crossfade_started_at = Some(Instant::now());
                            crossfade_duration_ms = duration_ms;
                        }
                    }
                }
            }
        }

        if device_lost.swap(false, Ordering::AcqRel) {
            output = open_wasapi_output(
                preferred_device.as_deref(),
                Arc::clone(&ring),
                Arc::clone(&device_lost),
                Arc::clone(&played_frames),
            )
            .ok();
        }

        let (ring_len, ring_paused, ring_max) = {
            let g = ring.lock().expect("ring");
            (g.samples.len(), g.paused, g.max_samples)
        };

        let Some(ref mut deck) = primary else {
            thread::sleep(Duration::from_millis(12));
            continue;
        };

        if ring_paused || ring_len > (ring_max * 3) / 4 {
            let levels = spectrum.levels();
            let mut t = tel_shared.lock().expect("tel");
            t.spectrum_levels = levels;
            if let Some(ref eq_ref) = eq {
                t.gain_reduction_db = eq_ref.gain_reduction_db as f32;
            }
            thread::sleep(Duration::from_millis(8));
            continue;
        }

        let out_rate = output.as_ref().map(|o| o.sample_rate).unwrap_or(48_000);
        let out_ch = output.as_ref().map(|o| o.channels).unwrap_or(2);
        let (
            cfg,
            norm_enabled,
            loudness_lvl,
            skip_silence,
            skip_instant,
            speed,
            pitch,
            volume,
            sleep_gain,
        ) = {
            let g = dsp_shared.lock().expect("dsp");
            (
                g.eq_config.clone(),
                g.normalization_enabled,
                g.loudness_level,
                g.skip_silence,
                g.skip_silence_instant,
                g.speed,
                g.pitch,
                g.volume,
                g.sleep_timer_gain,
            )
        };

        if cfg != last_eq_config
            && let Some(ref mut equalizer) = eq
        {
            equalizer.update_profile(cfg.profile.as_ref());
            last_eq_config = cfg.clone();
        }
        let _ = deck.resampler.set_params(speed, pitch);

        let decoded_chunk = decode_deck_chunk(deck, skip_silence, skip_instant);
        match decoded_chunk {
            Ok(Some(mut samples_out)) => {
                let norm_gain = playback_normalization_gain(
                    deck.spec.loudness_db,
                    norm_enabled,
                    loudness_lvl,
                    deck.spec.perceptual_loudness_db,
                );
                let mut total_gain = playback_output_gain(volume, sleep_gain, 1.0, norm_gain);

                if let (Some(inc), Some(started)) = (&mut incoming, crossfade_started_at) {
                    let elapsed_ms = started.elapsed().as_millis() as i64;
                    let progress =
                        (elapsed_ms as f32 / crossfade_duration_ms.max(1) as f32).clamp(0.0, 1.0);
                    let (out_g, in_g) = playback_crossfade_gains(progress);
                    total_gain = playback_output_gain(volume, sleep_gain, out_g, norm_gain);
                    if let Ok(Some(inc_samples)) =
                        decode_deck_chunk(inc, skip_silence, skip_instant)
                    {
                        let inc_norm = playback_normalization_gain(
                            inc.spec.loudness_db,
                            norm_enabled,
                            loudness_lvl,
                            inc.spec.perceptual_loudness_db,
                        );
                        let inc_total = playback_output_gain(volume, sleep_gain, in_g, inc_norm);
                        let aligned = adapt_channels(&inc_samples, inc.decoder.channels, out_ch);
                        for i in 0..samples_out.len().min(aligned.len()) {
                            samples_out[i] = samples_out[i] * total_gain + aligned[i] * inc_total;
                        }
                    } else {
                        for s in &mut samples_out {
                            *s *= total_gain;
                        }
                    }
                    if progress >= 1.0 {
                        primary = incoming.take();
                        crossfade_started_at = None;
                        if let Some(ref new_p) = primary {
                            let mut t = tel_shared.lock().expect("tel");
                            t.track_id = Some(new_p.spec.id.clone());
                            t.position_ms = 0;
                            t.duration_ms = new_p
                                .decoder
                                .duration_ms
                                .or(new_p.spec.duration_ms_hint)
                                .unwrap_or(0);
                        }
                        continue;
                    }
                } else {
                    for s in &mut samples_out {
                        *s *= total_gain;
                    }
                }

                let mut channel_adapted =
                    adapt_channels(&samples_out, deck.decoder.channels, out_ch);
                if let Some(ref mut equalizer) = eq {
                    let boost_db = cfg.preamp_db.clamp(
                        crate::dsp::MIN_AUDIO_PREAMP_DB,
                        crate::dsp::MAX_AUDIO_BOOST_DB,
                    );
                    equalizer.process_pcm_f32(&mut channel_adapted, boost_db);
                    spectrum.accept_f32(
                        &channel_adapted,
                        out_ch,
                        out_rate,
                        equalizer.gain_reduction_db as f32,
                    );
                }

                deck.rendered_frames_since_anchor += (channel_adapted.len() / out_ch) as i64;
                let elapsed_ms = (deck.rendered_frames_since_anchor * 1000) / i64::from(out_rate);
                let pos_ms = deck.position_anchor_ms + (elapsed_ms as f32 * speed) as i64;

                if deck.silence_skipper.is_long_silence()
                    && let Some(target_ms) = instant_silence_seek_target(
                        pos_ms,
                        deck.decoder
                            .duration_ms
                            .or(deck.spec.duration_ms_hint)
                            .unwrap_or(0),
                    )
                    && deck.decoder.seek_ms(target_ms).is_ok()
                {
                    deck.position_anchor_ms = target_ms;
                    deck.rendered_frames_since_anchor = 0;
                    deck.silence_skipper.reset();
                }

                ring.lock().expect("ring").samples.extend(channel_adapted);

                let levels = spectrum.levels();
                let mut t = tel_shared.lock().expect("tel");
                t.position_ms = pos_ms;
                t.spectrum_levels = levels;
                if let Some(ref eq_ref) = eq {
                    t.gain_reduction_db = eq_ref.gain_reduction_db as f32;
                }
            }
            Ok(None) => {
                if let Some(next_deck) = incoming.take() {
                    primary = Some(next_deck);
                    crossfade_started_at = None;
                } else {
                    deck.eof = true;
                    let remaining_empty = ring.lock().expect("ring").samples.is_empty();
                    if remaining_empty {
                        {
                            let mut t = tel_shared.lock().expect("tel");
                            t.is_completed = true;
                            t.is_playing = false;
                        }
                        primary = None;
                        if let Some(ref waker) = *completion_waker.lock().expect("waker") {
                            waker();
                        }
                    } else {
                        thread::sleep(Duration::from_millis(20));
                    }
                }
            }
            Err(e) => {
                let mut t = tel_shared.lock().expect("tel");
                t.error = Some(e.to_string());
                t.is_playing = false;
                primary = None;
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
fn decode_deck_chunk(
    deck: &mut ActiveDeck,
    skip_silence: bool,
    skip_instant: bool,
) -> Result<Option<Vec<f32>>> {
    if deck.eof {
        return Ok(None);
    }
    let Some(raw) = deck.decoder.next_pcm_f32()? else {
        deck.eof = true;
        return Ok(None);
    };
    let processed_in: Vec<f32> = if skip_silence {
        let i16_buf: Vec<i16> = raw
            .iter()
            .map(|&s| (s * 32768.0).clamp(-32768.0, 32767.0) as i16)
            .collect();
        let skipped = deck.silence_skipper.process(&i16_buf, true, skip_instant);
        skipped
            .into_iter()
            .map(|s| f32::from(s) / 32768.0)
            .collect()
    } else {
        raw
    };
    if processed_in.is_empty() {
        return Ok(Some(Vec::new()));
    }
    deck.resampler.process(&processed_in).map(Some)
}

#[cfg(not(target_os = "android"))]
fn adapt_channels(input: &[f32], in_ch: usize, out_ch: usize) -> Vec<f32> {
    if in_ch == out_ch {
        return input.to_vec();
    }
    if in_ch == 0 || out_ch == 0 {
        return Vec::new();
    }
    let frames = input.len() / in_ch;
    let mut out = Vec::with_capacity(frames * out_ch);
    for f in 0..frames {
        let base = f * in_ch;
        if in_ch == 1 {
            let s = input[base];
            for _ in 0..out_ch {
                out.push(s);
            }
        } else {
            let l = input[base];
            let r = input[base + 1];
            out.push(l);
            if out_ch > 1 {
                out.push(r);
            }
            for _ in 2..out_ch {
                out.push((l + r) * 0.5);
            }
        }
    }
    out
}

/// Captures 16 kHz mono i16 PCM from the default WASAPI input device (mic) or loopback for Song Recognition.
#[cfg(not(target_os = "android"))]
pub fn capture_pcm16_16khz(duration: Duration) -> Result<Vec<i16>> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| MediaError::Device("No microphone input device available".into()))?;
    let cfg = device
        .default_input_config()
        .map_err(|e| MediaError::Device(e.to_string()))?;
    let rate = cfg.sample_rate();
    let ch = usize::from(cfg.channels()).max(1);
    let captured = Arc::new(Mutex::new(Vec::<i16>::new()));
    let cap_clone = Arc::clone(&captured);

    let stream = match cfg.sample_format() {
        SampleFormat::F32 => device
            .build_input_stream(
                cfg.config(),
                move |data: &[f32], _| {
                    if let Ok(mut g) = cap_clone.lock() {
                        for frame in data.chunks_exact(ch) {
                            let mono = frame.iter().copied().sum::<f32>() / ch as f32;
                            g.push((mono * 32768.0).clamp(-32768.0, 32767.0) as i16);
                        }
                    }
                },
                |err| tracing::warn!("Input stream error: {err}"),
                None,
            )
            .map_err(|e| MediaError::Device(e.to_string()))?,
        SampleFormat::I16 => device
            .build_input_stream(
                cfg.config(),
                move |data: &[i16], _| {
                    if let Ok(mut g) = cap_clone.lock() {
                        for frame in data.chunks_exact(ch) {
                            let mono: i32 = frame.iter().map(|&s| i32::from(s)).sum();
                            g.push((mono / ch as i32) as i16);
                        }
                    }
                },
                |err| tracing::warn!("Input stream error: {err}"),
                None,
            )
            .map_err(|e| MediaError::Device(e.to_string()))?,
        other => {
            return Err(MediaError::Device(format!(
                "Unsupported input format {other:?}"
            )));
        }
    };

    stream
        .play()
        .map_err(|e| MediaError::Device(e.to_string()))?;
    thread::sleep(duration);
    drop(stream);

    let raw_mono = captured.lock().expect("cap").clone();
    Ok(crate::shazam::resample_pcm16_to_16khz(&raw_mono, 1, rate))
}

#[cfg(target_os = "android")]
pub fn capture_pcm16_16khz(_duration: Duration) -> Result<Vec<i16>> {
    Err(MediaError::Device(
        "Use Android AudioRecord mic capture for Song Recognition".into(),
    ))
}

/// Checks if a file or directory path exists on Windows media libraries.
pub fn is_local_audio_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "flac" | "ogg" | "opus" | "m4a" | "aac" | "wav" | "webm" | "wma"
    )
}

pub fn shared_active_sample_rate() -> u32 {
    static SAMPLE_RATE: AtomicU32 = AtomicU32::new(48_000);
    SAMPLE_RATE.load(Ordering::Relaxed)
}
