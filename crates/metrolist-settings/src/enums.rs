#![allow(non_camel_case_types)]

use serde::{Deserialize, Serialize};

macro_rules! ordinal_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $($variant:ident = $idx:expr),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        $vis enum $name {
            $($variant = $idx),+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn from_ordinal(ordinal: i32) -> Option<Self> {
                match ordinal {
                    $($idx => Some(Self::$variant),)+
                    _ => None,
                }
            }

            pub fn ordinal(self) -> i32 {
                self as i32
            }

            pub fn from_str_name(raw: &str) -> Option<Self> {
                match raw.trim() {
                    $(stringify!($variant) => Some(Self::$variant),)+
                    _ => None,
                }
            }

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => stringify!($variant),)+
                }
            }
        }
    };
}

ordinal_enum! {
    pub enum ThemeMode {
        LIGHT = 0,
        DARK = 1,
        AUTO = 2,
        PURE_BLACK = 3,
    }
}

ordinal_enum! {
    pub enum KeepScreenOnMode {
        NEVER = 0,
        PLAYER = 1,
        LYRICS = 2,
        PLAYER_AND_LYRICS = 3,
    }
}

ordinal_enum! {
    pub enum AppLayout {
        EXPRESS = 0,
        COMFORTABLE = 1,
        FOCUSED = 2,
        DYNAMIC = 3,
    }
}

ordinal_enum! {
    pub enum SliderStyle {
        DEFAULT = 0,
        WAVY = 1,
        SLIM = 2,
        SQUIGGLY = 3,
        LINEAR = 4,
        LINEAR_WAVY = 5,
        DEFAULT_BUFFERED = 6,
    }
}

impl SliderStyle {
    pub fn is_stock(self) -> bool {
        matches!(self, Self::DEFAULT | Self::DEFAULT_BUFFERED)
    }
}

ordinal_enum! {
    pub enum PlayerThumbnailStyle {
        COMPACT = 0,
        FULLSCREEN = 1,
        CANVAS = 2,
    }
}

ordinal_enum! {
    pub enum PlayerBackgroundStyle {
        BLURRED_ARTWORK = 0,
        SOLID = 1,
        GRADIENT = 2,
        ANIMATED_GRADIENT = 3,
        LIQUID = 4,
    }
}

ordinal_enum! {
    pub enum ThemePaletteStyle {
        TONAL_SPOT = 0,
        VIBRANT = 1,
        EXPRESSIVE = 2,
        RAINBOW = 3,
        FRUIT_SALAD = 4,
        MONOCHROME = 5,
        NEUTRAL = 6,
        CONTENT = 7,
    }
}

ordinal_enum! {
    pub enum LibraryViewType {
        LIST = 0,
        GRID = 1,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LibraryFilterType {
    Default = 0,
    All = 1,
    Tracks = 2,
    Playlists = 3,
    Artists = 5,
    Albums = 6,
    Podcasts = 7,
}

impl LibraryFilterType {
    pub fn stored_value(self) -> i32 {
        self as i32
    }

    pub fn from_stored_value(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Default),
            1 => Some(Self::All),
            2 => Some(Self::Tracks),
            3 | 4 => Some(Self::Playlists),
            5 => Some(Self::Artists),
            6 => Some(Self::Albums),
            7 => Some(Self::Podcasts),
            _ => None,
        }
    }
}

ordinal_enum! {
    pub enum LibraryContentSort {
        RECENTLY_ADDED = 0,
        NAME = 1,
        LAST_UPDATED = 2,
        MANUAL = 3,
        ARTIST = 4,
        YEAR = 5,
        SONG_COUNT = 6,
        LENGTH = 7,
        PLAYTIME = 8,
        DOWNLOADED = 9,
    }
}

ordinal_enum! {
    pub enum FontOption {
        SYSTEM = 0,
        INTER = 1,
        GOOGLE_SANS = 2,
        MAPLE_MONO = 3,
        CUSTOM = 4,
    }
}

ordinal_enum! {
    pub enum AnimatedCoverResolution {
        LOW_360 = 0,
        MEDIUM_720 = 1,
        HIGH_1080 = 2,
        ORIGINAL = 3,
    }
}

