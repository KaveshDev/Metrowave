use std::collections::VecDeque;
use std::f64::consts::PI;

use metrolist_innertube::SongItem;
use metrolist_settings::LoudnessLevel;
use reqwest::Client;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, FixedAsync, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};
use serde::{Deserialize, Serialize};

use crate::error::{MediaError, Result};

pub const MIN_AUDIO_PREAMP_DB: f64 = -12.0;
pub const MAX_AUDIO_BOOST_DB: f64 = 12.0;
pub const MAX_EQUALIZER_BANDS: usize = 20;
pub const MIN_EQUALIZER_BAND_GAIN_DB: f64 = -30.0;
pub const MAX_EQUALIZER_BAND_GAIN_DB: f64 = 30.0;
pub const MIN_EQUALIZER_FREQUENCY: f64 = 20.0;
pub const MAX_EQUALIZER_FREQUENCY: f64 = 20_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterType {
    PK,
    LSC,
    HSC,
    LPQ,
    HPQ,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParametricEqBand {
    pub frequency: f64,
    pub gain: f64,
    #[serde(default = "default_q")]
    pub q: f64,
    #[serde(rename = "filterType", default = "default_pk")]
    pub filter_type: FilterType,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_q() -> f64 {
    1.41
}
fn default_pk() -> FilterType {
    FilterType::PK
}
fn default_true() -> bool {
    true
}

impl ParametricEqBand {
    pub fn supports_gain(&self) -> bool {
        matches!(
            self.filter_type,
            FilterType::PK | FilterType::LSC | FilterType::HSC
        )
    }

    pub fn is_identity(&self) -> bool {
        !self.enabled
            || (self.gain == 0.0
                && matches!(
                    self.filter_type,
                    FilterType::PK | FilterType::LSC | FilterType::HSC
                ))
    }

    pub fn with_adjusted_gain(&self, gain: f64) -> Self {
        if !self.supports_gain() || gain.is_nan() || gain == self.gain {
            return self.clone();
        }
        let rounded = ((gain * 2.0).round() / 2.0)
            .clamp(MIN_EQUALIZER_BAND_GAIN_DB, MAX_EQUALIZER_BAND_GAIN_DB);
        let mut out = self.clone();
        out.gain = rounded;
        out
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqualizerProfile {
    pub id: String,
    pub name: String,
    pub bands: Vec<ParametricEqBand>,
    #[serde(default)]
    pub preamp: f64,
    #[serde(default = "default_unknown")]
    pub source: String,
    #[serde(default = "default_unknown")]
    pub rig: String,
    #[serde(rename = "addedTimestamp", default)]
    pub added_timestamp: i64,
    #[serde(rename = "outputGainDb", default)]
    pub output_gain_db: Option<f64>,
}

fn default_unknown() -> String {
    "unknown".into()
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct EqualizerConfiguration {
    pub profile: Option<EqualizerProfile>,
    pub preamp_db: f64,
}

impl EqualizerConfiguration {
    pub fn is_identity(&self) -> bool {
        self.preamp_db == 0.0
            && self.profile.as_ref().is_none_or(|p| {
                p.preamp == 0.0 && p.bands.iter().all(ParametricEqBand::is_identity)
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqualizerPreset {
    Flat,
    Commute,
    Bass,
    Treble,
    Vocal,
    Pop,
    Rock,
    Electronic,
    Acoustic,
    Loudness,
    VShape,
}

impl EqualizerPreset {
    pub const ALL: &'static [Self] = &[
        Self::Flat,
        Self::Commute,
        Self::Bass,
        Self::Treble,
        Self::Vocal,
        Self::Pop,
        Self::Rock,
        Self::Electronic,
        Self::Acoustic,
        Self::Loudness,
        Self::VShape,
    ];

    pub fn name_str(self) -> &'static str {
        match self {
            Self::Flat => "FLAT",
            Self::Commute => "COMMUTE",
            Self::Bass => "BASS",
            Self::Treble => "TREBLE",
            Self::Vocal => "VOCAL",
            Self::Pop => "POP",
            Self::Rock => "ROCK",
            Self::Electronic => "ELECTRONIC",
            Self::Acoustic => "ACOUSTIC",
            Self::Loudness => "LOUDNESS",
            Self::VShape => "V_SHAPE",
        }
    }

    pub fn profile_id(self) -> String {
        format!("preset_{}", self.name_str().to_ascii_lowercase())
    }

    pub fn gains(self) -> &'static [f64; 10] {
        match self {
            Self::Flat => &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            Self::Commute => &[-2.0, 0.0, 2.0, 1.5, 3.0, 4.0, 3.5, 2.5, 2.0, 1.5],
            Self::Bass => &[6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            Self::Treble => &[0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0],
            Self::Vocal => &[-3.0, -2.0, -1.0, 0.0, 2.0, 3.0, 3.0, 1.0, 0.0, -1.0],
            Self::Pop => &[1.5, 3.0, 3.5, 2.0, 0.0, -0.5, 1.0, 2.5, 3.5, 2.5],
            Self::Rock => &[4.0, 3.0, 1.0, -1.0, -2.0, -1.0, 1.0, 2.0, 3.0, 4.0],
            Self::Electronic => &[5.0, 4.5, 2.5, 0.0, -1.0, 1.0, 1.5, 3.0, 4.5, 4.0],
            Self::Acoustic => &[2.0, 2.5, 1.5, 0.0, 1.0, 2.0, 2.5, 2.5, 2.0, 1.5],
            Self::Loudness => &[4.5, 3.5, 1.5, 0.0, -0.5, 0.0, 1.0, 2.0, 3.5, 4.5],
            Self::VShape => &[5.0, 4.0, 2.0, 0.0, -2.0, -2.0, 0.0, 2.0, 4.0, 5.0],
        }
    }

    pub fn to_profile(self) -> EqualizerProfile {
        let mut bands =
            create_equalizer_bands(10, MIN_EQUALIZER_FREQUENCY, MAX_EQUALIZER_FREQUENCY);
        for (b, &g) in bands.iter_mut().zip(self.gains().iter()) {
            b.gain = g;
        }
        EqualizerProfile {
            id: self.profile_id(),
            name: self.name_str().replace('_', " "),
            bands,
            preamp: 0.0,
            source: "builtin".into(),
            rig: "builtin".into(),
            added_timestamp: 0,
            output_gain_db: None,
        }
    }
}

pub fn create_equalizer_bands(
    count: usize,
    min_frequency: f64,
    max_frequency: f64,
) -> Vec<ParametricEqBand> {
    let count = count.clamp(1, MAX_EQUALIZER_BANDS);
    let ratio = (max_frequency / min_frequency).powf(1.0 / count as f64);
    let q = ratio.sqrt() / (ratio - 1.0);
    (0..count)
        .map(|i| ParametricEqBand {
            frequency: min_frequency * ratio.powf(i as f64 + 0.5),
            gain: 0.0,
            q,
            filter_type: FilterType::PK,
            enabled: true,
        })
        .collect()
}

pub fn parse_parametric_eq(content: &str) -> Option<(f64, Vec<ParametricEqBand>)> {
    let clean = content.strip_prefix('\u{FEFF}').unwrap_or(content);
    let mut preamp = 0.0;
    let mut bands = Vec::new();
    for line in clean.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        let after = |key: &str| -> Option<f64> {
            let idx = tokens.iter().position(|t| t.eq_ignore_ascii_case(key))?;
            tokens.get(idx + 1)?.parse::<f64>().ok()
        };
        if tokens[0].eq_ignore_ascii_case("Preamp:") {
            preamp = tokens.get(1)?.parse::<f64>().ok()?;
        } else if tokens[0].to_ascii_lowercase().starts_with("filter") {
            if !tokens.iter().any(|t| t.eq_ignore_ascii_case("ON")) {
                continue;
            }
            let ftype = tokens
                .iter()
                .find_map(|t| match t.to_ascii_uppercase().as_str() {
                    "PK" | "PEQ" => Some(FilterType::PK),
                    "LS" | "LSC" => Some(FilterType::LSC),
                    "HS" | "HSC" => Some(FilterType::HSC),
                    "LP" | "LPQ" => Some(FilterType::LPQ),
                    "HP" | "HPQ" => Some(FilterType::HPQ),
                    _ => None,
                })?;
            let frequency = match after("Fc") {
                Some(f) => f,
                None => continue,
            };
            let gain = match after("Gain") {
                Some(g) => g,
                None if matches!(ftype, FilterType::LPQ | FilterType::HPQ) => 0.0,
                None => continue,
            };
            let q = after("Q").unwrap_or(0.707);
            bands.push(ParametricEqBand {
                frequency,
                gain,
                q,
                filter_type: ftype,
                enabled: true,
            });
        }
    }

    let valid = !bands.is_empty()
        && bands.len() <= MAX_EQUALIZER_BANDS
        && (-50.0..=50.0).contains(&preamp)
        && bands.iter().all(|b| {
            (1.0..=100_000.0).contains(&b.frequency)
                && (MIN_EQUALIZER_BAND_GAIN_DB..=MAX_EQUALIZER_BAND_GAIN_DB).contains(&b.gain)
                && b.q > 0.0
                && b.q <= 20.0
        });
    valid.then_some((preamp, bands))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoEqEntry {
    pub name: String,
    pub path: String,
    pub source: String,
    pub rig: String,
}

const AUTOEQ_INDEX_URL: &str =
    "https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results/INDEX.md";
const AUTOEQ_RESULTS_BASE: &str =
    "https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results/";

pub fn parse_autoeq_index(markdown: &str) -> Vec<AutoEqEntry> {
    let mut entries = Vec::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("- [") && !trimmed.starts_with("* [") {
            continue;
        }
        let Some(name_end) = trimmed.find("](") else {
            continue;
        };
        let name = trimmed[3..name_end].trim().to_string();
        let after_paren = &trimmed[name_end + 2..];
        let Some(url_end) = after_paren.find(')') else {
            continue;
        };
        let raw_path = after_paren[..url_end].trim();
        let path = raw_path.strip_prefix("./").unwrap_or(raw_path);
        let parts: Vec<&str> = path.split('/').collect();
        let source = parts.first().copied().unwrap_or("AutoEq").to_string();
        let rig = parts.get(1).copied().unwrap_or("Unknown").to_string();
        let decoded_name = urlencoding::decode(&name)
            .map(|s| s.into_owned())
            .unwrap_or(name);
        if !decoded_name.is_empty() && !path.is_empty() {
            entries.push(AutoEqEntry {
                name: decoded_name,
                path: path.to_string(),
                source,
                rig,
            });
        }
    }
    entries
}

pub async fn fetch_autoeq_index(http: &Client) -> Result<Vec<AutoEqEntry>> {
    let body = http.get(AUTOEQ_INDEX_URL).send().await?.text().await?;
    Ok(parse_autoeq_index(&body))
}

pub async fn fetch_autoeq_profile(http: &Client, entry: &AutoEqEntry) -> Result<EqualizerProfile> {
    let clean_path = entry.path.trim_start_matches('/');
    let encoded_segments: Vec<String> = clean_path
        .split('/')
        .map(|s| urlencoding::encode(s).into_owned())
        .collect();
    let encoded_name =
        urlencoding::encode(&format!("{} ParametricEQ.txt", entry.name)).into_owned();
    let url = format!(
        "{AUTOEQ_RESULTS_BASE}{}/{encoded_name}",
        encoded_segments.join("/")
    );
    let body = http.get(&url).send().await?.text().await?;
    let (preamp, bands) = parse_parametric_eq(&body).ok_or_else(|| {
        MediaError::Decode(format!(
            "Invalid AutoEq ParametricEQ file for {}",
            entry.name
        ))
    })?;
    Ok(EqualizerProfile {
        id: format!("autoeq:{}", entry.path),
        name: entry.name.clone(),
        bands,
        preamp,
        source: entry.source.clone(),
        rig: entry.rig.clone(),
        added_timestamp: 0,
        output_gain_db: Some(0.0),
    })
}

/// Parametric equalizer matching `ParametricEqualizer.kt` bit-for-bit on RBJ coefficients & lookahead limiter.
pub struct ParametricEqualizer {
    sample_rate: u32,
    channels: usize,
    coefficients: Vec<[f64; 5]>,
    state: Vec<Vec<[f64; 4]>>,
    active_filters: Vec<usize>,
    preamp_gain: f64,
    peak_envelope: f64,
    peak_hold_frames: usize,
    peak_hold_duration: usize,
    release_decay: f64,
    sustained_overload_ratio: f64,
    sustained_overload_alpha: f64,
    scratch: Vec<f64>,
    pub gain_reduction_db: f64,
}

const LIMITER_CEILING: f64 = 0.98;
const SOFT_CLIP_THRESHOLD: f64 = 0.88;
const SUSTAIN_DETECTION_SECONDS: f64 = 0.005;
const SUSTAINED_OVERLOAD_RATIO: f64 = 0.1;
const PEAK_HOLD_SECONDS: f64 = 0.03;
const LIMITER_RELEASE_SECONDS: f64 = 0.10;

impl ParametricEqualizer {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        let sr = sample_rate.max(1);
        let ch = channels.max(1);
        Self {
            sample_rate: sr,
            channels: ch,
            coefficients: Vec::new(),
            state: Vec::new(),
            active_filters: Vec::new(),
            preamp_gain: 1.0,
            peak_envelope: 0.0,
            peak_hold_frames: 0,
            peak_hold_duration: ((sr as f64) * PEAK_HOLD_SECONDS).round() as usize,
            release_decay: (-1.0 / (LIMITER_RELEASE_SECONDS * sr as f64).max(1.0)).exp(),
            sustained_overload_ratio: 0.0,
            sustained_overload_alpha: 1.0
                - (-1.0 / (SUSTAIN_DETECTION_SECONDS * sr as f64).max(1.0)).exp(),
            scratch: Vec::new(),
            gain_reduction_db: 0.0,
        }
    }

    pub fn update_profile(&mut self, profile: Option<&EqualizerProfile>) {
        let Some(p) = profile else {
            self.active_filters.clear();
            self.preamp_gain = 1.0;
            return;
        };
        let preamp_db = p.preamp.clamp(-50.0, 50.0);
        self.preamp_gain = 10.0f64.powf(preamp_db / 20.0);

        if self.coefficients.len() != p.bands.len() {
            self.coefficients
                .resize(p.bands.len(), [1.0, 0.0, 0.0, 0.0, 0.0]);
            self.state
                .resize_with(p.bands.len(), || vec![[0.0; 4]; self.channels]);
        }
        self.active_filters.clear();
        let nyquist = self.sample_rate as f64 / 2.0;
        for (i, band) in p.bands.iter().enumerate() {
            if band.is_identity()
                || band.frequency <= 0.0
                || band.frequency >= nyquist
                || band.q <= 0.0
            {
                continue;
            }
            self.coefficients[i] = biquad_coefficients(band, self.sample_rate as f64);
            self.active_filters.push(i);
        }
    }

    pub fn reset(&mut self) {
        for band_state in &mut self.state {
            band_state.fill([0.0; 4]);
        }
        self.peak_envelope = 0.0;
        self.peak_hold_frames = 0;
        self.sustained_overload_ratio = 0.0;
        self.gain_reduction_db = 0.0;
    }

    pub fn process_pcm_i16(&mut self, samples: &mut [i16], output_gain_db: f64) {
        if samples.is_empty() {
            return;
        }
        let output_gain =
            10.0f64.powf(output_gain_db.clamp(MIN_AUDIO_PREAMP_DB, MAX_AUDIO_BOOST_DB) / 20.0);
        let identity = self.active_filters.is_empty()
            && (self.preamp_gain - 1.0).abs() < f64::EPSILON
            && (output_gain - 1.0).abs() < f64::EPSILON;

        let n = samples.len();
        if self.scratch.len() < n {
            self.scratch.resize(n, 0.0);
        }
        for (dst, &src) in self.scratch[..n].iter_mut().zip(samples.iter()) {
            *dst = f64::from(src) / 32768.0;
        }
        self.filter_buffer(n);
        self.limit_frames(n, output_gain, identity);
        for (dst, &src) in samples.iter_mut().zip(self.scratch[..n].iter()) {
            *dst = (src * 32768.0).clamp(-32768.0, 32767.0).round() as i16;
        }
    }

    pub fn process_pcm_f32(&mut self, samples: &mut [f32], output_gain_db: f64) {
        if samples.is_empty() {
            return;
        }
        let output_gain =
            10.0f64.powf(output_gain_db.clamp(MIN_AUDIO_PREAMP_DB, MAX_AUDIO_BOOST_DB) / 20.0);
        let identity = self.active_filters.is_empty()
            && (self.preamp_gain - 1.0).abs() < f64::EPSILON
            && (output_gain - 1.0).abs() < f64::EPSILON;

        let n = samples.len();
        if self.scratch.len() < n {
            self.scratch.resize(n, 0.0);
        }
        for (dst, &src) in self.scratch[..n].iter_mut().zip(samples.iter()) {
            *dst = f64::from(src);
        }
        self.filter_buffer(n);
        self.limit_frames(n, output_gain, identity);
        for (dst, &src) in samples.iter_mut().zip(self.scratch[..n].iter()) {
            *dst = src.clamp(-1.0, 1.0) as f32;
        }
    }

    fn filter_buffer(&mut self, count: usize) {
        for &idx in &self.active_filters {
            let [b0, b1, b2, a1, a2] = self.coefficients[idx];
            let s = &mut self.state[idx];
            for (ch, ch_state) in s.iter_mut().enumerate().take(self.channels) {
                let [mut x1, mut x2, mut y1, mut y2] = *ch_state;
                let mut i = ch;
                while i < count {
                    let x = self.scratch[i];
                    let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
                    x2 = x1;
                    x1 = x;
                    y2 = y1;
                    y1 = y;
                    self.scratch[i] = y;
                    i += self.channels;
                }
                *ch_state = [x1, x2, y1, y2];
            }
        }
        if (self.preamp_gain - 1.0).abs() > f64::EPSILON {
            for x in &mut self.scratch[..count] {
                *x *= self.preamp_gain;
            }
        }
    }

    fn limit_frames(&mut self, count: usize, output_gain: f64, identity: bool) {
        let mut frame_start = 0;
        let mut last_gain = 1.0;
        while frame_start < count {
            let frame_end = (frame_start + self.channels).min(count);
            let mut raw_peak = 0.0f64;
            let mut saturated_peak = 0.0f64;
            for x in &mut self.scratch[frame_start..frame_end] {
                *x *= output_gain;
                raw_peak = raw_peak.max(x.abs());
                let sat = if identity {
                    saturate_overshoot(*x)
                } else {
                    soft_clip(*x)
                };
                saturated_peak = saturated_peak.max(sat.abs());
            }
            let overload_target = if raw_peak > 1.0 || (!identity && raw_peak > LIMITER_CEILING) {
                1.0
            } else {
                0.0
            };
            self.sustained_overload_ratio +=
                (overload_target - self.sustained_overload_ratio) * self.sustained_overload_alpha;
            let sustained = self.sustained_overload_ratio >= SUSTAINED_OVERLOAD_RATIO;
            let peak = if sustained { raw_peak } else { saturated_peak };
            let gain = if identity && !sustained {
                self.limiter_gain(LIMITER_CEILING, false)
            } else {
                self.limiter_gain(peak, true)
            };
            last_gain = gain;
            for x in &mut self.scratch[frame_start..frame_end] {
                let scaled = *x * gain;
                *x = if identity {
                    saturate_overshoot(scaled)
                } else {
                    soft_clip(scaled)
                };
            }
            frame_start = frame_end;
        }
        self.gain_reduction_db = -20.0 * last_gain.log10();
    }

    fn limiter_gain(&mut self, peak: f64, allow_attack: bool) -> f64 {
        if allow_attack && peak >= self.peak_envelope {
            self.peak_envelope = peak;
            self.peak_hold_frames = self.peak_hold_duration;
        } else if self.peak_hold_frames > 0 {
            self.peak_hold_frames -= 1;
        } else {
            self.peak_envelope = peak + (self.peak_envelope - peak) * self.release_decay;
        }
        if self.peak_envelope > LIMITER_CEILING {
            LIMITER_CEILING / self.peak_envelope
        } else {
            1.0
        }
    }
}

pub fn biquad_coefficients(band: &ParametricEqBand, sample_rate: f64) -> [f64; 5] {
    let a = 10.0f64.powf(band.gain / 40.0);
    let w = 2.0 * PI * band.frequency / sample_rate;
    let cos_w = w.cos();
    let alpha = w.sin() / (2.0 * band.q);
    let shelf = 2.0 * a.sqrt() * alpha;
    let (b, a_c) = match band.filter_type {
        FilterType::PK => (
            [1.0 + alpha * a, -2.0 * cos_w, 1.0 - alpha * a],
            [1.0 + alpha / a, -2.0 * cos_w, 1.0 - alpha / a],
        ),
        FilterType::LSC => (
            [
                a * ((a + 1.0) - (a - 1.0) * cos_w + shelf),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w),
                a * ((a + 1.0) - (a - 1.0) * cos_w - shelf),
            ],
            [
                (a + 1.0) + (a - 1.0) * cos_w + shelf,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos_w),
                (a + 1.0) + (a - 1.0) * cos_w - shelf,
            ],
        ),
        FilterType::HSC => (
            [
                a * ((a + 1.0) + (a - 1.0) * cos_w + shelf),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w),
                a * ((a + 1.0) + (a - 1.0) * cos_w - shelf),
            ],
            [
                (a + 1.0) - (a - 1.0) * cos_w + shelf,
                2.0 * ((a - 1.0) - (a + 1.0) * cos_w),
                (a + 1.0) - (a - 1.0) * cos_w - shelf,
            ],
        ),
        FilterType::LPQ => (
            [(1.0 - cos_w) / 2.0, 1.0 - cos_w, (1.0 - cos_w) / 2.0],
            [1.0 + alpha, -2.0 * cos_w, 1.0 - alpha],
        ),
        FilterType::HPQ => (
            [(1.0 + cos_w) / 2.0, -(1.0 + cos_w), (1.0 + cos_w) / 2.0],
            [1.0 + alpha, -2.0 * cos_w, 1.0 - alpha],
        ),
    };
    let a0 = a_c[0];
    [b[0] / a0, b[1] / a0, b[2] / a0, a_c[1] / a0, a_c[2] / a0]
}

/// Evaluates combined EQ frequency response magnitude in dB at a given Hz (for UI curve plotting).
pub fn evaluate_eq_response_db(profile: &EqualizerProfile, freq_hz: f64, sample_rate: f64) -> f64 {
    let w = 2.0 * PI * freq_hz / sample_rate;
    let cos_w = w.cos();
    let cos_2w = (2.0 * w).cos();
    let sin_w = w.sin();
    let sin_2w = (2.0 * w).sin();
    let mut mag_sq = 1.0;
    for band in &profile.bands {
        if band.is_identity()
            || band.frequency <= 0.0
            || band.frequency >= sample_rate * 0.5
            || band.q <= 0.0
        {
            continue;
        }
        let [b0, b1, b2, a1, a2] = biquad_coefficients(band, sample_rate);
        let num_re = b0 + b1 * cos_w + b2 * cos_2w;
        let num_im = -(b1 * sin_w + b2 * sin_2w);
        let den_re = 1.0 + a1 * cos_w + a2 * cos_2w;
        let den_im = -(a1 * sin_w + a2 * sin_2w);
        let denom = den_re * den_re + den_im * den_im;
        if denom > 1e-18 {
            mag_sq *= (num_re * num_re + num_im * num_im) / denom;
        }
    }
    profile.preamp + 10.0 * mag_sq.max(1e-18).log10()
}

fn soft_clip(sample: f64) -> f64 {
    let mag = sample.abs();
    if mag <= SOFT_CLIP_THRESHOLD {
        return sample;
    }
    let range = 1.0 - SOFT_CLIP_THRESHOLD;
    let compressed = SOFT_CLIP_THRESHOLD + range * ((mag - SOFT_CLIP_THRESHOLD) / range).tanh();
    if sample < 0.0 {
        -compressed
    } else {
        compressed
    }
}

fn saturate_overshoot(sample: f64) -> f64 {
    let mag = sample.abs();
    if mag <= 1.0 {
        return sample;
    }
    let headroom = 1.0 - LIMITER_CEILING;
    let compressed = 1.0 + headroom * (1.0 - (-(mag - 1.0) / headroom).exp());
    if sample < 0.0 {
        -compressed
    } else {
        compressed
    }
}

pub const SPECTRUM_CENTERS: [f64; 18] = [
    45.0, 63.0, 90.0, 125.0, 180.0, 250.0, 355.0, 500.0, 710.0, 1000.0, 1400.0, 2000.0, 2800.0,
    4000.0, 5600.0, 8000.0, 11000.0, 15000.0,
];
const SPECTRUM_FRAME_SIZE: usize = 2048;

pub struct AudioSpectrumMeter {
    window: Vec<f64>,
    frame: Vec<f64>,
    sample_rate: u32,
    frame_channels: usize,
    frame_pos: usize,
    frame_ready: bool,
    levels: [f32; 18],
    pub gain_reduction_db: f32,
}

impl Default for AudioSpectrumMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioSpectrumMeter {
    pub fn new() -> Self {
        let window = (0..SPECTRUM_FRAME_SIZE)
            .map(|n| 0.5 - 0.5 * (2.0 * PI * n as f64 / (SPECTRUM_FRAME_SIZE - 1) as f64).cos())
            .collect();
        Self {
            window,
            frame: vec![0.0; SPECTRUM_FRAME_SIZE * 8],
            sample_rate: 48_000,
            frame_channels: 1,
            frame_pos: 0,
            frame_ready: false,
            levels: [0.0; 18],
            gain_reduction_db: 0.0,
        }
    }

    pub fn accept_f32(
        &mut self,
        samples: &[f32],
        channels: usize,
        rate: u32,
        gain_reduction_db: f32,
    ) {
        if channels == 0 || rate == 0 {
            return;
        }
        self.gain_reduction_db = gain_reduction_db;
        let captured_ch = if channels > 8 { 1 } else { channels };
        if self.sample_rate != rate || self.frame_channels != captured_ch {
            self.sample_rate = rate;
            self.frame_channels = captured_ch;
            self.frame_pos = 0;
            self.frame_ready = false;
        }
        let mut i = 0;
        while i + channels <= samples.len() && !self.frame_ready {
            if channels <= 8 {
                for ch in 0..channels {
                    self.frame[ch * SPECTRUM_FRAME_SIZE + self.frame_pos] =
                        f64::from(samples[i + ch]);
                }
            } else {
                let mut mono = 0.0;
                for ch in 0..channels {
                    mono += f64::from(samples[i + ch]);
                }
                self.frame[self.frame_pos] = mono / channels as f64;
            }
            self.frame_pos += 1;
            i += channels;
            if self.frame_pos == SPECTRUM_FRAME_SIZE {
                self.frame_ready = true;
            }
        }
    }

    pub fn levels(&mut self) -> [f32; 18] {
        if !self.frame_ready {
            for lvl in &mut self.levels {
                *lvl *= 0.98;
            }
            return self.levels;
        }
        self.frame_pos = 0;
        self.frame_ready = false;
        let rate = self.sample_rate as f64;
        let mut next = [0.0f32; 18];
        for (band, &freq) in SPECTRUM_CENTERS.iter().enumerate() {
            if freq >= rate / 2.0 {
                continue;
            }
            let coeff = 2.0 * (2.0 * PI * freq / rate).cos();
            let mut power = 0.0;
            for ch in 0..self.frame_channels {
                let mut prev = 0.0;
                let mut prev2 = 0.0;
                let ch_offset = ch * SPECTRUM_FRAME_SIZE;
                for n in 0..SPECTRUM_FRAME_SIZE {
                    let val = self.frame[ch_offset + n] * self.window[n] + coeff * prev - prev2;
                    prev2 = prev;
                    prev = val;
                }
                power += (prev * prev + prev2 * prev2 - coeff * prev * prev2).max(0.0);
            }
            let mag =
                2.0 * (power / self.frame_channels as f64).sqrt() / SPECTRUM_FRAME_SIZE as f64;
            let level = ((20.0 * mag.max(1e-6).log10() + 60.0) / 60.0).clamp(0.0, 1.0);
            next[band] = level as f32;
        }
        for i in 0..18 {
            let smoothing = if next[i] > self.levels[i] { 0.65 } else { 0.88 };
            self.levels[i] = self.levels[i] * smoothing + next[i] * (1.0 - smoothing);
        }
        self.levels
    }

    pub fn reset(&mut self) {
        self.frame_pos = 0;
        self.frame_ready = false;
        self.gain_reduction_db = 0.0;
        self.frame_channels = 1;
        self.levels = [0.0; 18];
    }
}

pub struct InstantSilenceDetector {
    sample_rate: u32,
    silent_frames: u64,
}

impl InstantSilenceDetector {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(1),
            silent_frames: 0,
        }
    }

    pub fn is_silent(&self) -> bool {
        self.silent_frames >= u64::from(self.sample_rate) * 2
    }

    pub fn frame(&mut self, peak_i16: i32) {
        if peak_i16 < 256 {
            self.silent_frames += 1;
        } else {
            self.silent_frames = 0;
        }
    }

    pub fn reset(&mut self) {
        self.silent_frames = 0;
    }
}

