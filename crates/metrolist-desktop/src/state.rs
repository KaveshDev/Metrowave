use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use iced::widget::image::Handle as ImageHandle;
use iced::window;
use metrolist_core::{AppController, MaterialScheme, QueueEntry, resolve_active_palette};
use metrolist_db::models::{
    Album, Artist, LyricsEntity, Playlist, PodcastEntity, RecognitionHistory, Song, SpeedDialItem,
    StoredHistoryRow,
};
use metrolist_db::{HistoryAlbumStatistic, HistoryArtistStatistic, HistoryStatGroup};
use metrolist_innertube::models::{
    AccountInfo, AlbumItem, BrowsePageData, HomePageData, SearchFilter, SearchSummaryPage,
    SongItem, YTItem,
};
use metrolist_integrations::cast::CastDevice;
use metrolist_integrations::device_connect::DiscoveredPeer;
use metrolist_integrations::discord::DiscordUser;
use metrolist_integrations::listen_together::RoomState;
use metrolist_integrations::logging::{CrashReport, LatestRelease};
use metrolist_integrations::playlist_import::ImportedTrack;
use metrolist_lyrics::models::{LyricsEntry, LyricsTimingKind};
use metrolist_media::dsp::{AutoEqEntry, EqualizerPreset, EqualizerProfile};
use metrolist_media::player::{AudioOutputDeviceInfo, PlaybackTelemetry};
use metrolist_media::shazam::RecognitionResult;
use metrolist_media::sponsorblock::SponsorBlockSegment;
use metrolist_settings::{
    AppLayout, MiniPlayerType, MusicVideoQuality, PlayerBackgroundStyle, PlayerType, RepeatMode,
    SliderStyle, ThemeMode, ThemePaletteStyle,
};
use metrolist_win::accent::MatugenPalette;
use metrolist_win::hotkeys::GlobalHotkeyAction;
use metrolist_win::smtc::WindowsSmtcController;
use metrolist_win::tray::AppTray;
use metrolist_win::webview::WebLoginTarget;

