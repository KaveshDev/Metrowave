use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use metrolist_innertube::YouTubeLocale;
use reqwest::Client;
use serde_json::{Value, json};

use crate::error::{MediaError, Result};

const SAMPLE_RATE: usize = 16_000;
const FFT_SIZE: usize = 2048;
const FFT_OUTPUT_SIZE: usize = FFT_SIZE / 2 + 1;
const MAX_PEAKS: usize = 255;
const MAX_TIME_SECONDS: f64 = 12.0;
const RING_BUF_SIZE: usize = 256;

#[derive(Debug, Clone)]
pub struct RecognitionResult {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover_art_url: Option<String>,
    pub cover_art_hq_url: Option<String>,
    pub genre: Option<String>,
    pub release_date: Option<String>,
    pub label: Option<String>,
    pub shazam_url: Option<String>,
    pub apple_music_url: Option<String>,
    pub spotify_url: Option<String>,
    pub isrc: Option<String>,
    pub youtube_video_id: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct FrequencyPeak {
    fft_pass_number: i32,
    peak_magnitude: i32,
    corrected_peak_frequency_bin: i32,
}

/// Pure-Rust port of `ShazamSignatureGenerator.kt` producing bit-identical Shazam v3 signatures.
pub fn shazam_signature_from_i16(samples_le: &[u8]) -> Result<String> {
    if samples_le.len() < 2 || !samples_le.len().is_multiple_of(2) {
        return Err(MediaError::Recognition(
            "samples must be non-empty 16-bit little-endian PCM".into(),
        ));
    }
    let pcm: Vec<i16> = samples_le
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    Ok(shazam_signature_from_slice(&pcm))
}

pub fn shazam_signature_from_slice(pcm: &[i16]) -> String {
    let hanning: Vec<f64> = (0..FFT_SIZE)
        .map(|i| 0.5 * (1.0 - (2.0 * PI * (i + 1) as f64 / 2049.0).cos()))
        .collect();

    let mut samples_ring = vec![0i32; FFT_SIZE];
    let mut samples_pos = 0usize;
    let mut fft_real = vec![0.0f64; FFT_SIZE];
    let mut fft_imag = vec![0.0f64; FFT_SIZE];
    let mut fft_outputs = vec![vec![0.0f64; FFT_OUTPUT_SIZE]; RING_BUF_SIZE];
    let mut fft_pos = 0usize;
    let mut spread_ffts = vec![vec![0.0f64; FFT_OUTPUT_SIZE]; RING_BUF_SIZE];
    let mut spread_pos = 0usize;
    let mut spread_num_written = 0i32;
    let mut num_samples = 0usize;
    let mut band_peaks: [Vec<FrequencyPeak>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let mut total_peaks = 0usize;

    let other_offsets: [isize; 14] = [
        -53, -45, 165, 172, 179, 186, 193, 200, 214, 221, 228, 235, 242, 249,
    ];
    let neighbor_offsets: [isize; 8] = [-10, -7, -4, -3, 1, 2, 5, 8];

    let mut offset = 0usize;
    while offset + 128 <= pcm.len() {
        if (num_samples as f64) / SAMPLE_RATE as f64 >= MAX_TIME_SECONDS && total_peaks >= MAX_PEAKS
        {
            break;
        }
        num_samples += 128;
        for &s in &pcm[offset..offset + 128] {
            samples_ring[samples_pos] = i32::from(s);
            samples_pos = (samples_pos + 1) % FFT_SIZE;
        }
        offset += 128;

        for i in 0..FFT_SIZE {
            fft_real[i] = samples_ring[(samples_pos + i) % FFT_SIZE] as f64 * hanning[i];
        }
        fft_imag.fill(0.0);
        compute_rfft(&mut fft_real, &mut fft_imag, &mut fft_outputs[fft_pos]);
        fft_pos = (fft_pos + 1) % RING_BUF_SIZE;

        let last_fft_idx = (fft_pos + RING_BUF_SIZE - 1) % RING_BUF_SIZE;
        spread_ffts[spread_pos].copy_from_slice(&fft_outputs[last_fft_idx]);
        let spread = &mut spread_ffts[spread_pos];
        for pos in 0..(FFT_OUTPUT_SIZE - 2) {
            spread[pos] = spread[pos].max(spread[pos + 1]).max(spread[pos + 2]);
        }
        for pos in 0..FFT_OUTPUT_SIZE {
            let mut max_val = spread_ffts[spread_pos][pos];
            for off in [-1isize, -3, -6] {
                let idx = ((spread_pos as isize + off).rem_euclid(RING_BUF_SIZE as isize)) as usize;
                if spread_ffts[idx][pos] > max_val {
                    max_val = spread_ffts[idx][pos];
                }
                spread_ffts[idx][pos] = max_val;
            }
        }
        spread_pos = (spread_pos + 1) % RING_BUF_SIZE;
        spread_num_written += 1;
        if spread_num_written < 47 {
            continue;
        }

        let fft_minus_46_idx = (fft_pos + RING_BUF_SIZE * 2 - 46) % RING_BUF_SIZE;
        let spread_minus_49_idx = (spread_pos + RING_BUF_SIZE * 2 - 49) % RING_BUF_SIZE;
        let fft_minus_46 = &fft_outputs[fft_minus_46_idx];
        let spread_minus_49 = &spread_ffts[spread_minus_49_idx];

        for bin_pos in 10..(FFT_OUTPUT_SIZE - 8) {
            let fft_val = fft_minus_46[bin_pos];
            if fft_val < 1.0 / 64.0 || fft_val < spread_minus_49[bin_pos] {
                continue;
            }
            let mut max_neighbor = 0.0f64;
            for n_off in neighbor_offsets {
                let idx = (bin_pos as isize + n_off) as usize;
                max_neighbor = max_neighbor.max(spread_minus_49[idx]);
            }
            if fft_val <= max_neighbor {
                continue;
            }
            for o_off in other_offsets {
                let idx =
                    ((spread_pos as isize + o_off).rem_euclid(RING_BUF_SIZE as isize)) as usize;
                max_neighbor = max_neighbor.max(spread_ffts[idx][bin_pos - 1]);
            }
            if fft_val <= max_neighbor {
                continue;
            }

            let peak_mag = fft_val.max(1.0 / 64.0).ln() * 1477.3 + 6144.0;
            let peak_before = fft_minus_46[bin_pos - 1].max(1.0 / 64.0).ln() * 1477.3 + 6144.0;
            let peak_after = fft_minus_46[bin_pos + 1].max(1.0 / 64.0).ln() * 1477.3 + 6144.0;
            let corrected_bin = bin_pos as f64 * 64.0
                + (peak_after - peak_before) * 32.0 / (peak_mag * 2.0 - peak_before - peak_after);
            let freq_hz = corrected_bin * (SAMPLE_RATE as f64 / 2.0 / 1024.0 / 64.0);
            let band = if freq_hz < 250.0 {
                continue;
            } else if freq_hz < 520.0 {
                0
            } else if freq_hz < 1450.0 {
                1
            } else if freq_hz < 3500.0 {
                2
            } else if freq_hz <= 5500.0 {
                3
            } else {
                continue;
            };
            band_peaks[band].push(FrequencyPeak {
                fft_pass_number: spread_num_written - 46,
                peak_magnitude: peak_mag as i32,
                corrected_peak_frequency_bin: corrected_bin as i32,
            });
            total_peaks += 1;
        }
    }

    encode_signature(num_samples, &band_peaks)
}

fn encode_signature(num_samples: usize, band_peaks: &[Vec<FrequencyPeak>; 4]) -> String {
    let mut contents = Vec::new();
    for (band_id, peaks) in band_peaks.iter().enumerate() {
        if peaks.is_empty() {
            continue;
        }
        let mut peak_buf = Vec::new();
        let mut previous = 0i32;
        for peak in peaks {
            let diff = peak.fft_pass_number - previous;
            if diff >= 255 {
                peak_buf.push(0xff);
                peak_buf.extend_from_slice(&peak.fft_pass_number.to_le_bytes());
                previous = peak.fft_pass_number;
            }
            peak_buf.push((peak.fft_pass_number - previous) as u8);
            peak_buf.extend_from_slice(&(peak.peak_magnitude as i16).to_le_bytes());
            peak_buf.extend_from_slice(&(peak.corrected_peak_frequency_bin as i16).to_le_bytes());
            previous = peak.fft_pass_number;
        }
        let band_tag = 0x6003_0040u32 + band_id as u32;
        contents.extend_from_slice(&band_tag.to_le_bytes());
        contents.extend_from_slice(&(peak_buf.len() as u32).to_le_bytes());
        contents.extend_from_slice(&peak_buf);
        let pad = (4 - peak_buf.len() % 4) % 4;
        contents.resize(contents.len() + pad, 0);
    }

    let mut full = Vec::with_capacity(56 + contents.len());
    full.extend_from_slice(&0xcafe_2580u32.to_le_bytes());
    full.extend_from_slice(&0u32.to_le_bytes());
    full.extend_from_slice(&((contents.len() + 8) as u32).to_le_bytes());
    full.extend_from_slice(&0x9411_9c00u32.to_le_bytes());
    for _ in 0..3 {
        full.extend_from_slice(&0u32.to_le_bytes());
    }
    full.extend_from_slice(&(3u32 << 27).to_le_bytes());
    for _ in 0..2 {
        full.extend_from_slice(&0u32.to_le_bytes());
    }
    let dur_val = (num_samples as f64 + SAMPLE_RATE as f64 * 0.24) as u32;
    full.extend_from_slice(&dur_val.to_le_bytes());
    full.extend_from_slice(&(((15u32) << 19) + 0x40000).to_le_bytes());
    full.extend_from_slice(&0x4000_0000u32.to_le_bytes());
    full.extend_from_slice(&((contents.len() + 8) as u32).to_le_bytes());
    full.extend_from_slice(&contents);

    let crc = crc32_mpeg(&full[8..]);
    full[4..8].copy_from_slice(&crc.to_le_bytes());
    format!(
        "data:audio/vnd.shazam.sig;base64,{}",
        base64_std_encode(&full)
    )
}

fn crc32_mpeg(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn compute_rfft(re: &mut [f64], im: &mut [f64], output: &mut [f64]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let angle = -PI / half as f64;
        let (base_sin, base_cos) = angle.sin_cos();
        let mut i = 0;
        while i < n {
            let mut w_re = 1.0;
            let mut w_im = 0.0;
            for k in 0..half {
                let u = i + k;
                let v = u + half;
                let odd_re = re[v] * w_re - im[v] * w_im;
                let odd_im = re[v] * w_im + im[v] * w_re;
                let even_re = re[u];
                let even_im = im[u];
                re[u] = even_re + odd_re;
                im[u] = even_im + odd_im;
                re[v] = even_re - odd_re;
                im[v] = even_im - odd_im;
                let new_w_re = w_re * base_cos - w_im * base_sin;
                w_im = w_re * base_sin + w_im * base_cos;
                w_re = new_w_re;
            }
            i += len;
        }
        len <<= 1;
    }
    let scale = (1u32 << 17) as f64;
    for (idx, dst) in output.iter_mut().enumerate() {
        *dst = ((re[idx] * re[idx] + im[idx] * im[idx]) / scale).max(1e-10);
    }
}

fn base64_std_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 3) << 4) | (b1 >> 4)] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((b1 & 0xf) << 2) | (b2 >> 6)] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[b2 & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

pub fn java_string_hash_code(s: &str) -> i32 {
    let mut h = 0i32;
    for u in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(i32::from(u));
    }
    h
}