pub fn instant_silence_seek_target(position_ms: i64, duration_ms: i64) -> Option<i64> {
    if duration_ms <= 15_000 {
        return None;
    }
    let target = (position_ms + 15_000).min(duration_ms - 500);
    (target > position_ms).then_some(target)
}

/// PCM silence skipper matching `PcmSilenceSkipper.kt` (-50 dB threshold, 0.5s buffer, max 2s kept).
pub struct PcmSilenceSkipper {
    sample_rate: usize,
    channels: usize,
    pending: Vec<i16>,
    silence_threshold: i32,
    retained_frames: usize,
    pub output_frames: u64,
    instant_detector: InstantSilenceDetector,
    pub total_skipped_frames: u64,
}

impl PcmSilenceSkipper {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        let sr = (sample_rate as usize).max(1);
        let ch = channels.max(1);
        let threshold = (f64::from(i16::MAX) * 10.0f64.powf(-50.0 / 20.0)) as i32;
        Self {
            sample_rate: sr,
            channels: ch,
            pending: Vec::with_capacity((sr / 2).max(1) * ch),
            silence_threshold: threshold,
            retained_frames: 0,
            output_frames: 0,
            instant_detector: InstantSilenceDetector::new(sr as u32),
            total_skipped_frames: 0,
        }
    }

    pub fn is_long_silence(&self) -> bool {
        self.instant_detector.is_silent()
    }

    pub fn process(&mut self, samples: &[i16], enabled: bool, instant: bool) -> Vec<i16> {
        let max_pending_samples = (self.sample_rate / 2).max(1) * self.channels;
        if !enabled {
            let mut out = if self.pending.is_empty() {
                samples.to_vec()
            } else {
                let mut v = std::mem::take(&mut self.pending);
                v.extend_from_slice(samples);
                v
            };
            self.retained_frames = 0;
            self.instant_detector.reset();
            self.output_frames += (out.len() / self.channels) as u64;
            let _ = &mut out;
            return out;
        }

        let mut out = Vec::with_capacity(samples.len());
        let mut audible_start: Option<usize> = None;

        for frame_start in (0..samples.len()).step_by(self.channels) {
            let mut peak = 0i32;
            for ch in 0..self.channels {
                if let Some(&s) = samples.get(frame_start + ch) {
                    peak = peak.max(i32::from(s).abs());
                }
            }
            if instant {
                self.instant_detector.frame(peak);
            } else {
                self.instant_detector.reset();
            }

            if peak <= self.silence_threshold {
                if let Some(start) = audible_start.take() {
                    let slice = &samples[start..frame_start];
                    out.extend_from_slice(slice);
                    self.output_frames += (slice.len() / self.channels) as u64;
                }
                self.pending
                    .extend_from_slice(&samples[frame_start..frame_start + self.channels]);
                if self.pending.len() >= max_pending_samples {
                    let frames = self.pending.len() / self.channels;
                    let max_ret = (self.sample_rate * 2).saturating_sub(self.retained_frames);
                    let keep = (frames / 5).min(max_ret);
                    out.extend_from_slice(&self.pending[..keep * self.channels]);
                    self.output_frames += keep as u64;
                    self.retained_frames += keep;
                    self.total_skipped_frames += (frames - keep) as u64;
                    self.pending.clear();
                }
            } else {
                if !self.pending.is_empty() {
                    let pending = std::mem::take(&mut self.pending);
                    self.output_frames += (pending.len() / self.channels) as u64;
                    out.extend(pending);
                }
                self.retained_frames = 0;
                if audible_start.is_none() {
                    audible_start = Some(frame_start);
                }
            }
        }
        if let Some(start) = audible_start {
            let slice = &samples[start..];
            out.extend_from_slice(slice);
            self.output_frames += (slice.len() / self.channels) as u64;
        }
        out
    }

    pub fn drain(&mut self) -> Vec<i16> {
        let pending = std::mem::take(&mut self.pending);
        self.output_frames += (pending.len() / self.channels) as u64;
        pending
    }

    pub fn reset(&mut self) {
        self.pending.clear();
        self.retained_frames = 0;
        self.output_frames = 0;
        self.instant_detector.reset();
    }
}