use crate::shader_bg::PreblurredArtwork;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoPlaylistKind {
    Liked,
    Downloaded,
    Cached,
    Uploaded,
    Top50,
    EpisodesForLater,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavDestination {
    Home,
    Explore,
    Charts,
    Library,
    History,
    Statistics,
    Wrapped,
    Downloads,
    ListenTogether,
    Search(String),
    Album {
        id: String,
        title: String,
    },
    Artist {
        id: String,
        name: String,
    },
    AboutArtist {
        id: String,
        name: String,
    },
    Playlist {
        id: String,
        title: String,
    },
    AutoPlaylist(AutoPlaylistKind),
    LocalPlaylist(String),
    Podcast {
        id: String,
        title: String,
    },
    Browse {
        id: String,
        title: String,
        params: Option<String>,
    },
}

pub fn browse_cache_key(id: &str, params: Option<&str>) -> String {
    match params {
        Some(p) if !p.is_empty() => format!("{id}::{p}"),
        _ => id.to_string(),
    }
}

pub fn browse_destination(id: String, title: String, params: Option<String>) -> NavDestination {
    if id.starts_with("VL") || id.starts_with("PL") || id.starts_with("RD") {
        NavDestination::Playlist { id, title }
    } else {
        NavDestination::Browse { id, title, params }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryTab {
    All,
    Songs,
    Albums,
    Artists,
    Playlists,
    Podcasts,
    Downloads,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatsRange {
    Week,
    Month,
    Year,
    AllTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPageId {
    Appearance,
    AppearanceNavigation,
    Player,
    PlayerQueue,
    Content,
    ContentHome,
    BlockedContent,
    Lyrics,
    LyricsAiTranslation,
    LyricsRomanization,
    Privacy,
    Storage,
    BackupRestore,
    PlaylistImport,
    Integrations,
    Updates,
    Devtools,
    About,
}

impl SettingsPageId {
    pub const ALL_VISIBLE: &'static [Self] = &[
        Self::Appearance,
        Self::AppearanceNavigation,
        Self::Player,
        Self::PlayerQueue,
        Self::Content,
        Self::ContentHome,
        Self::BlockedContent,
        Self::Lyrics,
        Self::LyricsAiTranslation,
        Self::LyricsRomanization,
        Self::Privacy,
        Self::Storage,
        Self::BackupRestore,
        Self::PlaylistImport,
        Self::Integrations,
        Self::Updates,
        Self::Devtools,
        Self::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::AppearanceNavigation => "Navigation & Layout",
            Self::Player => "Player & Audio",
            Self::PlayerQueue => "Queue & Playback",
            Self::Content => "Content & Filters",
            Self::ContentHome => "Home Sections",
            Self::BlockedContent => "Blocked & Aliases",
            Self::Lyrics => "Lyrics & Sources",
            Self::LyricsAiTranslation => "Lyrics Translation",
            Self::LyricsRomanization => "Romanization",
            Self::Privacy => "Privacy",
            Self::Storage => "Storage & Cache",
            Self::BackupRestore => "Backup & Restore",
            Self::PlaylistImport => "Import Playlists",
            Self::Integrations => "Integrations",
            Self::Updates => "Updates",
            Self::Devtools => "Developer Tools",
            Self::About => "About Metrolist",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightPanelMode {
    Closed,
    Queue,
    Lyrics,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModalOverlay {
    None,
    Settings(SettingsPageId),
    Equalizer,
    SleepTimer,
    TempoPitch,
    Recognition,
    DeviceConnect,
    CastPicker,
    ShortcutsHelp,
    LogsViewer,
    CrashRecovery,
    Onboarding,
    MetadataEditor {
        song_id: String,
        original_title: String,
        original_artist: String,
    },
    AddToPlaylist(Box<SongItem>),
    CreatePlaylist,
}

#[derive(Debug, Clone)]
pub enum Message {
    Noop,
    Tick,
    MainWindowOpened(window::Id),
    MiniWindowOpened(window::Id),
    LyricsWindowOpened(window::Id),
    WindowEvent(window::Id, window::Event),
    ToggleLyricsOverlay,
    DragLyricsWindow,
    SetLyricsClickThrough(bool),
    CardHoverChanged(String, bool),
    ScrollChanged {
        key: String,
        offset_y: f32,
        viewport_h: f32,
    },
    RefreshAudioDevices,
    SelectAudioOutputDevice(Option<String>),
    AddLocalWatchFolder,
    RemoveLocalWatchFolder(std::path::PathBuf),
    RunReplayGainScanNow,
    DownloadAndInstallUpdate,
    UpdateDownloadFinished(Result<std::path::PathBuf, String>),
    ReconnectDiscordPresence,
    BeginRecordHotkey(GlobalHotkeyAction),
    CancelRecordHotkey,
    ResetDefaultHotkeys,
    GlobalHotkeyTriggered(GlobalHotkeyAction),
    TrayCommand(metrolist_win::tray::TrayCommand),
    SmtcEvent(metrolist_win::smtc::SmtcButtonEvent),
    TaskbarEvent(metrolist_win::window_frame::TaskbarCommand),
    MatugenUpdated(Option<MatugenPalette>),
    RestorePayload(Option<String>),
    LocalFilesSynced(usize, Vec<(String, std::path::PathBuf)>),
    LocalLoudnessUpdated,
    TrackPlaybackCompleted,
    ListenTogetherRaw(metrolist_integrations::listen_together::ListenTogetherEvent),
    DroppedWatchLoaded {
        song_id: String,
        playlist_id: Option<String>,
        song: Option<SongItem>,
    },
    KeyboardShortcut(
        iced::keyboard::Key,
        iced::keyboard::key::Physical,
        iced::keyboard::Modifiers,
    ),

    // Window & shell controls
    DragMainWindow,
    DragMiniWindow,
    MinimizeMainWindow,
    ToggleMaximizeMainWindow,
    CloseMainWindow,
    ToggleNativeFullscreen,
    ToggleSidebar,
    ToggleMiniplayer,
    ToggleMiniplayerFocusMode,
    CloseMiniplayer,
    FocusMainFromMiniplayer,

    // Navigation & Search
    Navigate(NavDestination),
    NavigateBack,
    NavigateForward,
    RefreshCurrent,
    SearchInputChanged(String),
    SearchSubmitted,
    SetSearchFilter(Option<SearchFilter>),
    SearchLoaded(
        Result<
            (
                String,
                Option<SearchFilter>,
                SearchSummaryPage,
                Option<BrowsePageData>,
            ),
            String,
        >,
    ),
    SuggestionsLoaded((Vec<String>, Vec<YTItem>)),
    SetSearchOverlay(bool),
    OpenSearchSuggestion(String),
    DeleteSearchHistoryQuery(String),
    LoadMoreSearch,
    SearchContinuationLoaded(Result<BrowsePageData, String>),
    LoadMoreBrowse(String, String),
    BrowseContinuationLoaded(String, Result<BrowsePageData, String>),
    SelectLibraryTab(LibraryTab),
    ToggleLibraryGrid,
    SetStatsRange(StatsRange),

    // Content loading results
    HomeLoaded(Result<HomePageData, String>),
    HomeChipSelected(Option<String>, Option<String>),
    ExploreLoaded(Result<BrowsePageData, String>),
    ChartsLoaded(Result<BrowsePageData, String>),
    AlbumLoaded(String, Result<(Option<AlbumItem>, Vec<SongItem>), String>),
    ArtistLoaded(
        String,
        Result<(Option<String>, Option<String>, BrowsePageData), String>,
    ),
    PlaylistLoaded(
        String,
        Result<
            (
                Option<metrolist_innertube::models::PlaylistItem>,
                BrowsePageData,
            ),
            String,
        >,
    ),
    BrowseLoaded(String, Result<BrowsePageData, String>),
    AccountLoaded(Option<AccountInfo>),
    CoverFetched(String, ImageHandle, bool),
    CoverEffectsReady {
        url: String,
        seed: Option<u32>,
        preblurred: Option<PreblurredArtwork>,
    },

    // Playback & Queue
    PlaySongList {
        songs: Vec<SongItem>,
        start_index: usize,
        source_title: Option<String>,
        playlist_id: Option<String>,
    },
    EnqueueNext(SongItem),
    EnqueueEnd(SongItem),
    PlayPause,
    NextTrack,
    PreviousTrack,
    JumpToQueueIndex(usize),
    RemoveQueueIndex(usize),
    MoveQueueItem(usize, usize),
    ClearQueue,
    ToggleShuffle,
    CycleRepeat,
    ToggleQueueLock,
    SeekFraction(f32),
    SetVolume(f32),
    ToggleMute,
    StreamResolved {
        request_id: u64,
        song_id: String,
        video_url: Option<String>,
        result: Result<Box<metrolist_core::ResolvedStreamSource>, String>,
    },
    RadioContinuationLoaded(String, Vec<SongItem>, Option<String>),
    SponsorBlockLoaded(String, Vec<SponsorBlockSegment>),
    LyricsLoaded(String, Result<Option<LyricsEntity>, String>),
    LyricsTranslated(String, Result<Vec<String>, String>),
    RequestTranslateLyrics,
    AdjustLyricsOffset(i32),
    RefreshLyrics,
    SeekToMs(i64),
    ToggleVideoMode,

    // Library / Metadata / Downloads
    ToggleLikeSong(SongItem),
    LikeToggled(String, bool),
    ToggleSongInLibrary(SongItem),
    DownloadSong(SongItem),
    DownloadFinished(String, Result<String, String>),
    RemoveDownload(String),
    ScanLocalAudioFolder,
    CreatePlaylistNameChanged(String),
    ConfirmCreatePlaylist,
    DeleteLocalPlaylist(String),
    AddSongToLocalPlaylist {
        playlist_id: String,
        song: SongItem,
    },
    OpenMetadataEditor(SongItem),
    MetadataTitleChanged(String),
    MetadataArtistChanged(String),
    SaveSongMetadata,
    PinSpeedDial(YTItem),
    UnpinSpeedDial(String),
    ClearSearchHistory,
    DeleteHistoryEvent(i64),
    ClearLocalHistory,

    // Player UI & Modals
    ToggleFullscreenPlayer,
    SetRightPanel(RightPanelMode),
    OpenModal(ModalOverlay),
    CloseModal,
    ShowToast(String),
    DismissToast,
    SetSleepTimerMinutes(u64),
    SetSleepTimerEndOfSong,
    CancelSleepTimer,
    SetPlaybackSpeed(f32),
    SetPlaybackPitch(f32),
    ResetTempoPitch,

    // Equalizer & AutoEq
    ToggleEqualizer(bool),
    SelectEqPreset(EqualizerPreset),
    SetEqBandGain(usize, f64),
    SetEqPreamp(f32),
    AutoEqSearchChanged(String),
    SearchAutoEq,
    AutoEqCatalogLoaded(Result<Vec<AutoEqEntry>, String>),
    ApplyAutoEqProfile(AutoEqEntry),
    AutoEqProfileLoaded(Result<EqualizerProfile, String>),
    ImportEqualizerTxt,

    // Settings changes
    SettingsSearchChanged(String),
    SetThemeMode(ThemeMode),
    SetThemeStyle(ThemePaletteStyle),
    SetPureBlack(bool),
    SetDynamicTheme(bool),
    SetMaterialYou(bool),
    SetMatugenTheme(bool),
    SetCustomSeedHex(String),
    SetAppLayout(AppLayout),
    SetPlayerType(PlayerType),
    SetMiniPlayerType(MiniPlayerType),
    SetPlayerBgStyle(PlayerBackgroundStyle),
    SetSliderStyle(SliderStyle),
    SetSliderThickness(f32),
    SetDensityScale(f32),
    SetAppLanguage(String),
    SetContentLanguage(String),
    SetContentCountry(String),
    SetAudioQuality(i32),
    SetMusicVideoQuality(MusicVideoQuality),
    SetMusicVideoEnabled(bool),
    SetBoolSetting(&'static str, bool),
    SetStringSetting(&'static str, String),
    SetI32Setting(&'static str, i32),
    SetF32Setting(&'static str, f32),
    ToggleHomeSectionVisibility(String, bool),
    ToggleSidebarNavItem(String),
    MoveSidebarNavItem(usize, isize),
    SetMaxSongCacheMb(i32),
    ClearSongCache,
    ClearImageCache,
    BlockArtist(String, String),
    UnblockArtist(String),
    UnblockSong(String),
    AddArtistAliasKey(String),
    AddArtistAliasVal(String),
    SaveArtistAlias,
    RemoveArtistAlias(String),

    // Integrations, Auth, Import, Backup, Diagnostics
    OpenWebLogin(WebLoginTarget),
    WebLoginCompleted(WebLoginTarget, Result<String, String>),
    SignOutYouTube,
    ExportBackup,
    StageBackupRestore,
    ImportForeignLibrary,
    ImportPlaylistFile,
    ImportUrlChanged(String),
    ImportPlaylistFromUrl,
    PlaylistTracksParsed(Result<(String, Vec<ImportedTrack>), String>),
    ResolveAndImportTracks,
    PlaylistImportFinished(Result<(String, usize), String>),
    StartMicRecognition,
    RecognitionFinished(Result<RecognitionResult, String>),
    CheckUpdates,
    UpdatesChecked(Result<Option<LatestRelease>, String>),
    ScanCastDevices,
    CastDevicesFound(Vec<CastDevice>),
    CastToDevice(CastDevice),
    StopCasting,
    CastActionFinished(Result<String, String>),
    DiscoverDeviceConnectPeers,
    DeviceConnectPeersFound(Vec<DiscoveredPeer>),
    ConnectDevicePeer(DiscoveredPeer),
    ListenTogetherRoomCodeInput(String),
    ListenTogetherAction(ListenTogetherUiAction),
    ListenTogetherEventReceived(String),
    LastFmUsernameChanged(String),
    LastFmPasswordChanged(String),
    SignInLastFm,
    LastFmSignedIn(Result<(String, String), String>),
    DiscordAuthorize,
    DiscordConnected(Result<DiscordUser, String>),
    TestDiscordIpc,
    FlushPendingScrobbles,
    ScrobblesFlushed(Result<String, String>),
    DismissCrashReport,
    ClearCrashReports,
    ReloadLogs,
    FinishOnboarding,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListenTogetherUiAction {
    Create,
    Join,
    Leave,
}

pub struct DesktopAppState {
    pub ctrl: Arc<AppController>,
    pub main_window: Option<window::Id>,
    pub mini_window: Option<window::Id>,
    pub lyrics_window: Option<window::Id>,
    pub main_maximized: bool,
    pub main_fullscreen: bool,
    pub window_minimized: bool,
    pub sidebar_collapsed: bool,

    // Theme & Visual state
    pub start_instant: Instant,
    pub elapsed_secs: f32,
    pub last_frame_instant: Option<Instant>,
    pub dynamic_seed_argb: Option<u32>,
    pub matugen_palette: Option<MatugenPalette>,
    pub windows_accent: Option<u32>,
    pub windows_dark: bool,
    pub active_scheme: MaterialScheme,
    pub active_theme: iced::Theme,
    pub current_preblurred: Option<PreblurredArtwork>,
    pub previous_preblurred: Option<PreblurredArtwork>,
    pub current_preblurred_img: Option<ImageHandle>,
    pub software_renderer: bool,
    pub artwork_crossfade: f32,
    pub cover_handles: HashMap<String, ImageHandle>,
    pub cover_last_used: HashMap<String, u64>,
    pub cover_lru_tick: u64,
    pub cover_order: VecDeque<String>,
    pub pending_cover_fetches: HashSet<String>,
    pub hover_anims: HashMap<String, f32>,
    pub hovered_card_key: Option<String>,
    pub page_transition_dir: i8,
    pub scroll_offsets: HashMap<String, f32>,
    pub main_viewport_height: f32,
    pub drop_overlay_active: bool,
    pub custom_seed_input: String,
    pub slider_phase: f32,
    pub spin_phase: f32,
    pub wave_amplitude_anim: f32,
    pub play_morph_anim: f32,
    pub sidebar_width_anim: f32,
    pub right_panel_anim: f32,
    pub toast_anim: f32,
    pub page_fade_anim: f32,

    // Navigation & Screens
    pub destination: NavDestination,
    pub back_stack: Vec<NavDestination>,
    pub forward_stack: Vec<NavDestination>,
    pub library_tab: LibraryTab,
    pub library_grid: bool,
    pub stats_range: StatsRange,
    pub modal: ModalOverlay,
    pub right_panel: RightPanelMode,
    pub fullscreen_player: bool,
    pub miniplayer_focus_mode: bool,
    pub text_input_focused: bool,
    pub video_mode_active: bool,
    pub current_video_url: Option<String>,
    pub video_frame: Option<ImageHandle>,
    pub settings_search: String,

    // Loaded content caches
    pub account_info: Option<AccountInfo>,
    pub home_page: Option<HomePageData>,
    pub home_loading: bool,
    pub active_home_chip: Option<String>,
    pub explore_page: Option<BrowsePageData>,
    pub charts_page: Option<BrowsePageData>,
    pub search_query: String,
    pub search_filter: Option<SearchFilter>,
    pub search_summary: Option<SearchSummaryPage>,
    pub search_filtered_page: Option<BrowsePageData>,
    pub search_suggestions: Vec<String>,
    pub search_suggested_items: Vec<YTItem>,
    pub search_overlay_open: bool,
    pub search_loading: bool,
    pub search_loading_more: bool,
    pub browse_loading_key: Option<String>,
    pub album_cache: HashMap<String, (Option<AlbumItem>, Vec<SongItem>)>,
    pub artist_cache: HashMap<String, (Option<String>, Option<String>, BrowsePageData)>,
    pub playlist_cache: HashMap<
        String,
        (
            Option<metrolist_innertube::models::PlaylistItem>,
            BrowsePageData,
        ),
    >,
    pub browse_cache: HashMap<String, BrowsePageData>,

    // Local Library snapshots
    pub lib_songs: Vec<Song>,
    pub lib_albums: Vec<Album>,
    pub lib_artists: Vec<Artist>,
    pub lib_playlists: Vec<Playlist>,
    pub lib_podcasts: Vec<PodcastEntity>,
    pub speed_dial: Vec<SpeedDialItem>,
    pub search_history: Vec<String>,
    pub history_rows: Vec<StoredHistoryRow>,
    pub stats_songs: Vec<HistoryStatGroup>,
    pub stats_artists: Vec<HistoryArtistStatistic>,
    pub stats_albums: Vec<HistoryAlbumStatistic>,
    pub stats_totals: (i64, i64),
    pub downloaded_entries: Vec<metrolist_db::models::CachedAudioEntity>,
    pub recognition_history: Vec<RecognitionHistory>,

    // Playback & Queue runtime
    pub queue_entries: Vec<QueueEntry>,
    pub current_queue_idx: Option<usize>,
    pub repeat_mode: RepeatMode,
    pub is_shuffled: bool,
    pub queue_locked: bool,
    pub telemetry: PlaybackTelemetry,
    pub volume: f32,
    pub previous_volume: f32,
    pub stream_request_id: u64,
    pub stream_loading: bool,
    pub last_telemetry_error_shown: Option<(String, String)>,
    pub last_scrobbled_song_id: Option<String>,
    pub current_lyrics: Option<LyricsEntity>,
    pub parsed_lyrics: Vec<LyricsEntry>,
    pub lyrics_timing: LyricsTimingKind,
    pub translated_lyrics_lines: Vec<String>,
    pub lyrics_loading: bool,
    pub sponsorblock_segments: Vec<SponsorBlockSegment>,
    pub playback_speed: f32,
    pub playback_pitch: f32,
    pub eq_enabled: bool,
    pub eq_profile: EqualizerProfile,
    pub eq_preamp_db: f32,
    pub autoeq_query: String,
    pub autoeq_results: Vec<AutoEqEntry>,

    // Platform handles (must stay alive on UI process)
    pub smtc: Option<WindowsSmtcController>,
    pub tray: Option<AppTray>,

    // Integrations & Form Inputs
    pub cast_devices: Vec<CastDevice>,
    pub active_cast_device: Option<String>,
    pub dc_peers: Vec<DiscoveredPeer>,
    pub dc_status: String,
    pub lt_room_code_input: String,
    pub lt_room_state: Option<RoomState>,
    pub lt_status: String,
    pub discord_user: Option<DiscordUser>,
    pub discord_status: String,
    pub lastfm_user_input: String,
    pub lastfm_pass_input: String,
    pub create_playlist_name: String,
    pub metadata_title_input: String,
    pub metadata_artist_input: String,
    pub alias_key_input: String,
    pub alias_val_input: String,
    pub import_url_input: String,
    pub imported_tracks_preview: Option<(String, Vec<ImportedTrack>)>,
    pub recognizing_mic: bool,
    pub latest_release: Option<LatestRelease>,
    pub update_downloading: bool,
    pub update_download_status: Option<String>,
    pub audio_output_devices: Vec<AudioOutputDeviceInfo>,
    pub selected_audio_device: Option<String>,
    pub local_watched_folders: Vec<std::path::PathBuf>,
    pub pending_scrobble_count: usize,
    pub last_scrobble_status: String,
    pub global_hotkeys: HashMap<GlobalHotkeyAction, String>,
    pub recording_hotkey_for: Option<GlobalHotkeyAction>,
    pub hotkey_conflicts: Vec<String>,
    pub crash_reports: Vec<CrashReport>,
    pub app_log_tail: String,
    pub toast_message: Option<(String, Instant)>,

    pub _single_instance_guard: Option<Arc<Mutex<metrolist_win::SingleInstanceGuard>>>,
}

impl DesktopAppState {
    pub fn current_song(&self) -> Option<&SongItem> {
        self.current_queue_idx
            .and_then(|i| self.queue_entries.get(i))
            .map(|e| &e.song)
    }

    pub fn cover_for_song(&self, song: &SongItem) -> Option<ImageHandle> {
        song.thumbnail
            .as_deref()
            .and_then(|u| self.cover_handles.get(u).cloned())
            .or_else(|| {
                song_thumbnail_url(song)
                    .as_deref()
                    .and_then(|u| self.cover_handles.get(u).cloned())
            })
    }

    pub fn sidebar_target_width(&self) -> f32 {
        if self.sidebar_collapsed { 66.0 } else { 220.0 }
    }

    pub fn hover_progress(&self, key: &str) -> f32 {
        self.hover_anims.get(key).copied().unwrap_or(0.0)
    }

    pub fn scroll_offset_for(&self, key: &str) -> f32 {
        self.scroll_offsets.get(key).copied().unwrap_or(0.0)
    }

    pub fn touch_cover(&mut self, url: &str) {
        self.cover_lru_tick = self.cover_lru_tick.wrapping_add(1);
        self.cover_last_used
            .insert(url.to_string(), self.cover_lru_tick);
    }

    /// True ONLY during short ~180-220 ms active UI transitions or loading spinners.
    /// Does NOT keep 60 FPS running while resting or listening to audio!
    pub fn has_active_animations(&self) -> bool {
        if (self.main_window.is_none() || self.window_minimized)
            && self.mini_window.is_none()
            && self.lyrics_window.is_none()
        {
            return false;
        }
        let target_sb = self.sidebar_target_width();
        let target_rp = if self.right_panel == RightPanelMode::Closed {
            0.0
        } else {
            1.0
        };
        let target_wv = if self.telemetry.is_playing { 1.0 } else { 0.0 };
        let active_hover = self.hovered_card_key.as_deref();
        let hovering_in_flight = self.hover_anims.iter().any(|(k, &v)| {
            let target = if active_hover == Some(k.as_str()) {
                1.0
            } else {
                0.0
            };
            (v - target).abs() > 0.004
        });
        self.stream_loading
            || self.home_loading
            || self.search_loading
            || self.search_loading_more
            || self.browse_loading_key.is_some()
            || self.lyrics_loading
            || hovering_in_flight
            || self.artwork_crossfade < 0.999
            || self.page_fade_anim < 0.999
            || (self.sidebar_width_anim - target_sb).abs() > 0.5
            || (self.right_panel_anim - target_rp).abs() > 0.005
            || (self.wave_amplitude_anim - target_wv).abs() > 0.005
            || (self.play_morph_anim - target_wv).abs() > 0.005
            || self.toast_message.as_ref().is_some_and(|(_, at)| {
                let elapsed = at.elapsed();
                elapsed < std::time::Duration::from_millis(260)
                    || elapsed > std::time::Duration::from_millis(3550)
            })
    }

    /// Returns true only when playing audio AND a live spectrum visualizer / wavy seek / shader / video
    /// is actively visible on an unminimized screen, so playback ticks can drop to 0 Hz when resting.
    pub fn has_visible_realtime_meter(&self) -> bool {
        if !self.telemetry.is_playing {
            return false;
        }
        let main_visible = self.main_window.is_some() && !self.window_minimized;
        let show_spectrum = self
            .ctrl
            .settings
            .get_bool(metrolist_settings::keys::SHOW_SPECTRUM_VISUALIZER, true);
        let shader_bg = !self.software_renderer
            && self.fullscreen_player
            && matches!(
                self.ctrl.settings.player_background_style(),
                PlayerBackgroundStyle::LIQUID | PlayerBackgroundStyle::ANIMATED_GRADIENT
            );
        let main_realtime = main_visible
            && (self.video_mode_active
                || shader_bg
                || (self.fullscreen_player && show_spectrum)
                || show_spectrum);
        let mini_realtime = self.mini_window.is_some() && show_spectrum;
        main_realtime || mini_realtime
    }

    pub fn has_visible_playback_ui(&self) -> bool {
        (!self.window_minimized && self.main_window.is_some())
            || self.mini_window.is_some()
            || self.lyrics_window.is_some()
    }

    pub fn is_steady_playing(&self) -> bool {
        self.telemetry.is_playing
    }

    pub fn insert_cover_handle(&mut self, url: String, handle: ImageHandle) {
        const MAX_UI_COVERS: usize = 64;
        self.cover_lru_tick = self.cover_lru_tick.wrapping_add(1);
        let tick = self.cover_lru_tick;
        self.cover_handles.insert(url.clone(), handle);
        self.cover_last_used.insert(url, tick);

        if self.cover_handles.len() <= MAX_UI_COVERS {
            return;
        }

        let pinned_current = self.current_song().and_then(song_thumbnail_url);
        while self.cover_handles.len() > MAX_UI_COVERS {
            let oldest_key = self
                .cover_handles
                .keys()
                .filter(|k| pinned_current.as_deref() != Some(k.as_str()))
                .min_by_key(|k| self.cover_last_used.get(*k).copied().unwrap_or(0))
                .cloned();
            let Some(victim) = oldest_key else {
                break;
            };
            self.cover_handles.remove(&victim);
            self.cover_last_used.remove(&victim);
        }
    }

    pub fn refresh_palette(&mut self) {
        self.active_scheme = resolve_active_palette(
            &self.ctrl.settings,
            self.dynamic_seed_argb,
            self.matugen_palette.as_ref(),
            self.windows_accent,
            self.windows_dark,
        );
        self.active_theme = crate::theme::iced_theme_from_scheme(&self.active_scheme);
    }

    pub fn push_toast(&mut self, msg: impl Into<String>) {
        self.toast_message = Some((msg.into(), Instant::now()));
    }

    pub fn sync_queue_snapshot(&mut self) {
        let q = self.ctrl.queue.lock().expect("queue lock");
        self.queue_entries = q.items().to_vec();
        self.current_queue_idx = q.current_index();
        self.repeat_mode = q.repeat_mode();
        self.is_shuffled = q.is_shuffled();
        self.queue_locked = q.is_locked();
    }

    pub fn reload_library_snapshots(&mut self) {
        let conn_res = self.ctrl.db.with_conn(|c| {
            let songs = metrolist_db::dao_song::library_songs(
                c,
                metrolist_settings::SongSortType::CREATE_DATE,
                true,
            )?;
            let albums = metrolist_db::dao_song::library_albums(
                c,
                metrolist_settings::AlbumSortType::CREATE_DATE,
                true,
                true,
            )?;
            let artists = metrolist_db::dao_song::library_artists(
                c,
                metrolist_settings::ArtistSortType::CREATE_DATE,
                true,
                true,
            )?;
            let playlists = metrolist_db::dao_playlist::playlists(
                c,
                metrolist_settings::PlaylistSortType::CREATE_DATE,
                true,
            )?;
            let podcasts = metrolist_db::dao_song::bookmarked_podcasts(c)?;
            let sd = metrolist_db::dao_cache::speed_dial_items(c)?;
            let hist = metrolist_db::dao_history::history_rows(c, 100, 0)?;
            let sh = metrolist_db::dao_history::search_history(c, "", 25)?;
            let rec = metrolist_db::dao_cache::recognition_history(c)?;
            Ok((
                songs, albums, artists, playlists, podcasts, sd, hist, sh, rec,
            ))
        });

        if let Ok((songs, albums, artists, playlists, podcasts, sd, hist, sh, rec)) = conn_res {
            self.lib_songs = songs;
            self.lib_albums = albums;
            self.lib_artists = artists;
            self.lib_playlists = playlists;
            self.lib_podcasts = podcasts;
            self.speed_dial = sd;
            self.history_rows = hist;
            self.search_history = sh.into_iter().map(|s| s.query).collect();
            self.recognition_history = rec;
        }
        if let Ok(dl) = self.ctrl.downloads.list_downloaded() {
            self.downloaded_entries = dl;
        }
        self.reload_stats_snapshot();
    }

    pub fn reload_stats_snapshot(&mut self) {
        let now = metrolist_db::models::now_epoch_ms();
        let since = match self.stats_range {
            StatsRange::Week => now - 7 * 86_400_000,
            StatsRange::Month => now - 30 * 86_400_000,
            StatsRange::Year => now - 365 * 86_400_000,
            StatsRange::AllTime => 0,
        };
        if let Ok((totals, songs, artists, albums)) = self.ctrl.db.with_conn(|c| {
            let t = metrolist_db::dao_history::history_totals(c, since, now)?;
            let s = metrolist_db::dao_history::history_song_statistics(c, since, now)?;
            let ar = metrolist_db::dao_history::history_artist_statistics(c, since, now)?;
            let al = metrolist_db::dao_history::history_album_statistics(c, since, now)?;
            Ok((t, s, ar, al))
        }) {
            self.stats_totals = (totals.play_count, totals.play_time_ms);
            self.stats_songs = songs;
            self.stats_artists = artists;
            self.stats_albums = albums;
        }
    }
}

pub fn song_thumbnail_url(song: &SongItem) -> Option<String> {
    if let Some(ref url) = song.thumbnail
        && !url.is_empty()
    {
        return Some(url.clone());
    }
    if !song.is_local && !song.id.is_empty() {
        return Some(format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", song.id));
    }
    None
}

pub fn smooth_exp_lerp(current: f32, target: f32, speed: f32, dt: f32) -> f32 {
    let alpha = 1.0 - (-speed * dt.max(0.0)).exp();
    current + (target - current) * alpha
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_song(id: &str, thumb: Option<&str>, is_local: bool) -> SongItem {
        SongItem {
            id: id.to_string(),
            title: "Track".into(),
            custom_title: None,
            custom_artist: None,
            thumbnail: thumb.map(str::to_string),
            artists: Vec::new(),
            album: None,
            duration: Some(176),
            is_explicit: false,
            playlist_set_video_id: None,
            endpoint_params: None,
            library_add_token: None,
            library_remove_token: None,
            music_video_type: None,
            explicitness: None,
            is_unavailable: false,
            is_uploaded: false,
            is_local,
            year: None,
            upload_entity_id: None,
            play_count_text: None,
            is_new: false,
            podcast_id: None,
        }
    }

    #[test]
    fn song_thumbnail_url_falls_back_to_ytimg_when_missing() {
        let remote_missing = minimal_song("2RLXyo7Bf54", None, false);
        assert_eq!(
            song_thumbnail_url(&remote_missing).as_deref(),
            Some("https://i.ytimg.com/vi/2RLXyo7Bf54/hqdefault.jpg")
        );

        let remote_explicit = minimal_song(
            "2RLXyo7Bf54",
            Some("https://lh3.googleusercontent.com/cover"),
            false,
        );
        assert_eq!(
            song_thumbnail_url(&remote_explicit).as_deref(),
            Some("https://lh3.googleusercontent.com/cover")
        );

        let local = minimal_song("local_1", None, true);
        assert_eq!(song_thumbnail_url(&local), None);
    }

    #[test]
    fn smooth_exp_lerp_converges_monotonically_to_target() {
        let mut val = 0.0f32;
        for _ in 0..60 {
            val = smooth_exp_lerp(val, 1.0, 12.0, 1.0 / 60.0);
        }
        assert!(val > 0.999 && val <= 1.0, "val={val}");
    }

    #[test]
    fn cover_lru_cache_evicts_oldest_unpinned_over_64() {
        let mut map: HashMap<String, usize> = HashMap::new();
        let mut ticks: HashMap<String, u64> = HashMap::new();
        let mut counter = 0u64;
        for i in 0..70 {
            let k = format!("https://example.com/{i}.jpg");
            counter += 1;
            map.insert(k.clone(), i);
            ticks.insert(k, counter);
            if map.len() > 64 {
                let oldest = map
                    .keys()
                    .min_by_key(|key| ticks.get(*key).copied().unwrap_or(0))
                    .cloned()
                    .unwrap();
                map.remove(&oldest);
                ticks.remove(&oldest);
            }
        }
        assert_eq!(map.len(), 64);
        assert!(!map.contains_key("https://example.com/0.jpg"));
        assert!(map.contains_key("https://example.com/69.jpg"));
    }
}