ordinal_enum! {
    pub enum YouTubeCanvasMode {
        SHORT_CLIPS = 0,
        FULL_VIDEO = 1,
    }
}

ordinal_enum! {
    pub enum LoudnessLevel {
        AGGRESSIVE = 0,
        LOUD = 1,
        BALANCED = 2,
        QUIET = 3,
    }
}

impl LoudnessLevel {
    pub fn target_lufs(self) -> f32 {
        match self {
            Self::AGGRESSIVE => -7.0,
            Self::LOUD => -11.0,
            Self::BALANCED => -14.0,
            Self::QUIET => -19.0,
        }
    }
}

ordinal_enum! {
    pub enum MusicVideoQuality {
        AUTO = 0,
        P2160 = 1,
        P1440 = 2,
        P1080 = 3,
        P720 = 4,
        P480 = 5,
    }
}

impl MusicVideoQuality {
    pub fn target_height(self) -> Option<u32> {
        match self {
            Self::AUTO => None,
            Self::P2160 => Some(2160),
            Self::P1440 => Some(1440),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
        }
    }
}

ordinal_enum! {
    pub enum PlayerType {
        MODERN = 0,
        VINTAGE = 1,
        CLASSIC = 2,
    }
}

ordinal_enum! {
    pub enum MiniPlayerType {
        MODERN = 0,
        VINTAGE = 1,
        EXPRESSIVE = 2,
    }
}

ordinal_enum! {
    pub enum GridItemSize {
        BIG = 0,
        SMALL = 1,
    }
}

ordinal_enum! {
    pub enum SongShareLink {
        YOUTUBE_MUSIC = 0,
        SONG_LINK = 1,
    }
}

ordinal_enum! {
    pub enum PlaylistSongSort {
        DATE_ADDED = 0,
        TITLE = 1,
        ARTIST = 2,
        ALBUM = 3,
        DURATION = 4,
        YEAR = 5,
        ORIGINAL = 6,
        LISTENING_TIME = 7,
    }
}

ordinal_enum! {
    pub enum CollectionSort {
        NEWEST = 0,
        OLDEST = 1,
        TITLE = 2,
        ARTIST = 3,
        SIZE = 4,
        LAST_USED = 5,
        MOST_PLAYED = 6,
        MANUAL = 7,
    }
}

ordinal_enum! {
    pub enum PlaylistPickerSort {
        CREATE_DATE = 0,
        NAME = 1,
        SONG_COUNT = 2,
        LAST_UPDATED = 3,
        LIBRARY = 4,
        MANUAL = 5,
    }
}

ordinal_enum! {
    pub enum SortDirection {
        ASCENDING = 0,
        DESCENDING = 1,
    }
}

ordinal_enum! {
    pub enum RepeatMode {
        OFF = 0,
        ALL = 1,
        ONE = 2,
    }
}

ordinal_enum! {
    pub enum ArtistSource {
        YOUTUBE = 0,
        ITUNES = 1,
        LASTFM = 2,
        CUSTOM = 3,
    }
}

ordinal_enum! {
    pub enum SongSortType {
        CREATE_DATE = 0,
        NAME = 1,
        ARTIST = 2,
        PLAY_TIME = 3,
    }
}

ordinal_enum! {
    pub enum ArtistSortType {
        CREATE_DATE = 0,
        NAME = 1,
        SONG_COUNT = 2,
        PLAY_TIME = 3,
    }
}

ordinal_enum! {
    pub enum AlbumSortType {
        CREATE_DATE = 0,
        NAME = 1,
        ARTIST = 2,
        YEAR = 3,
        SONG_COUNT = 4,
        LENGTH = 5,
        PLAY_TIME = 6,
    }
}

ordinal_enum! {
    pub enum PlaylistSortType {
        CREATE_DATE = 0,
        NAME = 1,
        SONG_COUNT = 2,
        LAST_UPDATED = 3,
    }
}

ordinal_enum! {
    pub enum LyricsProvider {
        AUTO = 0,
        USER = 1,
        LYPRIO = 2,
        BETTERLYRICS = 3,
        LRCRED = 4,
        UNISON = 5,
        SIMPMUSIC = 6,
        LRCLIB = 7,
        KUGOU = 8,
        PAXSENIX = 9,
        YOUTUBESUBTITLE = 10,
        YOUTUBE = 11,
    }
}