pub fn normalization_boost_pcm16(sample: i16, gain: f32) -> i16 {
    if gain <= 1.0 {
        return sample;
    }
    let boosted = (f64::from(sample) / 32768.0) * f64::from(gain);
    let mag = boosted.abs();
    let limited = if mag <= 0.9 {
        boosted
    } else {
        boosted.signum() * (0.9 + 0.1 * ((mag - 0.9) / 0.1).tanh())
    };
    (limited * 32768.0).clamp(-32768.0, 32767.0) as i16
}

pub fn playback_normalization_gain(
    loudness_db: Option<f64>,
    enabled: bool,
    level: LoudnessLevel,
    perceptual_loudness_db: Option<f64>,
) -> f32 {
    if !enabled {
        return 1.0;
    }
    let measured = perceptual_loudness_db
        .filter(|v| v.is_finite())
        .or_else(|| {
            loudness_db
                .filter(|v| v.is_finite())
                .map(|l| l + f64::from(LoudnessLevel::AGGRESSIVE.target_lufs()))
        });
    let Some(lufs) = measured else {
        return 1.0;
    };
    let gain_mb = ((f64::from(level.target_lufs()) - lufs) * 100.0) as i32;
    let clamped_mb = gain_mb.clamp(-1500, 300);
    10.0f64.powf(f64::from(clamped_mb) / 2000.0) as f32
}

