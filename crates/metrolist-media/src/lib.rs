pub mod decoder;
pub mod dsp;
pub mod error;
pub mod ffmpeg;
pub mod player;
pub mod shazam;
pub mod sponsorblock;
pub mod stream_source;
pub mod webm_opus;

pub use decoder::{AudioDecoder, parse_replaygain_db, scan_local_loudness_db};
pub use dsp::{
    AudioResampler, AudioSpectrumMeter, AutoEqEntry, EqualizerConfiguration, EqualizerPreset,
    EqualizerProfile, FilterType, InstantSilenceDetector, MAX_AUDIO_BOOST_DB,
    MAX_EQUALIZER_BAND_GAIN_DB, MAX_EQUALIZER_BANDS, MAX_EQUALIZER_FREQUENCY, MIN_AUDIO_PREAMP_DB,
    MIN_EQUALIZER_BAND_GAIN_DB, MIN_EQUALIZER_FREQUENCY, ParametricEqBand, ParametricEqualizer,
    PcmSilenceSkipper, PlaybackCrossfadeState, biquad_coefficients, create_equalizer_bands,
    evaluate_eq_response_db, fetch_autoeq_index, fetch_autoeq_profile, instant_silence_seek_target,
    normalization_boost_pcm16, parse_autoeq_index, parse_parametric_eq,
    playback_crossfade_duration_ms, playback_crossfade_gains, playback_normalization_gain,
    playback_output_gain, resample_clip_f32, songs_share_album,
};
pub use error::{MediaError, Result};
pub use ffmpeg::{FfmpegRunner, FfmpegVideoPipe};
pub use player::{
    AudioOutputDeviceInfo, MediaInput, MusicPlayer, PlaybackTelemetry, TrackLoadSpec,
    capture_pcm16_16khz, is_local_audio_file,
};
pub use shazam::{
    RecognitionResult, ShazamRecognitionClient, java_string_hash_code, parse_shazam_response,
    resample_pcm16_to_16khz, shazam_signature_from_i16, shazam_signature_from_slice,
};
pub use sponsorblock::{
    SPONSORBLOCK_CATEGORIES, SponsorBlockClient, SponsorBlockSegment, can_skip_podcast_segments,
    parse_sponsorblock_segments, skip_target_ms,
};
pub use stream_source::{
    CacheCapture, DirectPlaybackCache, HlsPlaylist, HttpRangeMediaSource, PlaybackResource,
    SabrMediaSource, can_reuse_cached_audio, extract_audio_from_mpeg_ts, load_hls_audio_source,
    parse_m3u8_playlist,
};
pub use webm_opus::{
    OpusPacket, WebmOpusAudio, demux_webm_opus, opus_packet_samples, remux_webm_opus_to_mp4,
};