pub fn resample_pcm16_to_16khz(pcm: &[i16], channels: usize, in_rate: u32) -> Vec<i16> {
    if pcm.is_empty() || channels == 0 || in_rate == 0 {
        return Vec::new();
    }
    let mono: Vec<f32> = pcm
        .chunks_exact(channels)
        .map(|frame| {
            let sum: f32 = frame.iter().map(|&s| f32::from(s) / 32768.0).sum();
            sum / channels as f32
        })
        .collect();
    if in_rate == 16_000 {
        return mono
            .into_iter()
            .map(|s| (s * 32768.0).clamp(-32768.0, 32767.0) as i16)
            .collect();
    }
    let ratio = f64::from(in_rate) / 16_000.0;
    let out_len = ((mono.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = pos - idx as f64;
        let a = f64::from(*mono.get(idx).unwrap_or(&0.0));
        let b = f64::from(
            *mono
                .get(idx + 1)
                .unwrap_or(&mono[mono.len().saturating_sub(1)]),
        );
        let interp = a + (b - a) * frac;
        out.push((interp * 32768.0).clamp(-32768.0, 32767.0) as i16);
    }
    out
}

#[derive(Clone)]
pub struct ShazamRecognitionClient {
    http: Client,
    cache: Arc<Mutex<HashMap<String, (Instant, RecognitionResult)>>>,
    last_request: Arc<Mutex<Option<Instant>>>,
}

impl Default for ShazamRecognitionClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ShazamRecognitionClient {
    pub fn new() -> Self {
        let http = metrolist_innertube::configure_http_builder(Client::builder(), false)
            .timeout(Duration::from_secs(65))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .expect("shazam http client");
        Self {
            http,
            cache: Arc::new(Mutex::new(HashMap::new())),
            last_request: Arc::new(Mutex::new(None)),
        }
    }

    pub async fn recognize(
        &self,
        signature: &str,
        sample_duration_ms: i64,
        locale: &YouTubeLocale,
    ) -> Result<RecognitionResult> {
        if let Some((at, res)) = self
            .cache
            .lock()
            .expect("cache lock")
            .get(signature)
            .cloned()
            && at.elapsed() < Duration::from_secs(1800)
        {
            return Ok(res);
        }

        const USER_AGENTS: &[&str] = &[
            "Dalvik/2.1.0 (Linux; U; Android 13; Pixel 7 Build/TQ3A)",
            "Dalvik/2.1.0 (Linux; U; Android 12; SM-G991B Build/SP1A)",
            "Dalvik/2.1.0 (Linux; U; Android 14; Pixel 8 Build/UQ1A)",
        ];
        const TIMEZONES: &[&str] = &[
            "Europe/London",
            "Europe/Paris",
            "America/New_York",
            "America/Los_Angeles",
            "Asia/Tokyo",
        ];

        for attempt in 0..3 {
            let wait = {
                let mut guard = self.last_request.lock().expect("rate lock");
                let rem = guard
                    .and_then(|t| Duration::from_millis(1200).checked_sub(t.elapsed()))
                    .unwrap_or(Duration::ZERO);
                *guard = Some(Instant::now() + rem);
                rem
            };
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }

            let epoch = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let seed = pseudo_rand_u64();
            let ua = USER_AGENTS[(seed as usize) % USER_AGENTS.len()];
            let tz = TIMEZONES[((seed >> 8) as usize) % TIMEZONES.len()];
            let payload = json!({
                "geolocation": {
                    "altitude": 100.0 + ((seed % 400) as f64),
                    "latitude": (((seed >> 16) % 180) as f64) - 90.0,
                    "longitude": (((seed >> 24) % 360) as f64) - 180.0
                },
                "signature": {
                    "samplems": sample_duration_ms,
                    "timestamp": epoch,
                    "uri": signature
                },
                "timestamp": epoch,
                "timezone": tz
            });

            let hl = locale
                .hl
                .as_deref()
                .and_then(|s| s.split('-').next())
                .filter(|s| !s.is_empty())
                .unwrap_or("en");
            let gl = locale
                .gl
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("US");
            let url = format!(
                "https://amp.shazam.com/discovery/v5/{hl}/{gl}/android/-/tag/{}/{}?sync=true&webv3=true&sampling=true&connected=&shazamapiversion=v3&sharehub=true&video=v3",
                uuid_v4_upper(),
                uuid_v4_lower(),
            );

            let resp = self
                .http
                .post(&url)
                .header("User-Agent", ua)
                .header("Content-Language", format!("{hl}_{gl}"))
                .json(&payload)
                .send()
                .await;

            match resp {
                Ok(r) if r.status().is_success() => {
                    let body = r.text().await?;
                    let result = parse_shazam_response(&body)
                        .ok_or_else(|| MediaError::Recognition("No match found".into()))?;
                    self.cache
                        .lock()
                        .expect("cache lock")
                        .insert(signature.to_string(), (Instant::now(), result.clone()));
                    return Ok(result);
                }
                Ok(r) => {
                    let code = r.status().as_u16();
                    if code == 404 {
                        return Err(MediaError::Recognition("No match found".into()));
                    }
                    if code == 429 || (500..=599).contains(&code) {
                        if attempt == 2 {
                            return Err(MediaError::Recognition(format!("Shazam HTTP {code}")));
                        }
                    } else {
                        return Err(MediaError::Recognition(format!("Shazam HTTP {code}")));
                    }
                }
                Err(e) if attempt == 2 => return Err(MediaError::Http(e)),
                Err(_) => {}
            }
            tokio::time::sleep(Duration::from_secs(attempt + 1)).await;
        }
        Err(MediaError::Recognition("Shazam recognition failed".into()))
    }
}

