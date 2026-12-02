//! Wave 5b application core controller:
//! playback queue & sleep timer, Material You palette quantization, home/content filters,
//! LRU audio/image caches, concurrent downloads, and unified AppController orchestration.

pub mod cache;
pub mod controller;
pub mod error;
pub mod filter;
pub mod palette;
pub mod queue;

pub use cache::{DownloadManager, DownloadStatus, ImageCacheManager, SongCacheManager};
pub use controller::{AppController, ResolvedStreamSource};
pub use error::{CoreError, Result};
pub use filter::{
    ContentFilterConfig, apply_artist_alias, canonical_home_item_id, filter_home_sections,
    filter_songs, is_desktop_home_discovery_section, is_heard_in_shorts_section, is_item_blocked,
    is_library_section, is_song_blocked, merge_and_deduplicate_home_sections,
    normalize_artist_name,
};
pub use palette::{
    DEFAULT_SEED_ARGB, MaterialScheme, argb_to_rgba_f32, blend_argb,
    extract_seed_color_from_image_bytes, generate_material_scheme, resolve_active_palette,
    scheme_from_matugen, with_alpha,
};
pub use queue::{MusicQueue, PersistedQueueState, QueueEntry, SleepTimer};