pub fn playback_crossfade_gains(progress: f32) -> (f32, f32) {
    if !progress.is_finite() || progress <= 0.0 {
        return (1.0, 0.0);
    }
    if progress >= 1.0 {
        return (0.0, 1.0);
    }
    let t = progress.clamp(0.0, 1.0);
    let shaped = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    ((1.0 - shaped).max(0.0), shaped.min(1.0f32.next_down()))
}

pub fn songs_share_album(first: Option<&SongItem>, second: Option<&SongItem>) -> bool {
    let (Some(a), Some(b)) = (first, second) else {
        return false;
    };
    let (Some(aa), Some(ba)) = (&a.album, &b.album) else {
        return false;
    };
    if aa.id.as_deref().is_some_and(|s| !s.is_empty())
        || ba.id.as_deref().is_some_and(|s| !s.is_empty())
    {
        return aa.id.as_deref().is_some_and(|s| !s.is_empty()) && aa.id == ba.id;
    }
    !aa.name.trim().is_empty()
        && aa.name == ba.name
        && !a.artists.is_empty()
        && a.artists
            .iter()
            .map(|ar| {
                ar.id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&ar.name)
            })
            .collect::<Vec<_>>()
            == b.artists
                .iter()
                .map(|ar| {
                    ar.id
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&ar.name)
                })
                .collect::<Vec<_>>()
}