impl LyricsProvider {
    pub const USER_CONFIGURABLE: &'static [Self] = &[
        Self::LYPRIO,
        Self::BETTERLYRICS,
        Self::LRCRED,
        Self::UNISON,
        Self::LRCLIB,
        Self::KUGOU,
        Self::PAXSENIX,
    ];

    pub const ALWAYS_LAST_FALLBACKS: &'static [Self] = &[Self::YOUTUBESUBTITLE, Self::YOUTUBE];

    pub fn parse_token(token: &str) -> Option<Self> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return None;
        }
        Self::from_str_name(trimmed).or(match trimmed {
            "User" => Some(Self::USER),
            "Lyprio" => Some(Self::LYPRIO),
            "BetterLyrics" => Some(Self::BETTERLYRICS),
            "lrc.red" => Some(Self::LRCRED),
            "Unison" => Some(Self::UNISON),
            "LrcLib" => Some(Self::LRCLIB),
            "KuGou" => Some(Self::KUGOU),
            "Paxsenix" => Some(Self::PAXSENIX),
            "SimpMusic" => Some(Self::SIMPMUSIC),
            "YouTubeSubtitle" | "YouTube Subtitle" => Some(Self::YOUTUBESUBTITLE),
            "YouTube Music" | "YouTube" => Some(Self::YOUTUBE),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DensityScale {
    Massive,
    Huge,
    ExtraLarge,
    Large,
    SlightlyLarge,
    Native,
    SlightlyCompact,
    Compact,
    VeryCompact,
    UltraCompact,
}

impl DensityScale {
    pub const ALL: &'static [Self] = &[
        Self::Massive,
        Self::Huge,
        Self::ExtraLarge,
        Self::Large,
        Self::SlightlyLarge,
        Self::Native,
        Self::SlightlyCompact,
        Self::Compact,
        Self::VeryCompact,
        Self::UltraCompact,
    ];

    pub fn value(self) -> f32 {
        match self {
            Self::Massive => 2.00,
            Self::Huge => 1.75,
            Self::ExtraLarge => 1.50,
            Self::Large => 1.25,
            Self::SlightlyLarge => 1.15,
            Self::Native => 1.00,
            Self::SlightlyCompact => 0.85,
            Self::Compact => 0.75,
            Self::VeryCompact => 0.65,
            Self::UltraCompact => 0.55,
        }
    }

    pub fn from_value(v: f32) -> Self {
        Self::ALL
            .iter()
            .copied()
            .find(|s| (s.value() - v).abs() < 0.005)
            .unwrap_or(Self::Native)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoBackupFrequency {
    DAILY,
    WEEKLY,
    MONTHLY,
}

impl AutoBackupFrequency {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DAILY => "DAILY",
            Self::WEEKLY => "WEEKLY",
            Self::MONTHLY => "MONTHLY",
        }
    }

    pub fn from_str_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "DAILY" => Some(Self::DAILY),
            "WEEKLY" => Some(Self::WEEKLY),
            "MONTHLY" => Some(Self::MONTHLY),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavItem {
    pub id: String,
    pub visible: bool,
}

pub mod navigation_id {
    pub const HOME: &str = "HOME";
    pub const LIBRARY: &str = "LIBRARY";
    pub const HISTORY: &str = "HISTORY";
    pub const STATISTICS: &str = "STATISTICS";
    pub const LISTEN_TOGETHER: &str = "LISTEN_TOGETHER";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_filter_legacy_owned_maps_to_playlists() {
        assert_eq!(
            LibraryFilterType::from_stored_value(4),
            Some(LibraryFilterType::Playlists)
        );
        assert_eq!(
            LibraryFilterType::from_stored_value(3),
            Some(LibraryFilterType::Playlists)
        );
        assert_eq!(
            LibraryFilterType::from_stored_value(7),
            Some(LibraryFilterType::Podcasts)
        );
    }

    #[test]
    fn slider_style_stock_matches_kotlin() {
        assert!(SliderStyle::DEFAULT.is_stock());
        assert!(SliderStyle::DEFAULT_BUFFERED.is_stock());
        assert!(!SliderStyle::WAVY.is_stock());
    }
}