pub fn parse_shazam_response(response_text: &str) -> Option<RecognitionResult> {
    let root: Value = serde_json::from_str(response_text).ok()?;
    let track_val = root.get("track")?;
    let track = track_val.as_object()?;
    let title = track
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() {
        return None;
    }

    let mut meta: HashMap<&str, &str> = HashMap::new();
    if let Some(sections) = track.get("sections").and_then(Value::as_array)
        && let Some(song_sec) = sections
            .iter()
            .find(|s| s.get("type").and_then(Value::as_str) == Some("SONG"))
        && let Some(arr) = song_sec.get("metadata").and_then(Value::as_array)
    {
        for item in arr {
            if let (Some(k), Some(v)) = (
                item.get("title").and_then(Value::as_str),
                item.get("text").and_then(Value::as_str),
            ) {
                meta.insert(k, v);
            }
        }
    }

    let youtube_video_id = track_val
        .pointer("/hub/options")
        .and_then(Value::as_array)
        .and_then(|opts| {
            opts.iter().find(|o| {
                o.get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.to_ascii_lowercase().contains("video"))
            })
        })
        .and_then(|o| o.pointer("/actions/0/uri"))
        .and_then(Value::as_str)
        .and_then(extract_yt_video_id);

    let spotify_url = track_val
        .pointer("/hub/providers")
        .and_then(Value::as_array)
        .and_then(|provs| {
            provs.iter().find(|p| {
                p.get("caption")
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.to_ascii_lowercase().contains("spotify"))
            })
        })
        .and_then(|p| p.pointer("/actions/0/uri"))
        .and_then(Value::as_str)
        .map(str::to_string);

    let apple_music_url = track_val
        .pointer("/hub/options")
        .and_then(Value::as_array)
        .and_then(|opts| {
            opts.iter().find(|o| {
                o.get("providername")
                    .and_then(Value::as_str)
                    .is_some_and(|p| p.to_ascii_lowercase().contains("apple"))
            })
        })
        .and_then(|o| o.pointer("/actions/0/uri"))
        .and_then(Value::as_str)
        .map(str::to_string);

    Some(RecognitionResult {
        track_id: track
            .get("key")
            .and_then(Value::as_str)
            .or_else(|| root.get("tagid").and_then(Value::as_str))
            .unwrap_or("")
            .to_string(),
        title,
        artist: track
            .get("subtitle")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        album: meta.get("Album").map(|s| (*s).to_string()),
        cover_art_url: track_val
            .pointer("/images/coverart")
            .and_then(Value::as_str)
            .map(str::to_string),
        cover_art_hq_url: track_val
            .pointer("/images/coverarthq")
            .and_then(Value::as_str)
            .map(str::to_string),
        genre: track_val
            .pointer("/genres/primary")
            .and_then(Value::as_str)
            .map(str::to_string),
        release_date: meta.get("Released").map(|s| (*s).to_string()),
        label: meta.get("Label").map(|s| (*s).to_string()),
        shazam_url: track.get("url").and_then(Value::as_str).map(str::to_string),
        apple_music_url,
        spotify_url,
        isrc: track
            .get("isrc")
            .and_then(Value::as_str)
            .map(str::to_string),
        youtube_video_id,
    })
}

fn extract_yt_video_id(uri: &str) -> Option<String> {
    if let Some(after) = uri.split("v=").nth(1) {
        let id = after.split(['&', '?']).next()?;
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    if let Some(after) = uri.split("youtu.be/").nth(1) {
        let id = after.split(['&', '?', '/']).next()?;
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    None
}

fn pseudo_rand_u64() -> u64 {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut h = RandomState::new().build_hasher();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    h.write_u128(now);
    h.finish()
}

fn uuid_v4_lower() -> String {
    let a = pseudo_rand_u64();
    let b = pseudo_rand_u64() ^ 0x9e37_79b9_7f4a_7c15;
    let time_low = (a >> 32) as u32;
    let time_mid = ((a >> 16) & 0xffff) as u16;
    let time_hi = (((a & 0x0fff) | 0x4000) & 0xffff) as u16;
    let clk_seq = (((b >> 48) & 0x3fff) | 0x8000) as u16;
    let node = b & 0x0000_ffff_ffff_ffff;
    format!("{time_low:08x}-{time_mid:04x}-{time_hi:04x}-{clk_seq:04x}-{node:012x}")
}

fn uuid_v4_upper() -> String {
    uuid_v4_lower().to_ascii_uppercase()
}