pub fn playback_crossfade_duration_ms(
    enabled: bool,
    preserve_same_album_gapless: bool,
    same_album: bool,
    configured_duration_ms: i64,
    outgoing_duration_ms: i64,
    incoming_duration_ms: i64,
) -> i64 {
    if !enabled || (preserve_same_album_gapless && same_album) {
        return 0;
    }
    configured_duration_ms
        .clamp(0, 15_000)
        .min(outgoing_duration_ms.max(0))
        .min(incoming_duration_ms.max(0))
}

pub fn playback_output_gain(
    requested_volume: f32,
    sleep_timer_gain: f32,
    transition_gain: f32,
    normalization_gain: f32,
) -> f32 {
    (requested_volume.clamp(0.0, 1.0) * normalization_gain.max(0.0)).min(1.0)
        * sleep_timer_gain.clamp(0.0, 1.0)
        * transition_gain.clamp(0.0, 1.0)
}

#[derive(Debug, Clone)]
pub struct PlaybackCrossfadeState {
    pub next_song_id: String,
    pub progress: f32,
    pub position_ms: i64,
    pub duration_ms: i64,
}

/// Real-time sample-rate converter using `rubato::Async::<f32>` sinc interpolation plus optional WSOLA tempo.
pub struct AudioResampler {
    in_rate: u32,
    out_rate: u32,
    channels: usize,
    pitch: f32,
    speed: f32,
    resampler: Option<Async<f32>>,
    pending_in: Vec<f32>,
    tempo_queue: VecDeque<f32>,
}

impl AudioResampler {
    pub fn new(in_rate: u32, out_rate: u32, channels: usize) -> Result<Self> {
        let mut r = Self {
            in_rate: in_rate.max(1),
            out_rate: out_rate.max(1),
            channels: channels.max(1),
            pitch: 1.0,
            speed: 1.0,
            resampler: None,
            pending_in: Vec::new(),
            tempo_queue: VecDeque::new(),
        };
        r.rebuild_resampler()?;
        Ok(r)
    }

    pub fn set_params(&mut self, speed: f32, pitch: f32) -> Result<()> {
        let clamped_speed = speed.clamp(0.25, 4.0);
        let clamped_pitch = pitch.clamp(0.5, 2.0);
        if (clamped_pitch - self.pitch).abs() > 0.001 || (clamped_speed - self.speed).abs() > 0.001
        {
            self.speed = clamped_speed;
            self.pitch = clamped_pitch;
            self.rebuild_resampler()?;
        }
        Ok(())
    }

    fn rebuild_resampler(&mut self) -> Result<()> {
        let effective_in = f64::from(self.in_rate) * f64::from(self.pitch);
        let ratio = f64::from(self.out_rate) / effective_in;
        if (ratio - 1.0).abs() < 1e-4 {
            self.resampler = None;
            return Ok(());
        }
        let params = SincInterpolationParameters {
            sinc_len: 128,
            f_cutoff: Some(0.95),
            interpolation: SincInterpolationType::Cubic,
            oversampling_factor: 128,
            window: WindowFunction::BlackmanHarris2,
        };
        let resampler =
            Async::<f32>::new_sinc(ratio, 4.0, &params, 512, self.channels, FixedAsync::Input)
                .map_err(|e| MediaError::Resample(e.to_string()))?;
        self.resampler = Some(resampler);
        Ok(())
    }

    pub fn reset(&mut self) {
        self.pending_in.clear();
        self.tempo_queue.clear();
        if let Some(ref mut r) = self.resampler {
            r.reset();
        }
    }

    /// Processes interleaved `f32` audio at `in_rate` into output audio at `out_rate` applying speed & pitch.
    pub fn process(&mut self, input: &[f32]) -> Result<Vec<f32>> {
        if input.is_empty() {
            return Ok(Vec::new());
        }
        // Step 1: if tempo * pitch != 1.0, apply WSOLA time-stretch at factor `tempo = speed / pitch`.
        // Because resampling by 1/pitch scales both speed and pitch by `pitch`, pre-stretching by `speed / pitch`
        // keeps speed exact while isolating pitch.
        let tempo = self.speed / self.pitch;
        let stretched: Vec<f32> = if (tempo - 1.0).abs() < 0.01 {
            input.to_vec()
        } else {
            self.apply_wsola(input, tempo)
        };

        let Some(ref mut resampler) = self.resampler else {
            return Ok(stretched);
        };

        self.pending_in.extend_from_slice(&stretched);
        let needed = resampler.input_frames_next();
        let ch = self.channels;
        let mut out = Vec::new();

        while self.pending_in.len() / ch >= needed {
            let chunk_samples = needed * ch;
            let adapter_in = InterleavedSlice::new(&self.pending_in[..chunk_samples], ch, needed)
                .map_err(|e| MediaError::Resample(format!("{e:?}")))?;
            let res = resampler
                .process(&adapter_in, None)
                .map_err(|e| MediaError::Resample(e.to_string()))?;
            out.extend_from_slice(&res.take_data());
            self.pending_in.drain(..chunk_samples);
        }
        Ok(out)
    }

    fn apply_wsola(&mut self, input: &[f32], tempo: f32) -> Vec<f32> {
        let ch = self.channels;
        self.tempo_queue.extend(input.iter().copied());
        let win_frames = (self.in_rate as usize / 20).max(256); // 50 ms Hann WSOLA window
        let half = win_frames / 2;
        let hop_out = half;
        let hop_in = ((hop_out as f32) * tempo).round().max(1.0) as usize;
        let needed_samples = (win_frames + hop_in) * ch;
        let mut out = Vec::new();

        while self.tempo_queue.len() >= needed_samples {
            for f in 0..half {
                let w_fade = 0.5 - 0.5 * ((PI * f as f64) / half as f64).cos();
                for c in 0..ch {
                    let s1 = self.tempo_queue[f * ch + c] as f64;
                    let s2 = self.tempo_queue[(f + hop_in) * ch + c] as f64;
                    let mixed = s1 * (1.0 - w_fade) + s2 * w_fade;
                    out.push(mixed as f32);
                }
            }
            self.tempo_queue.drain(..hop_in * ch);
        }
        out
    }
}

/// Resamples interleaved clip synchronously via `rubato::Async::<f32>::process_all`.
pub fn resample_clip_f32(
    input: &[f32],
    channels: usize,
    in_rate: u32,
    out_rate: u32,
) -> Result<Vec<f32>> {
    if in_rate == out_rate || input.is_empty() {
        return Ok(input.to_vec());
    }
    let frames = input.len() / channels;
    let params = SincInterpolationParameters {
        sinc_len: 128,
        f_cutoff: Some(0.95),
        interpolation: SincInterpolationType::Cubic,
        oversampling_factor: 128,
        window: WindowFunction::BlackmanHarris2,
    };
    let ratio = f64::from(out_rate) / f64::from(in_rate);
    let mut resampler =
        Async::<f32>::new_sinc(ratio, 1.5, &params, 1024, channels, FixedAsync::Input)
            .map_err(|e| MediaError::Resample(e.to_string()))?;
    let adapter = InterleavedSlice::new(input, channels, frames)
        .map_err(|e| MediaError::Resample(format!("{e:?}")))?;
    let owned = resampler
        .process_all(&adapter, frames, None)
        .map_err(|e| MediaError::Resample(e.to_string()))?;
    Ok(owned.take_data())
}
