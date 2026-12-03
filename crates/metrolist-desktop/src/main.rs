#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod icons;
mod shader_bg;
mod shortcuts;
mod state;
mod theme;
mod views;
mod widgets;

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iced::keyboard::{self, Event as KeyboardEvent};
use iced::widget::image::Handle as ImageHandle;
use iced::window::raw_window_handle::RawWindowHandle;
use iced::{Color, Element, Size, Subscription, Task, Theme, theme as iced_theme, window};

use metrolist_core::{AppController, resolve_active_palette};
use metrolist_db::backup::import_foreign_sqlite_library;
use metrolist_db::dao_cache::{insert_recognition_history, upsert_speed_dial};
use metrolist_db::dao_history::{
    clear_local_history, clear_search_history, delete_event_by_id, delete_search_history,
    insert_search_history,
};
use metrolist_db::dao_playlist::{add_song_to_playlist, delete_playlist_by_id, upsert_playlist};
use metrolist_db::dao_song::{upsert_format, upsert_song};
use metrolist_db::models::{
    FormatEntity, PlaylistEntity, RecognitionHistory, SongEntity, SpeedDialItem, now_epoch_ms,
};
use metrolist_innertube::models::{ArtistTiny, BrowsePageData, HomePageData, SongItem, YTItem};
use metrolist_integrations::cast::{
    CastDevice, CastMedia, CastProtocol, CastProxyServer, DlnaClient, FcastClient,
    GoogleCastClient, ProxySource, discover_cast_devices,
};
use metrolist_integrations::device_connect::DeviceDiscovery;
use metrolist_integrations::discord::{
    DISCORD_APP_ID, DiscordGatewayClient, DiscordIpcClient, DiscordPkceChallenge,
    DiscordTemplateConfig, build_discord_activity, build_discord_authorize_url,
    exchange_discord_code, fetch_discord_current_user,
};
use metrolist_integrations::listen_together::{
    CreateRoomPayload, JoinRoomPayload, ListenTogetherClient, ListenTogetherEvent,
    ListenTogetherMessage, UserInfo,
};
use metrolist_integrations::playlist_import::{
    AmazonMusicImporter, AppleMusicImporter, DeezerImporter, ImportedTrack, SpotifyImporter,
    UniversalPlaylistParser, parse_tidal_html, resolve_tracks_to_youtube,
};
use metrolist_integrations::scrobble::LastFmClient;
use metrolist_media::dsp::{
    EqualizerConfiguration, EqualizerPreset, EqualizerProfile, fetch_autoeq_index,
    fetch_autoeq_profile, parse_parametric_eq,
};
use metrolist_media::ffmpeg::FfmpegRunner;
use metrolist_media::player::is_local_audio_file;
use metrolist_settings::keys::{
    ARTIST_NAME_ALIASES_JSON, AUDIO_BOOST_DB, EQUALIZER_CURRENT_PROFILE_JSON, EQUALIZER_ENABLED,
    HIDE_RECENT_SEARCHES,
};
use metrolist_settings::{AppPaths, BlockedArtist, BlockedSong, NavItem};
use metrolist_win::accent::{
    MatugenPalette, default_matugen_path, prefers_dark_mode, read_windows_accent_color,
    spawn_matugen_watcher,
};
use metrolist_win::dialogs::{pick_folder, pick_open_file, pick_save_file};
use metrolist_win::identity::{
    SingleInstanceGuard, register_uri_scheme, register_windows_identity, set_process_aumid,
};
use metrolist_win::smtc::{SmtcButtonEvent, WindowsSmtcController};
use metrolist_win::tray::{AppTray, TrayCommand};
use metrolist_win::webview::{WebLoginTarget, open_login_dialog};
use metrolist_win::window_frame::{
    TaskbarCommand, TaskbarIcons, TaskbarThumbState, WindowsTaskbarController,
    apply_dwm_frame_styling, set_window_ico, update_dwm_dark_mode,
};

use crate::shader_bg::PreblurredArtwork;
use crate::shortcuts::{ShortcutAction, resolve_shortcut};
use crate::state::{
    DesktopAppState, LibraryTab, ListenTogetherUiAction, Message, ModalOverlay, NavDestination,
    RightPanelMode, SettingsPageId, StatsRange, browse_cache_key, song_thumbnail_url,
};

const APP_AUMID: &str = "com.kavesh.metrowave";
const DEFAULT_LASTFM_API_KEY: &str = "5c733c18987b84efaa99a014d7c13224";
const DEFAULT_LASTFM_SECRET: &str = "f51e4369e4a1241c587a246bc06d62e9";

type VideoFrameRx = Mutex<Option<std::sync::mpsc::Receiver<(u32, u32, Vec<u8>)>>>;

struct RuntimeHandles {
    tray_rx: Mutex<mpsc_unbounded::Rx<TrayCommand>>,
    smtc_rx: Mutex<mpsc_unbounded::Rx<SmtcButtonEvent>>,
    taskbar_tx: mpsc_unbounded::Tx<TaskbarCommand>,
    taskbar_rx: Mutex<mpsc_unbounded::Rx<TaskbarCommand>>,
    matugen_rx: Mutex<mpsc_unbounded::Rx<Option<MatugenPalette>>>,
    restore_rx: Mutex<mpsc_unbounded::Rx<Option<String>>>,
    taskbar_slot: Arc<Mutex<Option<WindowsTaskbarController>>>,
    hwnd_slot: Arc<Mutex<Option<isize>>>,

    lt_tx: tokio::sync::mpsc::UnboundedSender<ListenTogetherEvent>,
    lt_rx: Mutex<tokio::sync::mpsc::UnboundedReceiver<ListenTogetherEvent>>,
    lt_client: Mutex<Option<Arc<ListenTogetherClient>>>,

    discord_gateway: Mutex<Option<Arc<DiscordGatewayClient>>>,
    discord_ipc: Mutex<Option<DiscordIpcClient>>,
    pending_discord_pkce: Mutex<Option<DiscordPkceChallenge>>,
    last_discord_track: Mutex<Option<(String, bool)>>,

    cast_proxy: Arc<Mutex<Option<Arc<CastProxyServer>>>>,
    cast_active_gcast: Arc<Mutex<Option<Arc<GoogleCastClient>>>>,
    cast_active_fcast: Arc<Mutex<Option<Arc<FcastClient>>>>,
    cast_active_dlna: Arc<Mutex<Option<Arc<DlnaClient>>>>,

    video_stop: Arc<AtomicBool>,
    video_rx: VideoFrameRx,
    tick_count: u64,
    preloaded_song_id: Option<String>,
    last_smtc_update: Instant,
    last_cover_extract_song: Option<String>,
    last_lyrics_song: Option<String>,
    last_dwm_dark: Option<bool>,
    last_tray_tooltip: Mutex<Option<String>>,
}

mod mpsc_unbounded {
    pub type Tx<T> = tokio::sync::mpsc::UnboundedSender<T>;
    pub type Rx<T> = tokio::sync::mpsc::UnboundedReceiver<T>;
    pub fn channel<T>() -> (Tx<T>, Rx<T>) {
        tokio::sync::mpsc::unbounded_channel()
    }
}

struct DesktopApp {
    state: DesktopAppState,
    rt: RuntimeHandles,
}

fn main() -> iced::Result {
    let cli_arg = std::env::args().skip(1).find(|a| !a.starts_with("--"));
    let paths = AppPaths::resolve();
    let _ = paths.ensure_dirs();
    let _ = set_process_aumid(APP_AUMID);
    let _ = register_windows_identity(APP_AUMID, "Metrowave", None);
    if let Ok(exe) = std::env::current_exe() {
        let _ = register_uri_scheme("metrolist", "Metrowave Music Protocol", &exe);
        let _ = register_uri_scheme("metrolist-auth", "Metrowave Auth Callback", &exe);
    }

    let (restore_tx, restore_rx) = mpsc_unbounded::channel::<Option<String>>();
    let guard = match SingleInstanceGuard::try_acquire(
        &paths.state_dir,
        "metrolist",
        cli_arg.as_deref(),
        restore_tx,
    ) {
        Ok(Some(g)) => Some(Arc::new(Mutex::new(g))),
        Ok(None) => {
            // Forwarded CLI/deep-link payload to already-running instance.
            return Ok(());
        }
        Err(_) => None,
    };

    let ctrl = Arc::new(AppController::initialize(paths).expect("Failed to initialize Metrolist"));
    metrolist_win::disable_background_throttling();
    let initial_cli = cli_arg;
    let restore_rx_slot = Mutex::new(Some(restore_rx));

    let boot_fn = move || {
        let rx = restore_rx_slot
            .lock()
            .expect("restore rx slot")
            .take()
            .expect("boot called once");
        boot_app(Arc::clone(&ctrl), guard.clone(), initial_cli.clone(), rx)
    };

    iced::daemon(boot_fn, DesktopApp::update, DesktopApp::view)
        .title(DesktopApp::title)
        .subscription(DesktopApp::subscription)
        .theme(DesktopApp::theme)
        .style(|app: &DesktopApp, theme: &Theme| iced_theme::Style {
            background_color: if app.state.mini_window.is_some() && app.state.main_fullscreen {
                Color::TRANSPARENT
            } else {
                theme.palette().background
            },
            text_color: theme.palette().text,
        })
        .font(assets::WRAPPED_FLEX_TTF)
        .run()
}

fn make_window_icon() -> Option<window::Icon> {
    let (rgba, w, h) = assets::app_logo_rgba();
    window::icon::from_rgba(rgba, w, h).ok()
}

fn boot_app(
    ctrl: Arc<AppController>,
    single_instance_guard: Option<Arc<Mutex<SingleInstanceGuard>>>,
    initial_cli: Option<String>,
    restore_rx: mpsc_unbounded::Rx<Option<String>>,
) -> (DesktopApp, Task<Message>) {
    let s = &ctrl.settings;
    let win_accent = read_windows_accent_color();
    let win_dark = prefers_dark_mode();
    let active_scheme = resolve_active_palette(s, None, None, win_accent, win_dark);
    let active_theme = theme::iced_theme_from_scheme(&active_scheme);

    let eq_enabled = s.equalizer_enabled();
    let eq_preamp_db = s.audio_boost_db();
    let eq_profile: EqualizerProfile =
        serde_json::from_str(&s.get_string(EQUALIZER_CURRENT_PROFILE_JSON, ""))
            .unwrap_or_else(|_| EqualizerPreset::Flat.to_profile());

    let volume = s.volume().clamp(0.0, 1.0);
    let playback_speed = s.playback_speed();
    let playback_pitch = s.playback_pitch();
    let telemetry = ctrl.player.telemetry();

    let (tray_tx, tray_rx) = mpsc_unbounded::channel::<TrayCommand>();
    let (rgba, iw, ih) = assets::app_logo_rgba();
    let tray = AppTray::create(rgba, iw, ih, "Metrowave", tray_tx).ok();

    let (smtc_tx, smtc_rx) = mpsc_unbounded::channel::<SmtcButtonEvent>();
    let smtc = WindowsSmtcController::start(smtc_tx).ok();

    let (taskbar_tx, taskbar_rx) = mpsc_unbounded::channel::<TaskbarCommand>();
    let (matugen_tx, matugen_rx) = mpsc_unbounded::channel::<Option<MatugenPalette>>();
    if s.matugen_theme() {
        let m_path = default_matugen_path();
        if m_path.exists() {
            let _ = spawn_matugen_watcher(m_path, matugen_tx);
        }
    }

    let (lt_tx, lt_rx) = tokio::sync::mpsc::unbounded_channel();

    let crash_reports = ctrl.crash_store.list();
    let has_pending_crash = ctrl.crash_store.pending_report_id().is_some();
    let initial_modal = if has_pending_crash {
        ModalOverlay::CrashRecovery
    } else {
        ModalOverlay::None
    };

    let custom_seed_hex = format!("#{:06X}", (s.selected_theme_color() as u32) & 0xFF_FFFF);
    let log_tail = read_log_tail(&ctrl.paths.logs_dir().join("app.log"));

    let mut state = DesktopAppState {
        ctrl: Arc::clone(&ctrl),
        main_window: None,
        mini_window: None,
        main_maximized: false,
        main_fullscreen: false,
        window_minimized: false,
        sidebar_collapsed: false,
        start_instant: Instant::now(),
        elapsed_secs: 0.0,
        last_frame_instant: None,
        dynamic_seed_argb: None,
        matugen_palette: None,
        windows_accent: win_accent,
        windows_dark: win_dark,
        active_scheme,
        active_theme,
        current_preblurred: None,
        previous_preblurred: None,
        artwork_crossfade: 1.0,
        cover_handles: HashMap::new(),
        cover_order: VecDeque::new(),
        pending_cover_fetches: HashSet::new(),
        custom_seed_input: custom_seed_hex,
        slider_phase: 0.0,
        spin_phase: 0.0,
        wave_amplitude_anim: 0.0,
        play_morph_anim: 0.0,
        sidebar_width_anim: 220.0,
        right_panel_anim: 0.0,
        toast_anim: 0.0,
        page_fade_anim: 1.0,
        destination: NavDestination::Home,
        back_stack: Vec::new(),
        forward_stack: Vec::new(),
        library_tab: LibraryTab::All,
        library_grid: true,
        stats_range: StatsRange::Month,
        modal: initial_modal,
        right_panel: RightPanelMode::Closed,
        fullscreen_player: false,
        miniplayer_focus_mode: false,
        text_input_focused: false,
        video_mode_active: false,
        current_video_url: None,
        video_frame: None,
        settings_search: String::new(),
        account_info: None,
        home_page: None,
        home_loading: true,
        active_home_chip: None,
        explore_page: None,
        charts_page: None,
        search_query: String::new(),
        search_filter: None,
        search_summary: None,
        search_filtered_page: None,
        search_suggestions: Vec::new(),
        search_suggested_items: Vec::new(),
        search_overlay_open: false,
        search_loading: false,
        search_loading_more: false,
        browse_loading_key: None,
        album_cache: HashMap::new(),
        artist_cache: HashMap::new(),
        playlist_cache: HashMap::new(),
        browse_cache: HashMap::new(),
        lib_songs: Vec::new(),
        lib_albums: Vec::new(),
        lib_artists: Vec::new(),
        lib_playlists: Vec::new(),
        lib_podcasts: Vec::new(),
        speed_dial: Vec::new(),
        search_history: Vec::new(),
        history_rows: Vec::new(),
        stats_songs: Vec::new(),
        stats_artists: Vec::new(),
        stats_albums: Vec::new(),
        stats_totals: (0, 0),
        downloaded_entries: Vec::new(),
        recognition_history: Vec::new(),
        queue_entries: Vec::new(),
        current_queue_idx: None,
        repeat_mode: metrolist_settings::RepeatMode::OFF,
        is_shuffled: false,
        queue_locked: false,
        telemetry,
        volume,
        previous_volume: if volume > 0.01 { volume } else { 1.0 },
        stream_request_id: 0,
        stream_loading: false,
        last_telemetry_error_shown: None,
        last_scrobbled_song_id: None,
        current_lyrics: None,
        parsed_lyrics: Vec::new(),
        lyrics_timing: metrolist_lyrics::models::LyricsTimingKind::Plain,
        translated_lyrics_lines: Vec::new(),
        lyrics_loading: false,
        sponsorblock_segments: Vec::new(),
        playback_speed,
        playback_pitch,
        eq_enabled,
        eq_profile,
        eq_preamp_db,
        autoeq_query: String::new(),
        autoeq_results: Vec::new(),
        smtc,
        tray,
        cast_devices: Vec::new(),
        active_cast_device: None,
        dc_peers: Vec::new(),
        dc_status: "Idle".into(),
        lt_room_code_input: String::new(),
        lt_room_state: None,
        lt_status: String::new(),
        discord_user: None,
        discord_status: "Not connected".into(),
        lastfm_user_input: String::new(),
        lastfm_pass_input: String::new(),
        create_playlist_name: String::new(),
        metadata_title_input: String::new(),
        metadata_artist_input: String::new(),
        alias_key_input: String::new(),
        alias_val_input: String::new(),
        import_url_input: String::new(),
        imported_tracks_preview: None,
        recognizing_mic: false,
        latest_release: None,
        crash_reports,
        app_log_tail: log_tail,
        toast_message: None,
        _single_instance_guard: single_instance_guard,
    };

    state.sync_queue_snapshot();
    state.reload_library_snapshots();

    let (w, h) = state.ctrl.settings.saved_window_size();
    let enable_sys_frame = state.ctrl.settings.enable_system_window_frame();
    let (main_id, open_task) = window::open(window::Settings {
        size: Size::new(w as f32, h as f32),
        min_size: Some(Size::new(820.0, 560.0)),
        decorations: enable_sys_frame,
        exit_on_close_request: false,
        icon: make_window_icon(),
        ..Default::default()
    });
    state.main_window = Some(main_id);

    let rt = RuntimeHandles {
        tray_rx: Mutex::new(tray_rx),
        smtc_rx: Mutex::new(smtc_rx),
        taskbar_tx,
        taskbar_rx: Mutex::new(taskbar_rx),
        matugen_rx: Mutex::new(matugen_rx),
        restore_rx: Mutex::new(restore_rx),
        taskbar_slot: Arc::new(Mutex::new(None)),
        hwnd_slot: Arc::new(Mutex::new(None)),
        lt_tx,
        lt_rx: Mutex::new(lt_rx),
        lt_client: Mutex::new(None),
        discord_gateway: Mutex::new(None),
        discord_ipc: Mutex::new(None),
        pending_discord_pkce: Mutex::new(None),
        last_discord_track: Mutex::new(None),
        cast_proxy: Arc::new(Mutex::new(None)),
        cast_active_gcast: Arc::new(Mutex::new(None)),
        cast_active_fcast: Arc::new(Mutex::new(None)),
        cast_active_dlna: Arc::new(Mutex::new(None)),
        video_stop: Arc::new(AtomicBool::new(false)),
        video_rx: Mutex::new(None),
        tick_count: 0,
        preloaded_song_id: None,
        last_smtc_update: Instant::now(),
        last_cover_extract_song: None,
        last_lyrics_song: None,
        last_dwm_dark: Some(state.active_scheme.is_dark),
        last_tray_tooltip: Mutex::new(None),
    };

    let mut app = DesktopApp { state, rt };
    let mut tasks = vec![open_task.map(Message::MainWindowOpened)];

    // Preload artwork for restored queue items and pinned speed dial
    let mut startup_urls: Vec<String> = app
        .state
        .queue_entries
        .iter()
        .filter_map(|e| song_thumbnail_url(&e.song))
        .collect();
    startup_urls.extend(
        app.state
            .speed_dial
            .iter()
            .filter_map(|sd| sd.thumbnail_url.clone()),
    );
    if !startup_urls.is_empty() {
        tasks.push(app.fetch_missing_covers(startup_urls));
    }

    // Startup background loads
    let c_home = Arc::clone(&ctrl);
    tasks.push(Task::perform(
        async move {
            c_home
                .load_home(None, None)
                .await
                .map_err(|e| e.to_string())
        },
        Message::HomeLoaded,
    ));

    if !ctrl.settings.inner_tube_cookie().is_empty() {
        let c_acc = Arc::clone(&ctrl);
        tasks.push(Task::perform(
            async move { c_acc.youtube.account_info().await.ok().flatten() },
            Message::AccountLoaded,
        ));
    }

    if ctrl.settings.get_bool("scrobbleEnabled", false) {
        let c_scr = Arc::clone(&ctrl);
        tasks.push(Task::perform(
            async move {
                c_scr
                    .flush_offline_scrobbles()
                    .await
                    .map(|s| format!("Flushed {} scrobbles", s.sent))
                    .map_err(|e| e.to_string())
            },
            Message::ScrobblesFlushed,
        ));
    }

    if let Some(arg) = initial_cli {
        let deep_task = app.handle_forwarded_uri(&arg);
        tasks.push(deep_task);
    }

    (app, Task::batch(tasks))
}

impl DesktopApp {
    fn title(&self, id: window::Id) -> String {
        if Some(id) == self.state.mini_window {
            if let Some(s) = self.state.current_song() {
                return format!("{} - Metrowave Mini", s.title);
            }
            return "Metrowave Miniplayer".into();
        }
        if let Some(s) = self.state.current_song() {
            format!("{} - Metrowave", s.title)
        } else {
            "Metrowave".into()
        }
    }

    fn theme(&self, _id: window::Id) -> Theme {
        self.state.active_theme.clone()
    }

    fn subscription(&self) -> Subscription<Message> {
        let ticker = if self.state.has_active_animations() {
            window::frames().map(|_| Message::Tick)
        } else if self.state.is_steady_playing() {
            iced::time::every(Duration::from_millis(125)).map(|_| Message::Tick)
        } else {
            iced::time::every(Duration::from_millis(400)).map(|_| Message::Tick)
        };
        Subscription::batch([
            ticker,
            window::events().map(|(id, ev)| Message::WindowEvent(id, ev)),
            keyboard::listen().filter_map(|ev| match ev {
                KeyboardEvent::KeyPressed {
                    key,
                    physical_key,
                    modifiers,
                    ..
                } => Some(Message::KeyboardShortcut(key, physical_key, modifiers)),
                _ => None,
            }),
        ])
    }

    fn view(&self, id: window::Id) -> Element<'_, Message> {
        if Some(id) == self.state.mini_window {
            views::miniplayer::view_miniplayer_window(&self.state)
        } else {
            views::shell::view_main_window(&self.state)
        }
    }

    fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Noop => Task::none(),
            Message::Tick => self.handle_tick(),

            Message::MainWindowOpened(id) => {
                self.state.main_window = Some(id);
                self.state.window_minimized = false;
                let slot_tb = Arc::clone(&self.rt.taskbar_slot);
                let slot_hwnd = Arc::clone(&self.rt.hwnd_slot);
                let tx_tb = self.rt.taskbar_tx.clone();
                let dark = self.state.active_scheme.is_dark;
                let attach = window::run(id, move |w| {
                    if let Ok(wh) = w.window_handle()
                        && let RawWindowHandle::Win32(h) = wh.as_raw()
                    {
                        let hwnd = h.hwnd.get();
                        *slot_hwnd.lock().expect("hwnd slot") = Some(hwnd);
                        let _ = apply_dwm_frame_styling(hwnd, dark);
                        set_window_ico(hwnd, assets::APP_ICO);
                        let icons = TaskbarIcons {
                            prev: assets::THUMB_PREV_ICO.to_vec(),
                            play: assets::THUMB_PLAY_ICO.to_vec(),
                            pause: assets::THUMB_PAUSE_ICO.to_vec(),
                            next: assets::THUMB_NEXT_ICO.to_vec(),
                        };
                        if let Ok(ctrl) = WindowsTaskbarController::attach(hwnd, icons, tx_tb) {
                            *slot_tb.lock().expect("taskbar slot") = Some(ctrl);
                        }
                    }
                });
                attach.discard()
            }

            Message::MiniWindowOpened(id) => {
                self.state.mini_window = Some(id);
                let dark = self.state.active_scheme.is_dark;
                window::run(id, move |w| {
                    if let Ok(wh) = w.window_handle()
                        && let RawWindowHandle::Win32(h) = wh.as_raw()
                    {
                        let hwnd = h.hwnd.get();
                        let _ = apply_dwm_frame_styling(hwnd, dark);
                        set_window_ico(hwnd, assets::APP_ICO);
                    }
                })
                .discard()
            }

            Message::WindowEvent(id, ev) => self.handle_window_event(id, ev),
            Message::KeyboardShortcut(key, phys, mods) => {
                self.handle_keyboard_shortcut(key, phys, mods)
            }

            Message::DragMainWindow => self
                .state
                .main_window
                .map(window::drag)
                .unwrap_or_else(Task::none),
            Message::DragMiniWindow => self
                .state
                .mini_window
                .map(window::drag)
                .unwrap_or_else(Task::none),
            Message::MinimizeMainWindow => {
                self.state.window_minimized = true;
                self.state
                    .main_window
                    .map(|id| window::minimize(id, true))
                    .unwrap_or_else(Task::none)
            }
            Message::ToggleMaximizeMainWindow => {
                self.state.main_maximized = !self.state.main_maximized;
                self.state
                    .main_window
                    .map(window::toggle_maximize)
                    .unwrap_or_else(Task::none)
            }
            Message::CloseMainWindow => {
                if let Some(id) = self.state.main_window {
                    return self.handle_main_close_request(id);
                }
                Task::none()
            }
            Message::ToggleNativeFullscreen => {
                self.state.main_fullscreen = !self.state.main_fullscreen;
                let mode = if self.state.main_fullscreen {
                    window::Mode::Fullscreen
                } else {
                    window::Mode::Windowed
                };
                self.state
                    .main_window
                    .map(|id| window::set_mode(id, mode))
                    .unwrap_or_else(Task::none)
            }
            Message::ToggleSidebar => {
                self.state.sidebar_collapsed = !self.state.sidebar_collapsed;
                Task::none()
            }
            Message::ToggleMiniplayer => {
                if let Some(mid) = self.state.mini_window.take() {
                    return window::close(mid);
                }
                self.open_miniplayer_window()
            }
            Message::ToggleMiniplayerFocusMode => {
                self.state.miniplayer_focus_mode = !self.state.miniplayer_focus_mode;
                Task::none()
            }
            Message::CloseMiniplayer => {
                if let Some(mid) = self.state.mini_window.take() {
                    return window::close(mid);
                }
                Task::none()
            }
            Message::FocusMainFromMiniplayer => {
                self.state.window_minimized = false;
                if let Some(id) = self.state.main_window {
                    Task::batch([window::minimize(id, false), window::gain_focus(id)])
                } else {
                    self.reopen_main_window()
                }
            }

            Message::Navigate(dest) => self.navigate_to(dest),
            Message::NavigateBack => {
                if let Some(prev) = self.state.back_stack.pop() {
                    let cur = std::mem::replace(&mut self.state.destination, prev.clone());
                    self.state.forward_stack.push(cur);
                    return self.ensure_destination_loaded(&prev);
                }
                Task::none()
            }
            Message::NavigateForward => {
                if let Some(next) = self.state.forward_stack.pop() {
                    let cur = std::mem::replace(&mut self.state.destination, next.clone());
                    self.state.back_stack.push(cur);
                    return self.ensure_destination_loaded(&next);
                }
                Task::none()
            }
            Message::RefreshCurrent => {
                let d = self.state.destination.clone();
                self.force_reload_destination(&d)
            }
            Message::SearchInputChanged(q) => {
                self.state.search_query = q.clone();
                self.state.search_overlay_open = true;
                if q.trim().is_empty() {
                    self.state.search_suggestions.clear();
                    self.state.search_suggested_items.clear();
                    return Task::none();
                }
                let ctrl = Arc::clone(&self.state.ctrl);
                Task::perform(
                    async move {
                        ctrl.youtube
                            .search_suggestions(&q)
                            .await
                            .unwrap_or_default()
                    },
                    Message::SuggestionsLoaded,
                )
            }
            Message::SearchSubmitted => {
                let q = self.state.search_query.trim().to_string();
                self.state.search_overlay_open = false;
                if q.is_empty() {
                    return Task::none();
                }
                if !self
                    .state
                    .ctrl
                    .settings
                    .get_bool(HIDE_RECENT_SEARCHES, false)
                {
                    let _ = self
                        .state
                        .ctrl
                        .db
                        .with_conn(|c| insert_search_history(c, &q));
                    self.state.reload_library_snapshots();
                }
                self.state.search_suggestions.clear();
                self.state.search_suggested_items.clear();
                self.navigate_to(NavDestination::Search(q))
            }
            Message::SetSearchOverlay(open) => {
                self.state.search_overlay_open = open;
                Task::none()
            }
            Message::OpenSearchSuggestion(q) => {
                self.state.search_query = q;
                self.update(Message::SearchSubmitted)
            }
            Message::DeleteSearchHistoryQuery(q) => {
                let _ = self
                    .state
                    .ctrl
                    .db
                    .with_conn(|c| delete_search_history(c, &q));
                self.state.reload_library_snapshots();
                Task::none()
            }
            Message::LoadMoreSearch => {
                if self.state.search_loading_more {
                    return Task::none();
                }
                let Some(tok) = self
                    .state
                    .search_filtered_page
                    .as_ref()
                    .and_then(|p| p.continuation.clone())
                else {
                    return Task::none();
                };
                self.state.search_loading_more = true;
                let ctrl = Arc::clone(&self.state.ctrl);
                Task::perform(
                    async move {
                        ctrl.youtube
                            .search_continuation(&tok)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::SearchContinuationLoaded,
                )
            }
            Message::SearchContinuationLoaded(res) => {
                self.state.search_loading_more = false;
                match res {
                    Ok(mut next_page) => {
                        let urls = collect_browse_cover_urls(&next_page);
                        if let Some(ref mut page) = self.state.search_filtered_page {
                            if self.state.search_filter
                                == Some(metrolist_innertube::models::SearchFilter::Video)
                            {
                                for sec in &mut next_page.sections {
                                    for it in &mut sec.items {
                                        if let YTItem::Song(s) = it
                                            && s.music_video_type.is_none()
                                        {
                                            s.music_video_type = Some(
                                                metrolist_innertube::models::MUSIC_VIDEO_TYPE_UNSPECIFIED_VIDEO
                                                    .to_string(),
                                            );
                                        }
                                    }
                                }
                            }
                            if let Some(first_sec) = page.sections.first_mut() {
                                let mut seen: HashSet<String> =
                                    first_sec.items.iter().map(|i| i.id().to_string()).collect();
                                for sec in next_page.sections {
                                    for item in sec.items {
                                        if seen.insert(item.id().to_string()) {
                                            first_sec.items.push(item);
                                        }
                                    }
                                }
                            } else {
                                page.sections = next_page.sections;
                            }
                            page.continuation = next_page.continuation;
                        }
                        self.fetch_missing_covers(urls)
                    }
                    Err(e) => {
                        self.state.push_toast(format!("Load more failed: {e}"));
                        Task::none()
                    }
                }
            }
            Message::LoadMoreBrowse(key, tok) => {
                if self.state.browse_loading_key.is_some() {
                    return Task::none();
                }
                self.state.browse_loading_key = Some(key.clone());
                let ctrl = Arc::clone(&self.state.ctrl);
                Task::perform(
                    async move {
                        let res = ctrl
                            .youtube
                            .browse_continuation(&tok)
                            .await
                            .map_err(|e| e.to_string());
                        (key, res)
                    },
                    |(k, r)| Message::BrowseContinuationLoaded(k, r),
                )
            }
            Message::BrowseContinuationLoaded(key, res) => {
                self.state.browse_loading_key = None;
                match res {
                    Ok(next_page) => {
                        let urls = collect_browse_cover_urls(&next_page);
                        if let Some(page) = self.state.browse_cache.get_mut(&key) {
                            if let Some(first_sec) = page.sections.first_mut()
                                && next_page.sections.len() == 1
                                && first_sec.title.is_empty()
                            {
                                let mut seen: HashSet<String> =
                                    first_sec.items.iter().map(|i| i.id().to_string()).collect();
                                for sec in next_page.sections {
                                    for item in sec.items {
                                        if seen.insert(item.id().to_string()) {
                                            first_sec.items.push(item);
                                        }
                                    }
                                }
                            } else {
                                page.sections.extend(next_page.sections);
                            }
                            page.continuation = next_page.continuation;
                        }
                        self.fetch_missing_covers(urls)
                    }
                    Err(e) => {
                        self.state.push_toast(format!("Load more failed: {e}"));
                        Task::none()
                    }
                }
            }
            Message::SetSearchFilter(f) => {
                self.state.search_filter = f;
                if let NavDestination::Search(ref q) = self.state.destination {
                    return self.run_search(q.clone(), f);
                }
                Task::none()
            }
            Message::SearchLoaded(res) => {
                self.state.search_loading = false;
                match res {
                    Ok((q, filter, summary, filtered_page)) => {
                        self.state.search_query = q;
                        self.state.search_filter = filter;
                        let mut urls = Vec::new();
                        if filtered_page.is_some() {
                            self.state.search_filtered_page = filtered_page;
                            if let Some(ref fp) = self.state.search_filtered_page {
                                urls.extend(collect_browse_cover_urls(fp));
                            }
                        } else {
                            urls.extend(collect_search_cover_urls(&summary));
                            self.state.search_summary = Some(summary);
                            self.state.search_filtered_page = None;
                        }
                        self.fetch_missing_covers(urls)
                    }
                    Err(e) => {
                        self.state.push_toast(format!("Search failed: {e}"));
                        Task::none()
                    }
                }
            }
            Message::SuggestionsLoaded((queries, items)) => {
                let mut urls = Vec::new();
                for it in &items {
                    if let Some(u) = it.thumbnail() {
                        urls.push(u.to_string());
                    }
                }
                self.state.search_suggestions = queries;
                self.state.search_suggested_items = items;
                self.fetch_missing_covers(urls)
            }
            Message::SelectLibraryTab(t) => {
                self.state.library_tab = t;
                Task::none()
            }
            Message::ToggleLibraryGrid => {
                self.state.library_grid = !self.state.library_grid;
                Task::none()
            }
            Message::SetStatsRange(r) => {
                self.state.stats_range = r;
                self.state.reload_stats_snapshot();
                Task::none()
            }

            Message::HomeLoaded(res) => {
                self.state.home_loading = false;
                match res {
                    Ok(home) => {
                        let urls = collect_home_cover_urls(&home);
                        self.state.home_page = Some(home);
                        self.fetch_missing_covers(urls)
                    }
                    Err(e) => {
                        self.state.push_toast(format!("Home load error: {e}"));
                        Task::none()
                    }
                }
            }
            Message::HomeChipSelected(title, params) => {
                self.state.active_home_chip = title;
                self.state.home_loading = true;
                let ctrl = Arc::clone(&self.state.ctrl);
                Task::perform(
                    async move {
                        ctrl.load_home(None, params.as_deref())
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::HomeLoaded,
                )
            }
            Message::ExploreLoaded(res) => match res {
                Ok(page) => {
                    let urls = collect_browse_cover_urls(&page);
                    self.state.explore_page = Some(page);
                    self.fetch_missing_covers(urls)
                }
                Err(e) => {
                    self.state.push_toast(format!("Explore load error: {e}"));
                    Task::none()
                }
            },
            Message::ChartsLoaded(res) => match res {
                Ok(page) => {
                    let urls = collect_browse_cover_urls(&page);
                    self.state.charts_page = Some(page);
                    self.fetch_missing_covers(urls)
                }
                Err(e) => {
                    self.state.push_toast(format!("Charts load error: {e}"));
                    Task::none()
                }
            },
            Message::AlbumLoaded(id, res) => match res {
                Ok((alb, songs)) => {
                    let mut urls = Vec::new();
                    if let Some(ref a) = alb
                        && let Some(ref u) = a.thumbnail
                    {
                        urls.push(u.clone());
                    }
                    for s in &songs {
                        if let Some(u) = song_thumbnail_url(s) {
                            urls.push(u);
                        }
                    }
                    self.state.album_cache.insert(id, (alb, songs));
                    self.fetch_missing_covers(urls)
                }
                Err(e) => {
                    self.state.push_toast(format!("Album error: {e}"));
                    Task::none()
                }
            },
            Message::ArtistLoaded(id, res) => match res {
                Ok((desc, thumb, page)) => {
                    let mut urls = collect_browse_cover_urls(&page);
                    if let Some(ref u) = thumb {
                        urls.push(u.clone());
                    }
                    self.state.artist_cache.insert(id, (desc, thumb, page));
                    self.fetch_missing_covers(urls)
                }
                Err(e) => {
                    self.state.push_toast(format!("Artist error: {e}"));
                    Task::none()
                }
            },
            Message::PlaylistLoaded(id, res) => match res {
                Ok((pl, page)) => {
                    let mut urls = collect_browse_cover_urls(&page);
                    if let Some(ref p) = pl
                        && let Some(ref u) = p.thumbnail
                    {
                        urls.push(u.clone());
                    }
                    self.state.playlist_cache.insert(id, (pl, page));
                    self.fetch_missing_covers(urls)
                }
                Err(e) => {
                    self.state.push_toast(format!("Playlist error: {e}"));
                    Task::none()
                }
            },
            Message::BrowseLoaded(id, res) => match res {
                Ok(page) => {
                    let urls = collect_browse_cover_urls(&page);
                    self.state.browse_cache.insert(id, page);
                    self.fetch_missing_covers(urls)
                }
                Err(e) => {
                    self.state.push_toast(format!("Browse error: {e}"));
                    Task::none()
                }
            },
            Message::AccountLoaded(acc) => {
                let mut urls = Vec::new();
                if let Some(ref a) = acc
                    && let Some(ref u) = a.thumbnail_url
                {
                    urls.push(u.clone());
                }
                self.state.account_info = acc;
                self.fetch_missing_covers(urls)
            }
            Message::CoverFetched(url, handle, is_ready) => {
                self.state.pending_cover_fetches.remove(&url);
                if is_ready {
                    self.state.insert_cover_handle(url.clone(), handle);
                }

                if is_ready
                    && let Some(cur) = self.state.current_song()
                    && song_thumbnail_url(cur).as_deref() == Some(url.as_str())
                {
                    return self.spawn_cover_art_effects(url);
                }
                Task::none()
            }
            Message::CoverEffectsReady {
                url,
                seed,
                preblurred,
            } => {
                if self.rt.last_cover_extract_song.as_deref() == Some(url.as_str()) {
                    if let Some(s) = seed {
                        self.state.dynamic_seed_argb = Some(s);
                        self.refresh_theme_and_dwm();
                    }
                    if let Some(pre) = preblurred {
                        self.state.previous_preblurred = self.state.current_preblurred.take();
                        self.state.current_preblurred = Some(pre);
                        self.state.artwork_crossfade = 0.0;
                    }
                }
                Task::none()
            }

            // Playback & Queue
            Message::PlaySongList {
                songs,
                start_index,
                source_title,
                playlist_id,
            } => {
                if songs.is_empty() {
                    return Task::none();
                }
                {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.play_list(songs, start_index, source_title, playlist_id);
                }
                self.state.sync_queue_snapshot();
                self.start_current_track(true)
            }
            Message::EnqueueNext(song) => {
                {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.enqueue_next(vec![song.clone()], None);
                }
                self.state.sync_queue_snapshot();
                self.state
                    .push_toast(format!("Playing next: {}", song.title));
                self.broadcast_smtc();
                Task::none()
            }
            Message::EnqueueEnd(song) => {
                {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.enqueue_end(vec![song.clone()], None);
                }
                self.state.sync_queue_snapshot();
                self.state
                    .push_toast(format!("Added to queue: {}", song.title));
                self.broadcast_smtc();
                Task::none()
            }
            Message::PlayPause => self.toggle_play_pause(),
            Message::NextTrack => self.advance_next_track(),
            Message::PreviousTrack => self.step_previous_track(),
            Message::JumpToQueueIndex(idx) => {
                let jumped = {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.jump_to(idx).is_some()
                };
                if jumped {
                    self.state.sync_queue_snapshot();
                    self.start_current_track(true)
                } else {
                    Task::none()
                }
            }
            Message::RemoveQueueIndex(idx) => {
                {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.remove_at(idx);
                }
                self.state.sync_queue_snapshot();
                self.broadcast_smtc();
                Task::none()
            }
            Message::MoveQueueItem(from, to) => {
                {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.move_item(from, to);
                }
                self.state.sync_queue_snapshot();
                Task::none()
            }
            Message::ClearQueue => {
                {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.clear();
                }
                self.state.ctrl.player.stop();
                self.stop_video_pipe();
                self.state.sync_queue_snapshot();
                self.broadcast_smtc();
                Task::none()
            }
            Message::ToggleShuffle => {
                let legacy = self.state.ctrl.settings.use_legacy_shuffle();
                {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.toggle_shuffle(legacy);
                }
                self.state.sync_queue_snapshot();
                Task::none()
            }
            Message::CycleRepeat => {
                {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.cycle_repeat();
                }
                self.state.sync_queue_snapshot();
                Task::none()
            }
            Message::ToggleQueueLock => {
                let next_locked = !self.state.queue_locked;
                {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.set_locked(next_locked);
                }
                self.state.sync_queue_snapshot();
                Task::none()
            }
            Message::SeekFraction(frac) => {
                let dur = self.state.telemetry.duration_ms.max(0);
                let target = ((dur as f64) * f64::from(frac.clamp(0.0, 1.0))).round() as i64;
                self.state.ctrl.player.seek_ms(target);
                Task::none()
            }
            Message::SeekToMs(ms) => {
                self.state.ctrl.player.seek_ms(ms.max(0));
                Task::none()
            }
            Message::SetVolume(vol) => {
                let v = vol.clamp(0.0, 1.0);
                if v > 0.01 {
                    self.state.previous_volume = v;
                }
                self.state.volume = v;
                self.state.ctrl.player.set_volume(v);
                self.state.ctrl.settings.set_volume(v);
                if v <= 0.001 && self.state.ctrl.settings.get_bool("pauseOnMute", false) {
                    self.state.ctrl.player.pause();
                }
                Task::none()
            }
            Message::ToggleMute => {
                let next = if self.state.volume > 0.01 {
                    self.state.previous_volume = self.state.volume;
                    0.0
                } else {
                    self.state.previous_volume.clamp(0.05, 1.0)
                };
                self.update(Message::SetVolume(next))
            }
            Message::StreamResolved {
                request_id,
                song_id,
                video_url,
                result,
            } => {
                if request_id != self.state.stream_request_id {
                    return Task::none();
                }
                self.state.stream_loading = false;
                let _ = self.state.ctrl.log_writer.append_line(
                    "INFO",
                    "Player",
                    &format!(
                        "Resolved stream for {song_id} (has_video={})",
                        video_url.is_some()
                    ),
                );
                match result {
                    Ok(src) => {
                        self.state.ctrl.player.load(src.spec.clone(), true);
                        self.state.current_video_url = src.video_url.clone();
                        self.state.video_frame = None;
                        self.state.last_scrobbled_song_id = None;
                        self.rt.preloaded_song_id = None;

                        let mut tasks = Vec::new();
                        if let Some((url, headers, ext)) = src.cache_download_url
                            && let Some(cs) = self.state.current_song().cloned()
                        {
                            let ctrl = Arc::clone(&self.state.ctrl);
                            let mime = src.mime_type.clone();
                            tasks.push(Task::perform(
                                async move {
                                    let _ = ctrl
                                        .fetch_and_cache_stream(
                                            &cs,
                                            &url,
                                            &headers,
                                            &ext,
                                            mime.as_deref(),
                                        )
                                        .await;
                                },
                                |_| Message::Noop,
                            ));
                        }
                        if self.state.video_mode_active
                            && let Some(ref vurl) = self.state.current_video_url
                        {
                            self.start_video_pipe(vurl);
                        }
                        self.broadcast_smtc();
                        self.update_discord_presence();
                        Task::batch(tasks)
                    }
                    Err(e) => {
                        self.state.push_toast(format!("Stream error: {e}"));
                        Task::none()
                    }
                }
            }
            Message::RadioContinuationLoaded(_seed_id, items, cont) => {
                {
                    let mut q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.append_recommendations(items.clone(), cont);
                }
                self.state.sync_queue_snapshot();
                let urls: Vec<String> = items.iter().filter_map(|s| s.thumbnail.clone()).collect();
                self.fetch_missing_covers(urls)
            }
            Message::SponsorBlockLoaded(sid, segs) => {
                if self.state.current_song().is_some_and(|s| s.id == sid) {
                    self.state.sponsorblock_segments = segs;
                }
                Task::none()
            }
            Message::LyricsLoaded(sid, res) => {
                self.state.lyrics_loading = false;
                if self.state.current_song().is_none_or(|s| s.id != sid) {
                    return Task::none();
                }
                match res {
                    Ok(Some(entity)) => {
                        let (parsed, kind) = self.state.ctrl.parse_and_romanize_lyrics(&entity);
                        self.state.current_lyrics = Some(entity);
                        self.state.parsed_lyrics = parsed;
                        self.state.lyrics_timing = kind;
                    }
                    Ok(None) => {
                        self.state.current_lyrics = None;
                        self.state.parsed_lyrics.clear();
                    }
                    Err(e) => {
                        self.state.push_toast(format!("Lyrics error: {e}"));
                    }
                }
                Task::none()
            }
            Message::RequestTranslateLyrics => {
                let Some(song) = self.state.current_song().cloned() else {
                    return Task::none();
                };
                if self.state.parsed_lyrics.is_empty() {
                    return Task::none();
                }
                let lines: Vec<String> = self
                    .state
                    .parsed_lyrics
                    .iter()
                    .map(|l| l.text.clone())
                    .collect();
                let ctrl = Arc::clone(&self.state.ctrl);
                let sid = song.id.clone();
                Task::perform(
                    async move {
                        let res = ctrl
                            .translate_lyrics_for_song(&sid, &lines)
                            .await
                            .map_err(|e| e.to_string());
                        (sid, res)
                    },
                    |(id, res)| Message::LyricsTranslated(id, res),
                )
            }
            Message::LyricsTranslated(sid, res) => {
                if self.state.current_song().is_some_and(|s| s.id == sid) {
                    match res {
                        Ok(lines) => self.state.translated_lyrics_lines = lines,
                        Err(e) => self.state.push_toast(format!("Translation failed: {e}")),
                    }
                }
                Task::none()
            }
            Message::AdjustLyricsOffset(delta_ms) => {
                let key = metrolist_settings::keys::GLOBAL_LYRICS_OFFSET_MS;
                let cur = self.state.ctrl.settings.get_i32(key, 0);
                self.state.ctrl.settings.set_i32(key, cur + delta_ms);
                Task::none()
            }
            Message::RefreshLyrics => {
                self.rt.last_lyrics_song = None;
                if let Some(song) = self.state.current_song().cloned() {
                    return self.fetch_lyrics_task(song);
                }
                Task::none()
            }
            Message::ToggleVideoMode => {
                self.state.video_mode_active = !self.state.video_mode_active;
                if self.state.video_mode_active {
                    self.state.fullscreen_player = true;
                    if let Some(ref vurl) = self.state.current_video_url {
                        self.start_video_pipe(vurl);
                    } else if self.state.current_song().is_some() {
                        // Re-resolve current song with video enabled
                        self.state
                            .ctrl
                            .settings
                            .set_bool(metrolist_settings::keys::MUSIC_VIDEO_PLAYBACK_ENABLED, true);
                        return self.start_current_track(true);
                    }
                } else {
                    self.stop_video_pipe();
                }
                Task::none()
            }

            // Library / Metadata / Downloads
            Message::ToggleLikeSong(song) => {
                let ctrl = Arc::clone(&self.state.ctrl);
                let sid = song.id.clone();
                Task::perform(
                    async move {
                        let liked = ctrl.toggle_song_like(&song).await.unwrap_or(false);
                        (sid, liked)
                    },
                    |(id, liked)| Message::LikeToggled(id, liked),
                )
            }
            Message::LikeToggled(_id, liked) => {
                self.state.reload_library_snapshots();
                self.state.push_toast(if liked {
                    "Added to Liked Songs"
                } else {
                    "Removed from Liked Songs"
                });
                Task::none()
            }
            Message::ToggleSongInLibrary(song) => {
                let in_lib = self.state.ctrl.toggle_song_library(&song).unwrap_or(false);
                self.state.reload_library_snapshots();
                self.state.push_toast(if in_lib {
                    "Saved to Library"
                } else {
                    "Removed from Library"
                });
                Task::none()
            }
            Message::DownloadSong(song) => {
                let ctrl = Arc::clone(&self.state.ctrl);
                let sid = song.id.clone();
                self.state
                    .push_toast(format!("Downloading {}...", song.title));
                Task::perform(
                    async move {
                        let res = ctrl
                            .download_song(&song)
                            .await
                            .map(|p| p.display().to_string())
                            .map_err(|e| e.to_string());
                        (sid, res)
                    },
                    |(id, res)| Message::DownloadFinished(id, res),
                )
            }
            Message::DownloadFinished(_id, res) => {
                self.state.reload_library_snapshots();
                match res {
                    Ok(_) => self.state.push_toast("Download complete"),
                    Err(e) => self.state.push_toast(format!("Download failed: {e}")),
                }
                Task::none()
            }
            Message::RemoveDownload(id) => {
                let _ = self.state.ctrl.downloads.remove_download(&id);
                self.state.reload_library_snapshots();
                self.state.push_toast("Removed download");
                Task::none()
            }
            Message::ScanLocalAudioFolder => {
                if let Some(folder) = pick_folder("Select Local Audio Folder") {
                    let count = scan_local_folder_into_db(&self.state.ctrl, &folder);
                    self.state.reload_library_snapshots();
                    self.state
                        .push_toast(format!("Imported {count} local audio track(s)"));
                }
                Task::none()
            }
            Message::CreatePlaylistNameChanged(name) => {
                self.state.create_playlist_name = name;
                Task::none()
            }
            Message::ConfirmCreatePlaylist => {
                let name = self.state.create_playlist_name.trim().to_string();
                if name.is_empty() {
                    return Task::none();
                }
                let id = format!("LP_LOCAL_{}", now_epoch_ms());
                let mut pl = PlaylistEntity::new(id, &name);
                pl.is_local = true;
                let _ = self.state.ctrl.db.with_conn(|c| upsert_playlist(c, &pl));
                self.state.create_playlist_name.clear();
                self.state.modal = ModalOverlay::None;
                self.state.reload_library_snapshots();
                self.state.push_toast(format!("Created playlist '{name}'"));
                Task::none()
            }
            Message::DeleteLocalPlaylist(id) => {
                let _ = self
                    .state
                    .ctrl
                    .db
                    .with_conn(|c| delete_playlist_by_id(c, &id));
                if let NavDestination::LocalPlaylist(ref cur_id) = self.state.destination
                    && cur_id == &id
                {
                    self.state.destination = NavDestination::Library;
                }
                self.state.reload_library_snapshots();
                Task::none()
            }
            Message::AddSongToLocalPlaylist { playlist_id, song } => {
                let _ = self.state.ctrl.upsert_song_item(&song);
                let _ = self.state.ctrl.db.transaction(|c| {
                    add_song_to_playlist(
                        c,
                        &playlist_id,
                        &song.id,
                        song.playlist_set_video_id.as_deref(),
                    )
                });
                self.state.modal = ModalOverlay::None;
                self.state.reload_library_snapshots();
                self.state
                    .push_toast(format!("Added '{}' to playlist", song.title));
                Task::none()
            }
            Message::OpenMetadataEditor(song) => {
                let orig_artist = song
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                self.state.metadata_title_input = song
                    .custom_title
                    .clone()
                    .unwrap_or_else(|| song.title.clone());
                self.state.metadata_artist_input = song
                    .custom_artist
                    .clone()
                    .unwrap_or_else(|| orig_artist.clone());
                self.state.modal = ModalOverlay::MetadataEditor {
                    song_id: song.id,
                    original_title: song.title,
                    original_artist: orig_artist,
                };
                Task::none()
            }
            Message::MetadataTitleChanged(v) => {
                self.state.metadata_title_input = v;
                Task::none()
            }
            Message::MetadataArtistChanged(v) => {
                self.state.metadata_artist_input = v;
                Task::none()
            }
            Message::SaveSongMetadata => {
                if let ModalOverlay::MetadataEditor { ref song_id, .. } = self.state.modal {
                    let custom_t = self.state.metadata_title_input.trim();
                    let custom_a = self.state.metadata_artist_input.trim();
                    let _ = self.state.ctrl.set_song_custom_metadata(
                        song_id,
                        (!custom_t.is_empty()).then_some(custom_t),
                        (!custom_a.is_empty()).then_some(custom_a),
                    );
                    self.state.modal = ModalOverlay::None;
                    self.state.reload_library_snapshots();
                    self.state.push_toast("Saved custom metadata");
                }
                Task::none()
            }
            Message::PinSpeedDial(yt) => {
                let sd = speed_dial_from_yt(&yt, self.state.speed_dial.len() as i32);
                let _ = self.state.ctrl.db.with_conn(|c| upsert_speed_dial(c, &sd));
                self.state.reload_library_snapshots();
                self.state
                    .push_toast(format!("Pinned '{}' to Speed Dial", sd.title));
                Task::none()
            }
            Message::UnpinSpeedDial(id) => {
                let _ = self
                    .state
                    .ctrl
                    .db
                    .with_conn(|c| metrolist_db::dao_cache::delete_speed_dial(c, &id));
                self.state.reload_library_snapshots();
                Task::none()
            }
            Message::ClearSearchHistory => {
                let _ = self.state.ctrl.db.with_conn(clear_search_history);
                self.state.reload_library_snapshots();
                self.state.push_toast("Search history cleared");
                Task::none()
            }
            Message::DeleteHistoryEvent(id) => {
                let _ = self.state.ctrl.db.with_conn(|c| delete_event_by_id(c, id));
                self.state.reload_library_snapshots();
                Task::none()
            }
            Message::ClearLocalHistory => {
                let _ = self.state.ctrl.db.with_conn(clear_local_history);
                self.state.reload_library_snapshots();
                self.state.push_toast("Local listen history cleared");
                Task::none()
            }

            // Player UI & Modals
            Message::ToggleFullscreenPlayer => {
                self.state.fullscreen_player = !self.state.fullscreen_player;
                Task::none()
            }
            Message::SetRightPanel(mode) => {
                self.state.right_panel = if self.state.right_panel == mode {
                    RightPanelMode::Closed
                } else {
                    mode
                };
                Task::none()
            }
            Message::OpenModal(m) => {
                if m == ModalOverlay::LogsViewer {
                    self.state.app_log_tail =
                        read_log_tail(&self.state.ctrl.paths.logs_dir().join("app.log"));
                }
                self.state.modal = m;
                Task::none()
            }
            Message::CloseModal => {
                self.state.modal = ModalOverlay::None;
                Task::none()
            }
            Message::ShowToast(msg) => {
                self.state.push_toast(msg);
                Task::none()
            }
            Message::DismissToast => {
                self.state.toast_message = None;
                Task::none()
            }
            Message::SetSleepTimerMinutes(mins) => {
                self.state
                    .ctrl
                    .sleep_timer
                    .lock()
                    .expect("sleep lock")
                    .start_minutes(mins);
                self.state.modal = ModalOverlay::None;
                self.state
                    .push_toast(format!("Sleep timer set for {mins} min"));
                Task::none()
            }
            Message::SetSleepTimerEndOfSong => {
                self.state
                    .ctrl
                    .sleep_timer
                    .lock()
                    .expect("sleep lock")
                    .start_end_of_song();
                self.state.modal = ModalOverlay::None;
                self.state
                    .push_toast("Stopping playback after current track");
                Task::none()
            }
            Message::CancelSleepTimer => {
                self.state
                    .ctrl
                    .sleep_timer
                    .lock()
                    .expect("sleep lock")
                    .cancel();
                self.state.ctrl.player.set_sleep_timer_gain(1.0);
                self.state.push_toast("Sleep timer cancelled");
                Task::none()
            }
            Message::SetPlaybackSpeed(sp) => {
                self.state.playback_speed = sp.clamp(0.5, 2.0);
                self.state.ctrl.settings.set_f32(
                    metrolist_settings::keys::PLAYBACK_SPEED,
                    self.state.playback_speed,
                );
                self.state
                    .ctrl
                    .player
                    .set_tempo(self.state.playback_speed, self.state.playback_pitch);
                Task::none()
            }
            Message::SetPlaybackPitch(p) => {
                self.state.playback_pitch = p.clamp(0.5, 2.0);
                self.state.ctrl.settings.set_f32(
                    metrolist_settings::keys::PLAYBACK_PITCH,
                    self.state.playback_pitch,
                );
                self.state
                    .ctrl
                    .player
                    .set_tempo(self.state.playback_speed, self.state.playback_pitch);
                Task::none()
            }
            Message::ResetTempoPitch => {
                self.state.playback_speed = 1.0;
                self.state.playback_pitch = 1.0;
                self.state
                    .ctrl
                    .settings
                    .set_f32(metrolist_settings::keys::PLAYBACK_SPEED, 1.0);
                self.state
                    .ctrl
                    .settings
                    .set_f32(metrolist_settings::keys::PLAYBACK_PITCH, 1.0);
                self.state.ctrl.player.set_tempo(1.0, 1.0);
                Task::none()
            }

            // Equalizer & AutoEq
            Message::ToggleEqualizer(en) => {
                self.state.eq_enabled = en;
                self.state.ctrl.settings.set_bool(EQUALIZER_ENABLED, en);
                self.apply_eq_to_player();
                Task::none()
            }
            Message::SelectEqPreset(preset) => {
                self.state.eq_profile = preset.to_profile();
                self.state.eq_preamp_db = self.state.eq_profile.preamp as f32;
                self.save_eq_profile();
                self.apply_eq_to_player();
                Task::none()
            }
            Message::SetEqBandGain(idx, db) => {
                if let Some(band) = self.state.eq_profile.bands.get_mut(idx) {
                    *band = band.with_adjusted_gain(db);
                    self.state.eq_profile.name = "CUSTOM".into();
                    self.save_eq_profile();
                    self.apply_eq_to_player();
                }
                Task::none()
            }
            Message::SetEqPreamp(db) => {
                self.state.eq_preamp_db = db.clamp(-12.0, 12.0);
                self.state
                    .ctrl
                    .settings
                    .set_f32(AUDIO_BOOST_DB, self.state.eq_preamp_db);
                self.apply_eq_to_player();
                Task::none()
            }
            Message::AutoEqSearchChanged(q) => {
                self.state.autoeq_query = q;
                Task::none()
            }
            Message::SearchAutoEq => {
                let http = self.state.ctrl.http.clone();
                Task::perform(
                    async move { fetch_autoeq_index(&http).await.map_err(|e| e.to_string()) },
                    Message::AutoEqCatalogLoaded,
                )
            }
            Message::AutoEqCatalogLoaded(res) => {
                match res {
                    Ok(list) => {
                        self.state
                            .push_toast(format!("Loaded {} AutoEq profiles", list.len()));
                        self.state.autoeq_results = list;
                    }
                    Err(e) => self.state.push_toast(format!("AutoEq error: {e}")),
                }
                Task::none()
            }
            Message::ApplyAutoEqProfile(entry) => {
                let http = self.state.ctrl.http.clone();
                Task::perform(
                    async move {
                        fetch_autoeq_profile(&http, &entry)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::AutoEqProfileLoaded,
                )
            }
            Message::AutoEqProfileLoaded(res) => {
                match res {
                    Ok(prof) => {
                        self.state.eq_preamp_db = prof.preamp as f32;
                        self.state.eq_profile = prof;
                        self.state.eq_enabled = true;
                        self.state.ctrl.settings.set_bool(EQUALIZER_ENABLED, true);
                        self.save_eq_profile();
                        self.apply_eq_to_player();
                        self.state.push_toast("Applied AutoEq profile");
                    }
                    Err(e) => self.state.push_toast(format!("AutoEq load error: {e}")),
                }
                Task::none()
            }
            Message::ImportEqualizerTxt => {
                if let Some(path) =
                    pick_open_file("Import EqualizerAPO Parametric EQ", &[("Text", "*.txt")])
                    && let Ok(raw) = std::fs::read_to_string(&path)
                {
                    if let Some((preamp, bands)) = parse_parametric_eq(&raw) {
                        let name = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Imported")
                            .to_string();
                        self.state.eq_profile = EqualizerProfile {
                            id: format!("custom_{}", now_epoch_ms()),
                            name: name.clone(),
                            bands,
                            preamp,
                            source: "File".into(),
                            rig: "EqualizerAPO".into(),
                            added_timestamp: now_epoch_ms(),
                            output_gain_db: None,
                        };
                        self.state.eq_preamp_db = preamp as f32;
                        self.state.eq_enabled = true;
                        self.state.ctrl.settings.set_bool(EQUALIZER_ENABLED, true);
                        self.save_eq_profile();
                        self.apply_eq_to_player();
                        self.state.push_toast(format!("Imported EQ '{name}'"));
                    } else {
                        self.state
                            .push_toast("Invalid EqualizerAPO parametric EQ file");
                    }
                }
                Task::none()
            }

            // Settings Changes
            Message::SettingsSearchChanged(q) => {
                self.state.settings_search = q;
                Task::none()
            }
            Message::SetThemeMode(m) => {
                self.state.ctrl.settings.set_theme_mode(m);
                self.refresh_theme_and_dwm();
                Task::none()
            }
            Message::SetThemeStyle(st) => {
                self.state
                    .ctrl
                    .settings
                    .set_i32("themePaletteStyle", st.ordinal());
                self.refresh_theme_and_dwm();
                Task::none()
            }
            Message::SetPureBlack(v) => {
                self.state
                    .ctrl
                    .settings
                    .set_bool(metrolist_settings::keys::AUTO_PURE_BLACK, v);
                self.refresh_theme_and_dwm();
                Task::none()
            }
            Message::SetDynamicTheme(v) => {
                self.state.ctrl.settings.set_bool("dynamicTheme", v);
                self.refresh_theme_and_dwm();
                Task::none()
            }
            Message::SetMaterialYou(v) => {
                self.state.ctrl.settings.set_bool("materialYou", v);
                self.refresh_theme_and_dwm();
                Task::none()
            }
            Message::SetMatugenTheme(v) => {
                self.state
                    .ctrl
                    .settings
                    .set_bool(metrolist_settings::keys::MATUGEN_THEME, v);
                self.refresh_theme_and_dwm();
                Task::none()
            }
            Message::SetCustomSeedHex(hex) => {
                self.state.custom_seed_input = hex.clone();
                if let Some(argb) = parse_hex_argb(&hex) {
                    self.state
                        .ctrl
                        .settings
                        .set_i64("selectedThemeColor", i64::from(argb));
                    self.refresh_theme_and_dwm();
                }
                Task::none()
            }
            Message::SetAppLayout(l) => {
                self.state.ctrl.settings.set_i32("appLayout", l.ordinal());
                Task::none()
            }
            Message::SetPlayerType(p) => {
                self.state.ctrl.settings.set_i32("playerType", p.ordinal());
                Task::none()
            }
            Message::SetMiniPlayerType(mp) => {
                self.state
                    .ctrl
                    .settings
                    .set_i32("miniPlayerType", mp.ordinal());
                Task::none()
            }
            Message::SetPlayerBgStyle(bg) => {
                self.state
                    .ctrl
                    .settings
                    .set_i32("playerBackgroundStyle", bg.ordinal());
                Task::none()
            }
            Message::SetSliderStyle(st) => {
                self.state
                    .ctrl
                    .settings
                    .set_i32("sliderStyle", st.ordinal());
                Task::none()
            }
            Message::SetSliderThickness(px) => {
                self.state
                    .ctrl
                    .settings
                    .set_f32(metrolist_settings::keys::SLIDER_TRACK_THICKNESS_DP, px);
                Task::none()
            }
            Message::SetDensityScale(sc) => {
                self.state
                    .ctrl
                    .settings
                    .set_f32(metrolist_settings::keys::DENSITY_SCALE, sc);
                Task::none()
            }
            Message::SetAppLanguage(lang) => {
                self.state
                    .ctrl
                    .settings
                    .set_string(metrolist_settings::keys::APP_LANGUAGE, lang);
                self.state.ctrl.sync_settings_to_innertube_and_player();
                Task::none()
            }
            Message::SetContentLanguage(lang) => {
                self.state.ctrl.settings.set_content_language(&lang);
                self.state.ctrl.sync_settings_to_innertube_and_player();
                Task::none()
            }
            Message::SetContentCountry(c) => {
                self.state.ctrl.settings.set_string("contentCountry", c);
                self.state.ctrl.sync_settings_to_innertube_and_player();
                Task::none()
            }
            Message::SetAudioQuality(q) => {
                self.state.ctrl.settings.set_i32("audioQuality", q);
                Task::none()
            }
            Message::SetMusicVideoQuality(q) => {
                self.state
                    .ctrl
                    .settings
                    .set_i32("musicVideoQuality", q.ordinal());
                Task::none()
            }
            Message::SetMusicVideoEnabled(en) => {
                self.state
                    .ctrl
                    .settings
                    .set_bool(metrolist_settings::keys::MUSIC_VIDEO_PLAYBACK_ENABLED, en);
                Task::none()
            }
            Message::SetBoolSetting(k, v) => {
                self.state.ctrl.settings.set_bool(k, v);
                self.state.ctrl.sync_settings_to_innertube_and_player();
                Task::none()
            }
            Message::SetStringSetting(k, v) => {
                self.state.ctrl.settings.set_string(k, v);
                self.state.ctrl.sync_settings_to_innertube_and_player();
                Task::none()
            }
            Message::SetI32Setting(k, v) => {
                self.state.ctrl.settings.set_i32(k, v);
                self.state.ctrl.sync_settings_to_innertube_and_player();
                Task::none()
            }
            Message::SetF32Setting(k, v) => {
                self.state.ctrl.settings.set_f32(k, v);
                self.state.ctrl.sync_settings_to_innertube_and_player();
                Task::none()
            }
            Message::ToggleHomeSectionVisibility(key, vis) => {
                self.state
                    .ctrl
                    .settings
                    .toggle_home_section_visibility(&key, vis);
                Task::none()
            }
            Message::ToggleSidebarNavItem(id) => {
                let mut items = self.state.ctrl.settings.sidebar_nav_items();
                if let Some(item) = items.iter_mut().find(|i| i.id == id) {
                    item.visible = !item.visible;
                }
                save_sidebar_nav_items(&self.state.ctrl, &items);
                Task::none()
            }
            Message::MoveSidebarNavItem(idx, delta) => {
                let mut items = self.state.ctrl.settings.sidebar_nav_items();
                let target = idx as isize + delta;
                if target >= 0 && (target as usize) < items.len() {
                    items.swap(idx, target as usize);
                    save_sidebar_nav_items(&self.state.ctrl, &items);
                }
                Task::none()
            }
            Message::SetMaxSongCacheMb(mb) => {
                self.state.ctrl.settings.set_i32("maxSongCacheSize", mb);
                let _ = self.state.ctrl.song_cache.enforce_budget(mb);
                Task::none()
            }
            Message::ClearSongCache => {
                let _ = self.state.ctrl.song_cache.clear();
                self.state.push_toast("Cleared cached audio streams");
                Task::none()
            }
            Message::ClearImageCache => {
                self.state.ctrl.image_cache.clear();
                self.state.cover_handles.clear();
                self.state.cover_order.clear();
                self.state.push_toast("Cleared image cache");
                Task::none()
            }
            Message::BlockArtist(id, name) => {
                let mut list: Vec<BlockedArtist> = serde_json::from_str(
                    &self
                        .state
                        .ctrl
                        .settings
                        .get_string("blockedArtistsJson", "[]"),
                )
                .unwrap_or_default();
                if !list
                    .iter()
                    .any(|a| a.id == id && a.name.eq_ignore_ascii_case(&name))
                {
                    list.push(BlockedArtist {
                        id,
                        name: name.clone(),
                        thumbnail: None,
                    });
                    if let Ok(j) = serde_json::to_string(&list) {
                        self.state.ctrl.settings.set_string("blockedArtistsJson", j);
                    }
                }
                self.state.push_toast(format!("Blocked artist '{name}'"));
                Task::none()
            }
            Message::UnblockArtist(id) => {
                let mut list: Vec<BlockedArtist> = serde_json::from_str(
                    &self
                        .state
                        .ctrl
                        .settings
                        .get_string("blockedArtistsJson", "[]"),
                )
                .unwrap_or_default();
                list.retain(|a| a.id != id);
                if let Ok(j) = serde_json::to_string(&list) {
                    self.state.ctrl.settings.set_string("blockedArtistsJson", j);
                }
                Task::none()
            }
            Message::UnblockSong(id) => {
                let mut list: Vec<BlockedSong> = serde_json::from_str(
                    &self
                        .state
                        .ctrl
                        .settings
                        .get_string("blockedSongsJson", "[]"),
                )
                .unwrap_or_default();
                list.retain(|s| s.id != id);
                if let Ok(j) = serde_json::to_string(&list) {
                    self.state.ctrl.settings.set_string("blockedSongsJson", j);
                }
                Task::none()
            }
            Message::AddArtistAliasKey(k) => {
                self.state.alias_key_input = k;
                Task::none()
            }
            Message::AddArtistAliasVal(v) => {
                self.state.alias_val_input = v;
                Task::none()
            }
            Message::SaveArtistAlias => {
                let k = self.state.alias_key_input.trim().to_string();
                let v = self.state.alias_val_input.trim().to_string();
                if !k.is_empty() && !v.is_empty() {
                    let mut map = self.state.ctrl.settings.artist_name_aliases();
                    map.insert(k, v);
                    if let Ok(j) = serde_json::to_string(&map) {
                        self.state
                            .ctrl
                            .settings
                            .set_string(ARTIST_NAME_ALIASES_JSON, j);
                    }
                    self.state.alias_key_input.clear();
                    self.state.alias_val_input.clear();
                }
                Task::none()
            }
            Message::RemoveArtistAlias(k) => {
                let mut map = self.state.ctrl.settings.artist_name_aliases();
                map.remove(&k);
                if let Ok(j) = serde_json::to_string(&map) {
                    self.state
                        .ctrl
                        .settings
                        .set_string(ARTIST_NAME_ALIASES_JSON, j);
                }
                Task::none()
            }

            // Integrations, Auth, Import, Backup, Diagnostics
            Message::OpenWebLogin(target) => {
                let dir = self.state.ctrl.paths.webview_data_dir();
                let t_clone = target.clone();
                Task::perform(
                    async move {
                        let res =
                            tokio::task::spawn_blocking(move || open_login_dialog(t_clone, dir))
                                .await
                                .map_err(|e| e.to_string())?
                                .map_err(|e| e.to_string())?;
                        match res {
                            Some(r) => Ok(r.target_cookie_value.unwrap_or(r.cookie_header)),
                            None => Err("Login window closed before completion".into()),
                        }
                    },
                    move |r| Message::WebLoginCompleted(target.clone(), r),
                )
            }
            Message::WebLoginCompleted(target, res) => match res {
                Ok(cookie_val) => {
                    match target {
                        WebLoginTarget::YouTubeMusic => {
                            self.state
                                .ctrl
                                .settings
                                .set_string("innerTubeCookie", cookie_val);
                            self.state.ctrl.sync_settings_to_innertube_and_player();
                            let ctrl = Arc::clone(&self.state.ctrl);
                            self.state.push_toast("Signed in to YouTube Music");
                            return Task::batch([
                                Task::perform(
                                    async move { ctrl.youtube.account_info().await.ok().flatten() },
                                    Message::AccountLoaded,
                                ),
                                self.force_reload_destination(&NavDestination::Home),
                            ]);
                        }
                        WebLoginTarget::Spotify => {
                            self.state
                                .ctrl
                                .settings
                                .set_string("spotifySession", cookie_val);
                            self.state.push_toast("Saved Spotify session token");
                        }
                        WebLoginTarget::Deezer => {
                            self.state.ctrl.settings.set_string("deezerArl", cookie_val);
                            self.state.push_toast("Saved Deezer session");
                        }
                        WebLoginTarget::Tidal => {
                            self.state
                                .ctrl
                                .settings
                                .set_string("tidalToken", cookie_val);
                            self.state.push_toast("Saved Tidal session");
                        }
                        WebLoginTarget::AppleMusic => {
                            self.state
                                .ctrl
                                .settings
                                .set_string("appleMusicToken", cookie_val);
                            self.state.push_toast("Saved Apple Music session");
                        }
                        WebLoginTarget::AmazonMusic { .. } => {
                            self.state
                                .ctrl
                                .settings
                                .set_string("amazonMusicCookies", cookie_val);
                            self.state.push_toast("Saved Amazon Music session");
                        }
                    }
                    Task::none()
                }
                Err(e) => {
                    self.state.push_toast(format!("Web login: {e}"));
                    Task::none()
                }
            },
            Message::SignOutYouTube => {
                self.state.ctrl.settings.set_string("innerTubeCookie", "");
                self.state.ctrl.settings.set_string("visitorData", "");
                self.state.ctrl.settings.set_string("dataSyncId", "");
                self.state.account_info = None;
                self.state.ctrl.sync_settings_to_innertube_and_player();
                self.state.push_toast("Signed out of YouTube Music");
                self.force_reload_destination(&NavDestination::Home)
            }
            Message::ExportBackup => {
                if let Some(dest) = pick_save_file(
                    "Export Metrolist Backup",
                    "metrolist-backup.zip",
                    &[("ZIP Archive", "*.zip")],
                ) {
                    match self.state.ctrl.export_backup_to(&dest) {
                        Ok(()) => self.state.push_toast("Backup exported successfully"),
                        Err(e) => self.state.push_toast(format!("Export failed: {e}")),
                    }
                }
                Task::none()
            }
            Message::StageBackupRestore => {
                if let Some(src) =
                    pick_open_file("Restore Metrolist Backup", &[("ZIP Archive", "*.zip")])
                {
                    match self.state.ctrl.stage_backup_restore(&src) {
                        Ok(()) => {
                            self.state
                                .push_toast("Backup staged; restart Metrolist to apply");
                        }
                        Err(e) => self.state.push_toast(format!("Restore error: {e}")),
                    }
                }
                Task::none()
            }
            Message::ImportForeignLibrary => {
                if let Some(db_file) = pick_open_file(
                    "Import SQLite Library (.db)",
                    &[("SQLite Database", "*.db")],
                ) {
                    match import_foreign_sqlite_library(&self.state.ctrl.db, &db_file) {
                        Ok(sum) => {
                            self.state.reload_library_snapshots();
                            self.state.push_toast(format!(
                                "Imported {} songs, {} playlists ({:?})",
                                sum.songs, sum.playlists, sum.family
                            ));
                        }
                        Err(e) => self.state.push_toast(format!("Library import error: {e}")),
                    }
                }
                Task::none()
            }
            Message::ImportPlaylistFile => {
                if let Some(path) = pick_open_file(
                    "Import Playlist File",
                    &[("Playlists", "*.csv;*.m3u;*.m3u8;*.json")],
                ) && let Ok(text) = std::fs::read_to_string(&path)
                {
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Imported Playlist")
                        .to_string();
                    match UniversalPlaylistParser::parse(&text) {
                        Ok(tracks) => {
                            self.state.imported_tracks_preview = Some((name, tracks));
                        }
                        Err(e) => self.state.push_toast(format!("Parse error: {e}")),
                    }
                }
                Task::none()
            }
            Message::ImportUrlChanged(u) => {
                self.state.import_url_input = u;
                Task::none()
            }
            Message::ImportPlaylistFromUrl => {
                let raw_url = self.state.import_url_input.trim().to_string();
                if raw_url.is_empty() {
                    return Task::none();
                }
                let http = self.state.ctrl.http.clone();
                let sp_dc = self.state.ctrl.settings.get_string_opt("spotifySession");
                let dz_arl = self.state.ctrl.settings.get_string_opt("deezerArl");
                let amz_cookie = self
                    .state
                    .ctrl
                    .settings
                    .get_string_opt("amazonMusicCookies");
                Task::perform(
                    async move { import_playlist_url(&http, &raw_url, sp_dc, dz_arl, amz_cookie).await },
                    Message::PlaylistTracksParsed,
                )
            }
            Message::PlaylistTracksParsed(res) => {
                match res {
                    Ok((title, tracks)) => {
                        self.state
                            .push_toast(format!("Parsed {} tracks", tracks.len()));
                        self.state.imported_tracks_preview = Some((title, tracks));
                    }
                    Err(e) => self.state.push_toast(format!("Import error: {e}")),
                }
                Task::none()
            }
            Message::ResolveAndImportTracks => {
                let Some((title, tracks)) = self.state.imported_tracks_preview.clone() else {
                    return Task::none();
                };
                let ctrl = Arc::clone(&self.state.ctrl);
                self.state.push_toast(format!(
                    "Matching {} tracks on YouTube Music...",
                    tracks.len()
                ));
                Task::perform(
                    async move {
                        let resolved = resolve_tracks_to_youtube(&ctrl.youtube, &tracks).await;
                        let pl_id = format!("LP_IMP_{}", now_epoch_ms());
                        let mut pl = PlaylistEntity::new(&pl_id, &title);
                        pl.is_local = true;
                        let _ = ctrl.db.with_conn(|c| upsert_playlist(c, &pl));
                        let mut matched = 0usize;
                        for (_orig, song_opt) in resolved.into_iter() {
                            if let Some(song) = song_opt {
                                let _ = ctrl.upsert_song_item(&song);
                                let _ = ctrl
                                    .db
                                    .with_conn(|c| add_song_to_playlist(c, &pl_id, &song.id, None));
                                matched += 1;
                            }
                        }
                        Ok((title, matched))
                    },
                    Message::PlaylistImportFinished,
                )
            }
            Message::PlaylistImportFinished(res) => {
                self.state.reload_library_snapshots();
                match res {
                    Ok((title, count)) => {
                        self.state.imported_tracks_preview = None;
                        self.state
                            .push_toast(format!("Imported {count} tracks into '{title}'"));
                    }
                    Err(e) => self.state.push_toast(format!("Import error: {e}")),
                }
                Task::none()
            }
            Message::StartMicRecognition => {
                if self.state.recognizing_mic {
                    return Task::none();
                }
                self.state.recognizing_mic = true;
                let ctrl = Arc::clone(&self.state.ctrl);
                Task::perform(
                    async move {
                        ctrl.recognize_from_microphone(Duration::from_secs(8))
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::RecognitionFinished,
                )
            }
            Message::RecognitionFinished(res) => {
                self.state.recognizing_mic = false;
                match res {
                    Ok(rec) => {
                        let row = RecognitionHistory {
                            id: 0,
                            track_id: rec.track_id.clone(),
                            title: rec.title.clone(),
                            artist: rec.artist.clone(),
                            album: rec.album.clone(),
                            cover_art_url: rec.cover_art_url.clone(),
                            cover_art_hq_url: rec.cover_art_hq_url.clone(),
                            genre: rec.genre.clone(),
                            release_date: rec.release_date.clone(),
                            label: rec.label.clone(),
                            shazam_url: rec.shazam_url.clone(),
                            apple_music_url: rec.apple_music_url.clone(),
                            spotify_url: rec.spotify_url.clone(),
                            isrc: rec.isrc.clone(),
                            youtube_video_id: rec.youtube_video_id.clone(),
                            recognized_at: now_epoch_ms(),
                            liked: false,
                        };
                        let _ = self
                            .state
                            .ctrl
                            .db
                            .with_conn(|c| insert_recognition_history(c, &row));
                        self.state.reload_library_snapshots();
                        self.state
                            .push_toast(format!("Recognized: {} - {}", rec.title, rec.artist));
                        if let Some(u) = rec.cover_art_url {
                            return self.fetch_missing_covers(vec![u]);
                        }
                    }
                    Err(e) => self.state.push_toast(format!("Recognition failed: {e}")),
                }
                Task::none()
            }
            Message::CheckUpdates => {
                let ctrl = Arc::clone(&self.state.ctrl);
                Task::perform(
                    async move {
                        ctrl.check_for_updates(env!("CARGO_PKG_VERSION"))
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::UpdatesChecked,
                )
            }
            Message::UpdatesChecked(res) => {
                match res {
                    Ok(Some(rel)) => {
                        self.state
                            .push_toast(format!("Update available: {}", rel.tag_name));
                        self.state.latest_release = Some(rel);
                    }
                    Ok(None) => self.state.push_toast("You are running the latest version"),
                    Err(e) => self.state.push_toast(format!("Update check failed: {e}")),
                }
                Task::none()
            }
            Message::ScanCastDevices => Task::perform(
                async {
                    discover_cast_devices(Duration::from_secs(3))
                        .await
                        .unwrap_or_default()
                },
                Message::CastDevicesFound,
            ),
            Message::CastDevicesFound(devs) => {
                self.state.cast_devices = devs;
                Task::none()
            }
            Message::CastToDevice(dev) => {
                let Some(song) = self.state.current_song().cloned() else {
                    self.state.push_toast("Play a track before casting");
                    return Task::none();
                };
                let ctrl = Arc::clone(&self.state.ctrl);
                let pos = self.state.telemetry.position_ms;
                let dev_name = dev.name.clone();
                let proxy_slot = Arc::clone(&self.rt.cast_proxy);
                let gc_slot = Arc::clone(&self.rt.cast_active_gcast);
                let fc_slot = Arc::clone(&self.rt.cast_active_fcast);
                let dlna_slot = Arc::clone(&self.rt.cast_active_dlna);
                Task::perform(
                    async move {
                        cast_song_to_device(
                            &ctrl, dev, song, pos, proxy_slot, gc_slot, fc_slot, dlna_slot,
                        )
                        .await
                    },
                    move |r| match r {
                        Ok(msg) => Message::CastActionFinished(Ok(format!("{dev_name}: {msg}"))),
                        Err(e) => Message::CastActionFinished(Err(e)),
                    },
                )
            }
            Message::StopCasting => {
                if let Some(gc) = self.rt.cast_active_gcast.lock().expect("gc").take() {
                    tokio::spawn(async move {
                        let _ = gc.stop().await;
                        gc.close();
                    });
                }
                if let Some(fc) = self.rt.cast_active_fcast.lock().expect("fc").take() {
                    tokio::spawn(async move {
                        let _ = fc.stop().await;
                        fc.close();
                    });
                }
                if let Some(dlna) = self.rt.cast_active_dlna.lock().expect("dlna").take() {
                    tokio::spawn(async move {
                        let _ = dlna.stop().await;
                    });
                }
                self.state.active_cast_device = None;
                self.state.push_toast("Disconnected Cast device");
                Task::none()
            }
            Message::CastActionFinished(res) => {
                match res {
                    Ok(msg) => {
                        self.state.active_cast_device = Some(msg.clone());
                        self.state.push_toast(format!("Casting to {msg}"));
                    }
                    Err(e) => self.state.push_toast(format!("Cast error: {e}")),
                }
                Task::none()
            }
            Message::DiscoverDeviceConnectPeers => {
                self.state.dc_status = "Scanning LAN...".into();
                Task::perform(
                    async {
                        match DeviceDiscovery::new() {
                            Ok(dd) => dd
                                .discover_once(Duration::from_secs(2), None)
                                .await
                                .unwrap_or_default(),
                            Err(_) => Vec::new(),
                        }
                    },
                    Message::DeviceConnectPeersFound,
                )
            }
            Message::DeviceConnectPeersFound(peers) => {
                self.state.dc_status = format!("Found {} peer(s)", peers.len());
                self.state.dc_peers = peers;
                Task::none()
            }
            Message::ConnectDevicePeer(peer) => {
                self.state.dc_status = format!("Connecting to {}...", peer.device_name);
                Task::perform(
                    async move {
                        let _ws = metrolist_integrations::device_connect::connect_peer_ws(
                            &peer.host, peer.port,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                        Ok::<String, String>(format!("Connected to {}", peer.device_name))
                    },
                    |res| match res {
                        Ok(s) => Message::ShowToast(s),
                        Err(e) => Message::ShowToast(format!("Device Connect error: {e}")),
                    },
                )
            }
            Message::ListenTogetherRoomCodeInput(code) => {
                self.state.lt_room_code_input = code;
                Task::none()
            }
            Message::ListenTogetherAction(act) => self.handle_listen_together_action(act),
            Message::ListenTogetherEventReceived(info) => {
                self.state.lt_status = info;
                Task::none()
            }
            Message::LastFmUsernameChanged(u) => {
                self.state.lastfm_user_input = u;
                Task::none()
            }
            Message::LastFmPasswordChanged(p) => {
                self.state.lastfm_pass_input = p;
                Task::none()
            }
            Message::SignInLastFm => {
                let user = self.state.lastfm_user_input.trim().to_string();
                let pass = self.state.lastfm_pass_input.clone();
                if user.is_empty() || pass.is_empty() {
                    self.state.push_toast("Enter Last.fm username and password");
                    return Task::none();
                }
                let api_key = self
                    .state
                    .ctrl
                    .settings
                    .get_string_opt("lastFmApiKey")
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| DEFAULT_LASTFM_API_KEY.into());
                let secret = self
                    .state
                    .ctrl
                    .settings
                    .get_string_opt("lastFmApiSecret")
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| DEFAULT_LASTFM_SECRET.into());
                let http = self.state.ctrl.http.clone();
                Task::perform(
                    async move {
                        let client = LastFmClient::new(http, api_key, secret, None);
                        let sess = client
                            .get_mobile_session(&user, &pass)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok((sess.name, sess.key))
                    },
                    Message::LastFmSignedIn,
                )
            }
            Message::LastFmSignedIn(res) => {
                match res {
                    Ok((name, sk)) => {
                        self.state.ctrl.settings.set_string("lastFmSession", sk);
                        self.state
                            .ctrl
                            .settings
                            .set_string("lastFmUsername", name.clone());
                        self.state.ctrl.settings.set_bool("scrobbleEnabled", true);
                        self.state.lastfm_pass_input.clear();
                        self.state
                            .push_toast(format!("Signed in to Last.fm as {name}"));
                    }
                    Err(e) => self.state.push_toast(format!("Last.fm login failed: {e}")),
                }
                Task::none()
            }
            Message::DiscordAuthorize => {
                match metrolist_integrations::discord::generate_discord_pkce() {
                    Ok(pkce) => {
                        let url = build_discord_authorize_url(&pkce);
                        *self.rt.pending_discord_pkce.lock().expect("pkce") = Some(pkce);
                        let _ = open_system_browser(&url);
                        self.state.discord_status = "Waiting for browser authorization...".into();
                    }
                    Err(e) => self.state.push_toast(format!("Discord PKCE error: {e}")),
                }
                Task::none()
            }
            Message::DiscordConnected(res) => match res {
                Ok(u) => {
                    self.state.discord_status = format!("Connected: {}", u.username);
                    self.state.discord_user = Some(u);
                    self.update_discord_presence();
                    Task::none()
                }
                Err(e) => {
                    self.state.discord_status = format!("Error: {e}");
                    Task::none()
                }
            },
            Message::TestDiscordIpc => {
                match DiscordIpcClient::connect_any(DISCORD_APP_ID) {
                    Ok(mut ipc) => {
                        let res = ipc.set_activity(None, true);
                        *self.rt.discord_ipc.lock().expect("ipc") = Some(ipc);
                        match res {
                            Ok(_) => self.state.discord_status = "Local IPC pipe active".into(),
                            Err(e) => {
                                self.state.discord_status = format!("IPC error: {e}");
                            }
                        }
                    }
                    Err(e) => {
                        self.state.discord_status = format!("Discord desktop not found: {e}");
                    }
                }
                Task::none()
            }
            Message::FlushPendingScrobbles => {
                let ctrl = Arc::clone(&self.state.ctrl);
                Task::perform(
                    async move {
                        ctrl.flush_offline_scrobbles()
                            .await
                            .map(|s| format!("Submitted {} queued scrobble(s)", s.sent))
                            .map_err(|e| e.to_string())
                    },
                    Message::ScrobblesFlushed,
                )
            }
            Message::ScrobblesFlushed(res) => {
                match res {
                    Ok(m) => self.state.push_toast(m),
                    Err(e) => self.state.push_toast(format!("Scrobble flush error: {e}")),
                }
                Task::none()
            }
            Message::DismissCrashReport => {
                if let Some(pending) = self.state.ctrl.crash_store.pending_report_id() {
                    let _ = self.state.ctrl.crash_store.acknowledge(&pending);
                }
                self.state.modal = ModalOverlay::None;
                Task::none()
            }
            Message::ClearCrashReports => {
                let _ = self.state.ctrl.crash_store.clear();
                self.state.crash_reports.clear();
                if self.state.modal == ModalOverlay::CrashRecovery {
                    self.state.modal = ModalOverlay::None;
                }
                self.state.push_toast("Cleared crash reports");
                Task::none()
            }
            Message::ReloadLogs => {
                self.state.app_log_tail =
                    read_log_tail(&self.state.ctrl.paths.logs_dir().join("app.log"));
                Task::none()
            }
            Message::FinishOnboarding => {
                self.state
                    .ctrl
                    .settings
                    .set_bool("onboardingCompleted", true);
                self.state.modal = ModalOverlay::None;
                Task::none()
            }
        }
    }

    fn handle_tick(&mut self) -> Task<Message> {
        self.rt.tick_count = self.rt.tick_count.wrapping_add(1);
        let now = Instant::now();
        let dt = self
            .state
            .last_frame_instant
            .map(|prev| now.duration_since(prev).as_secs_f32())
            .unwrap_or(1.0 / 60.0)
            .clamp(0.001, 0.05);
        self.state.last_frame_instant = Some(now);
        self.state.elapsed_secs = self.state.start_instant.elapsed().as_secs_f32();

        self.state.telemetry = self.state.ctrl.player.telemetry();

        if self.state.telemetry.is_playing || self.state.wave_amplitude_anim > 0.01 {
            self.state.slider_phase = (self.state.slider_phase + dt * 3.1) % std::f32::consts::TAU;
        }
        if self.state.telemetry.is_playing
            || self.state.stream_loading
            || self.state.home_loading
            || self.state.search_loading
            || self.state.lyrics_loading
        {
            self.state.spin_phase = (self.state.spin_phase + dt * 5.2) % std::f32::consts::TAU;
        }

        let target_wave = if self.state.telemetry.is_playing {
            1.0
        } else {
            0.0
        };
        self.state.wave_amplitude_anim =
            state::smooth_exp_lerp(self.state.wave_amplitude_anim, target_wave, 10.0, dt);
        self.state.play_morph_anim =
            state::smooth_exp_lerp(self.state.play_morph_anim, target_wave, 14.0, dt);
        self.state.sidebar_width_anim = state::smooth_exp_lerp(
            self.state.sidebar_width_anim,
            self.state.sidebar_target_width(),
            16.0,
            dt,
        );
        let target_rp = if self.state.right_panel == RightPanelMode::Closed {
            0.0
        } else {
            1.0
        };
        self.state.right_panel_anim =
            state::smooth_exp_lerp(self.state.right_panel_anim, target_rp, 16.0, dt);

        if self.state.artwork_crossfade < 1.0 {
            self.state.artwork_crossfade = (self.state.artwork_crossfade + dt * 2.6).min(1.0);
        }
        if self.state.page_fade_anim < 1.0 {
            self.state.page_fade_anim = (self.state.page_fade_anim + dt * 6.0).min(1.0);
        }

        if let Some((_, at)) = self.state.toast_message {
            let elapsed = at.elapsed();
            if elapsed > Duration::from_secs(4) {
                self.state.toast_message = None;
                self.state.toast_anim = 0.0;
            } else if elapsed > Duration::from_millis(3600) {
                self.state.toast_anim =
                    state::smooth_exp_lerp(self.state.toast_anim, 0.0, 14.0, dt);
            } else {
                self.state.toast_anim =
                    state::smooth_exp_lerp(self.state.toast_anim, 1.0, 18.0, dt);
            }
        } else {
            self.state.toast_anim = 0.0;
        }

        if let Some(ref err) = self.state.telemetry.error
            && let Some(tid) = self.state.telemetry.track_id.clone()
        {
            let already_shown = self
                .state
                .last_telemetry_error_shown
                .as_ref()
                .is_some_and(|(id, e)| id == &tid && e == err);
            if !already_shown {
                let err_msg = err.clone();
                self.state.last_telemetry_error_shown = Some((tid, err_msg.clone()));
                self.state
                    .push_toast(format!("Audio playback error: {err_msg}"));
            }
        }

        // Video frames from lazy FFmpeg pipe
        let mut latest_video: Option<(u32, u32, Vec<u8>)> = None;
        if let Ok(guard) = self.rt.video_rx.lock()
            && let Some(ref rx) = *guard
        {
            while let Ok(frame) = rx.try_recv() {
                latest_video = Some(frame);
            }
        }
        if let Some((vw, vh, vbytes)) = latest_video {
            self.state.video_frame = Some(ImageHandle::from_rgba(vw, vh, vbytes));
        }

        // Sleep timer fade & expiry
        let (timer_expired, fade_gain) = {
            let mut st = self.state.ctrl.sleep_timer.lock().expect("sleep timer");
            st.poll_fade_and_expiry()
        };
        self.state.ctrl.player.set_sleep_timer_gain(fade_gain);
        if timer_expired {
            self.state.ctrl.player.pause();
            self.state.push_toast("Sleep timer ended playback");
            self.broadcast_smtc();
        }

        // SponsorBlock auto-skip
        if self.state.telemetry.is_playing && self.state.ctrl.settings.sponsor_block_enabled() {
            let pos = self.state.telemetry.position_ms;
            if let Some(seg) = self
                .state
                .sponsorblock_segments
                .iter()
                .find(|s| pos >= s.start_ms && pos < s.end_ms.saturating_sub(250))
            {
                let target = seg.end_ms;
                self.state.ctrl.player.seek_ms(target);
            }
        }

        // Halfway scrobble & preloading
        let mut tasks = Vec::new();
        if let Some(song) = self.state.current_song().cloned() {
            let pos = self.state.telemetry.position_ms;
            let dur = self.state.telemetry.duration_ms.max(0);
            if self.state.telemetry.is_playing
                && dur > 30_000
                && self.state.last_scrobbled_song_id.as_deref() != Some(&song.id)
                && pos >= (dur / 2).min(240_000)
            {
                self.state.last_scrobbled_song_id = Some(song.id.clone());
                let ctrl = Arc::clone(&self.state.ctrl);
                let song_scrobble = song.clone();
                tasks.push(Task::perform(
                    async move {
                        ctrl.record_play_and_scrobble(&song_scrobble, pos).await;
                    },
                    |_| Message::Noop,
                ));
            }
            if dur > 15_000
                && pos > (dur * 65 / 100)
                && self.rt.preloaded_song_id.as_deref() != Some(&song.id)
            {
                self.rt.preloaded_song_id = Some(song.id.clone());
                let next_song = {
                    let q = self.state.ctrl.queue.lock().expect("queue lock");
                    q.current_index()
                        .and_then(|i| q.items().get(i + 1))
                        .map(|e| e.song.clone())
                };
                if let Some(ns) = next_song {
                    let ctrl = Arc::clone(&self.state.ctrl);
                    tasks.push(Task::perform(
                        async move {
                            ctrl.preload_next_song(&ns).await;
                        },
                        |_| Message::Noop,
                    ));
                }
            }
        }

        // Track completion (consume atomically so async track resolution never skips repeatedly)
        if !self.state.stream_loading && self.state.ctrl.player.consume_completion() {
            self.state.telemetry.is_completed = false;
            let stop_after = {
                let mut st = self.state.ctrl.sleep_timer.lock().expect("sleep timer");
                let stop = st.stop_on_song_end();
                if stop {
                    st.cancel();
                }
                stop
            };
            if stop_after {
                self.state.ctrl.player.stop();
                self.state.push_toast("Stopped playback at end of song");
                self.broadcast_smtc();
            } else {
                let keep_paused = self.state.ctrl.settings.keep_paused_on_song_change();
                let next_task = self.advance_track_internal(!keep_paused);
                tasks.push(next_task);
            }
        }

        // Tray commands
        let mut tray_cmds = Vec::new();
        if let Ok(mut rx) = self.rt.tray_rx.lock() {
            while let Ok(cmd) = rx.try_recv() {
                tray_cmds.push(cmd);
            }
        }
        for cmd in tray_cmds {
            match cmd {
                TrayCommand::ShowHide => {
                    self.state.window_minimized = false;
                    if let Some(id) = self.state.main_window {
                        tasks.push(Task::batch([
                            window::minimize(id, false),
                            window::gain_focus(id),
                        ]));
                    } else {
                        tasks.push(self.reopen_main_window());
                    }
                }
                TrayCommand::PlayPause => tasks.push(self.toggle_play_pause()),
                TrayCommand::Previous => tasks.push(self.step_previous_track()),
                TrayCommand::Next => tasks.push(self.advance_next_track()),
                TrayCommand::ToggleMiniplayer => tasks.push(self.update(Message::ToggleMiniplayer)),
                TrayCommand::Quit => {
                    self.perform_clean_shutdown();
                    return iced::exit();
                }
            }
        }

        // SMTC events
        let mut smtc_events = Vec::new();
        if let Ok(mut rx) = self.rt.smtc_rx.lock() {
            while let Ok(ev) = rx.try_recv() {
                smtc_events.push(ev);
            }
        }
        for ev in smtc_events {
            match ev {
                SmtcButtonEvent::Play => {
                    self.state.ctrl.player.play();
                    self.broadcast_smtc();
                }
                SmtcButtonEvent::Pause => {
                    self.state.ctrl.player.pause();
                    self.broadcast_smtc();
                }
                SmtcButtonEvent::Stop => self.state.ctrl.player.stop(),
                SmtcButtonEvent::Next => tasks.push(self.advance_next_track()),
                SmtcButtonEvent::Previous => tasks.push(self.step_previous_track()),
                SmtcButtonEvent::FastForward => {
                    self.state
                        .ctrl
                        .player
                        .seek_ms(self.state.telemetry.position_ms + 10_000);
                }
                SmtcButtonEvent::Rewind => {
                    self.state
                        .ctrl
                        .player
                        .seek_ms((self.state.telemetry.position_ms - 10_000).max(0));
                }
            }
        }

        // Taskbar thumb toolbar events
        let mut tb_cmds = Vec::new();
        if let Ok(mut rx) = self.rt.taskbar_rx.lock() {
            while let Ok(ev) = rx.try_recv() {
                tb_cmds.push(ev);
            }
        }
        for cmd in tb_cmds {
            match cmd {
                TaskbarCommand::PlayPause => tasks.push(self.toggle_play_pause()),
                TaskbarCommand::Previous => tasks.push(self.step_previous_track()),
                TaskbarCommand::Next => tasks.push(self.advance_next_track()),
            }
        }

        // Matugen palette live updates
        let matugen_updated = if let Ok(mut rx) = self.rt.matugen_rx.lock() {
            let mut updated = false;
            while let Ok(pal_opt) = rx.try_recv() {
                self.state.matugen_palette = pal_opt;
                updated = true;
            }
            updated
        } else {
            false
        };
        if matugen_updated {
            self.refresh_theme_and_dwm();
        }

        // Single-instance restore / URI scheme forwarding
        let mut restore_payloads = Vec::new();
        if let Ok(mut rx) = self.rt.restore_rx.lock() {
            while let Ok(p) = rx.try_recv() {
                restore_payloads.push(p);
            }
        }
        for payload in restore_payloads {
            if let Some(id) = self.state.main_window {
                tasks.push(Task::batch([
                    window::minimize(id, false),
                    window::gain_focus(id),
                ]));
            } else {
                tasks.push(self.reopen_main_window());
            }
            if let Some(uri) = payload {
                tasks.push(self.handle_forwarded_uri(&uri));
            }
        }

        // Listen Together incoming events
        let mut lt_events = Vec::new();
        if let Ok(mut rx) = self.rt.lt_rx.lock() {
            while let Ok(ev) = rx.try_recv() {
                lt_events.push(ev);
            }
        }
        for ev in lt_events {
            self.process_listen_together_event(ev);
        }

        // Periodic SMTC / Taskbar progress refresh (every ~500 ms)
        if self.rt.last_smtc_update.elapsed() >= Duration::from_millis(500) {
            self.rt.last_smtc_update = Instant::now();
            self.update_playback_indicators();
        }

        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    fn handle_window_event(&mut self, id: window::Id, ev: window::Event) -> Task<Message> {
        match ev {
            window::Event::CloseRequested => {
                if Some(id) == self.state.mini_window {
                    self.state.mini_window = None;
                    return window::close(id);
                }
                if Some(id) == self.state.main_window {
                    return self.handle_main_close_request(id);
                }
                Task::none()
            }
            window::Event::Focused => {
                if Some(id) == self.state.main_window {
                    self.state.window_minimized = false;
                }
                Task::none()
            }
            window::Event::Resized(size) => {
                if Some(id) == self.state.main_window {
                    self.state.window_minimized = size.width < 1.0 || size.height < 1.0;
                    if !self.state.main_fullscreen && !self.state.window_minimized {
                        self.state
                            .ctrl
                            .settings
                            .set_i32("savedWidth", size.width as i32);
                        self.state
                            .ctrl
                            .settings
                            .set_i32("savedHeight", size.height as i32);
                    }
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn handle_main_close_request(&mut self, id: window::Id) -> Task<Message> {
        let _ = self.state.ctrl.save_queue();
        let _ = self.state.ctrl.settings.flush();
        if self.state.ctrl.settings.minimize_to_tray_on_close() {
            self.state.main_window = None;
            if let Some(ref tray) = self.state.tray {
                tray.update_window_visible(false);
            }
            return window::close(id);
        }
        self.perform_clean_shutdown();
        iced::exit()
    }

    fn handle_keyboard_shortcut(
        &mut self,
        key: keyboard::Key,
        physical: keyboard::key::Physical,
        mods: keyboard::Modifiers,
    ) -> Task<Message> {
        let seek_secs = i64::from(
            self.state
                .ctrl
                .settings
                .get_i32(metrolist_settings::keys::SEEK_DURATION_SECONDS, 10),
        );
        let Some(action) = resolve_shortcut(
            &key,
            physical,
            mods,
            self.state.text_input_focused,
            seek_secs,
        ) else {
            return Task::none();
        };

        match action {
            ShortcutAction::FocusSearch => {
                self.state.search_overlay_open = true;
                iced::widget::operation::focus("global-search-input")
            }
            ShortcutAction::OpenSettings => {
                self.state.modal = ModalOverlay::Settings(SettingsPageId::Appearance);
                Task::none()
            }
            ShortcutAction::ToggleShortcutsHelp => {
                self.state.modal = if self.state.modal == ModalOverlay::ShortcutsHelp {
                    ModalOverlay::None
                } else {
                    ModalOverlay::ShortcutsHelp
                };
                Task::none()
            }
            ShortcutAction::ToggleLogsViewer => {
                if self.state.modal == ModalOverlay::LogsViewer {
                    self.state.modal = ModalOverlay::None;
                } else {
                    self.state.app_log_tail =
                        read_log_tail(&self.state.ctrl.paths.logs_dir().join("app.log"));
                    self.state.modal = ModalOverlay::LogsViewer;
                }
                Task::none()
            }
            ShortcutAction::ToggleSidebar => {
                self.state.sidebar_collapsed = !self.state.sidebar_collapsed;
                Task::none()
            }
            ShortcutAction::TogglePlayPause => self.toggle_play_pause(),
            ShortcutAction::NextTrack => self.advance_next_track(),
            ShortcutAction::PreviousTrack => self.step_previous_track(),
            ShortcutAction::SeekRelativeSecs(s) => {
                let target = (self.state.telemetry.position_ms + s * 1000).max(0);
                self.state.ctrl.player.seek_ms(target);
                Task::none()
            }
            ShortcutAction::SeekTenth(digit) => {
                let dur = self.state.telemetry.duration_ms.max(0);
                let target = (dur * i64::from(digit)) / 10;
                self.state.ctrl.player.seek_ms(target);
                Task::none()
            }
            ShortcutAction::VolumeDelta(delta) => {
                self.update(Message::SetVolume(self.state.volume + delta))
            }
            ShortcutAction::ToggleMute => self.update(Message::ToggleMute),
            ShortcutAction::ToggleShuffle => self.update(Message::ToggleShuffle),
            ShortcutAction::CycleRepeat => self.update(Message::CycleRepeat),
            ShortcutAction::ToggleLyricsDrawer => {
                self.update(Message::SetRightPanel(RightPanelMode::Lyrics))
            }
            ShortcutAction::ToggleQueueDrawer => {
                self.update(Message::SetRightPanel(RightPanelMode::Queue))
            }
            ShortcutAction::ToggleFullscreenPlayer => self.update(Message::ToggleFullscreenPlayer),
            ShortcutAction::ToggleVideoViewer => self.update(Message::ToggleVideoMode),
            ShortcutAction::ToggleCaptions => {
                let k = metrolist_settings::keys::SHOW_LYRICS_ON_PLAYER;
                let cur = self.state.ctrl.settings.get_bool(k, true);
                self.state.ctrl.settings.set_bool(k, !cur);
                Task::none()
            }
            ShortcutAction::ToggleDeviceConnect => {
                self.state.modal = if self.state.modal == ModalOverlay::DeviceConnect {
                    ModalOverlay::None
                } else {
                    ModalOverlay::DeviceConnect
                };
                Task::none()
            }
            ShortcutAction::RefreshCurrentScreen => {
                let d = self.state.destination.clone();
                self.force_reload_destination(&d)
            }
            ShortcutAction::ToggleNativeFullscreen => self.update(Message::ToggleNativeFullscreen),
            ShortcutAction::DismissOrBack => {
                if self.state.search_overlay_open {
                    self.state.search_overlay_open = false;
                    Task::none()
                } else if self.state.modal != ModalOverlay::None {
                    self.state.modal = ModalOverlay::None;
                    Task::none()
                } else if self.state.fullscreen_player {
                    self.state.fullscreen_player = false;
                    Task::none()
                } else {
                    self.update(Message::NavigateBack)
                }
            }
        }
    }

    fn navigate_to(&mut self, dest: NavDestination) -> Task<Message> {
        if self.state.destination != dest {
            let prev = std::mem::replace(&mut self.state.destination, dest.clone());
            self.state.back_stack.push(prev);
            self.state.forward_stack.clear();
            self.state.page_fade_anim = 0.0;
        }
        self.state.search_overlay_open = false;
        self.state.modal = ModalOverlay::None;
        self.state.fullscreen_player = false;
        self.ensure_destination_loaded(&dest)
    }

    fn ensure_destination_loaded(&mut self, dest: &NavDestination) -> Task<Message> {
        match dest {
            NavDestination::Home if self.state.home_page.is_none() => {
                self.force_reload_destination(dest)
            }
            NavDestination::Explore if self.state.explore_page.is_none() => {
                self.force_reload_destination(dest)
            }
            NavDestination::Charts if self.state.charts_page.is_none() => {
                self.force_reload_destination(dest)
            }
            NavDestination::Search(q) => self.run_search(q.clone(), self.state.search_filter),
            NavDestination::Album { id, .. } if !self.state.album_cache.contains_key(id) => {
                self.force_reload_destination(dest)
            }
            NavDestination::Artist { id, .. } | NavDestination::AboutArtist { id, .. }
                if !self.state.artist_cache.contains_key(id) =>
            {
                self.force_reload_destination(dest)
            }
            NavDestination::Playlist { id, .. } if !self.state.playlist_cache.contains_key(id) => {
                self.force_reload_destination(dest)
            }
            NavDestination::Browse { id, params, .. }
                if !self
                    .state
                    .browse_cache
                    .contains_key(&browse_cache_key(id, params.as_deref())) =>
            {
                self.force_reload_destination(dest)
            }
            NavDestination::Library
            | NavDestination::History
            | NavDestination::Statistics
            | NavDestination::Wrapped
            | NavDestination::Downloads => {
                self.state.reload_library_snapshots();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn force_reload_destination(&mut self, dest: &NavDestination) -> Task<Message> {
        let ctrl = Arc::clone(&self.state.ctrl);
        match dest {
            NavDestination::Home => {
                self.state.home_loading = true;
                Task::perform(
                    async move { ctrl.load_home(None, None).await.map_err(|e| e.to_string()) },
                    Message::HomeLoaded,
                )
            }
            NavDestination::Explore => Task::perform(
                async move { ctrl.youtube.explore().await.map_err(|e| e.to_string()) },
                Message::ExploreLoaded,
            ),
            NavDestination::Charts => Task::perform(
                async move { ctrl.youtube.charts().await.map_err(|e| e.to_string()) },
                Message::ChartsLoaded,
            ),
            NavDestination::Search(q) => self.run_search(q.clone(), self.state.search_filter),
            NavDestination::Album { id, .. } => {
                let aid = id.clone();
                Task::perform(
                    async move {
                        let res = ctrl.youtube.album(&aid).await.map_err(|e| e.to_string());
                        (aid, res)
                    },
                    |(id, res)| Message::AlbumLoaded(id, res),
                )
            }
            NavDestination::Artist { id, .. } | NavDestination::AboutArtist { id, .. } => {
                let aid = id.clone();
                Task::perform(
                    async move {
                        let res = ctrl.youtube.artist(&aid).await.map_err(|e| e.to_string());
                        (aid, res)
                    },
                    |(id, res)| Message::ArtistLoaded(id, res),
                )
            }
            NavDestination::Playlist { id, .. } => {
                let pid = id.clone();
                Task::perform(
                    async move {
                        let res = ctrl.youtube.playlist(&pid).await.map_err(|e| e.to_string());
                        (pid, res)
                    },
                    |(id, res)| Message::PlaylistLoaded(id, res),
                )
            }
            NavDestination::Browse { id, title, params } => {
                let cache_key = browse_cache_key(id, params.as_deref());
                let bid = id.clone();
                let t = title.clone();
                let prm = params.clone();
                Task::perform(
                    async move {
                        let res = if bid.starts_with("VL")
                            || bid.starts_with("PL")
                            || bid.starts_with("RD")
                        {
                            ctrl.youtube
                                .playlist(&bid)
                                .await
                                .map(|(pl, mut p)| {
                                    p.title = pl.map(|m| m.title).or(p.title).or(Some(t));
                                    p
                                })
                                .map_err(|e| e.to_string())
                        } else {
                            ctrl.youtube
                                .browse(&bid, prm.as_deref())
                                .await
                                .map(|mut p| {
                                    if p.title.as_deref().is_none_or(str::is_empty) {
                                        p.title = Some(t);
                                    }
                                    p
                                })
                                .map_err(|e| e.to_string())
                        };
                        (cache_key, res)
                    },
                    |(id, res)| Message::BrowseLoaded(id, res),
                )
            }
            _ => {
                self.state.reload_library_snapshots();
                Task::none()
            }
        }
    }

    fn run_search(
        &mut self,
        query: String,
        filter: Option<metrolist_innertube::models::SearchFilter>,
    ) -> Task<Message> {
        self.state.search_loading = true;
        let ctrl = Arc::clone(&self.state.ctrl);
        Task::perform(
            async move {
                if let Some(f) = filter {
                    let page = ctrl
                        .youtube
                        .search_filtered(&query, f)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok((
                        query,
                        Some(f),
                        metrolist_innertube::models::SearchSummaryPage {
                            summaries: Vec::new(),
                            online_search_failed: false,
                        },
                        Some(page),
                    ))
                } else {
                    let summary = ctrl
                        .youtube
                        .search_summary(&query)
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok((query, None, summary, None))
                }
            },
            Message::SearchLoaded,
        )
    }

    fn toggle_play_pause(&mut self) -> Task<Message> {
        if self.state.telemetry.is_playing {
            self.state.ctrl.player.pause();
            self.broadcast_smtc();
            self.update_discord_presence();
            Task::none()
        } else if self.state.telemetry.track_id.is_some() {
            self.state.ctrl.player.play();
            self.broadcast_smtc();
            self.update_discord_presence();
            Task::none()
        } else if self.state.current_song().is_some() {
            self.start_current_track(true)
        } else {
            Task::none()
        }
    }

    fn advance_next_track(&mut self) -> Task<Message> {
        self.advance_track_internal(true)
    }

    fn advance_track_internal(&mut self, autoplay: bool) -> Task<Message> {
        let advanced = {
            let mut q = self.state.ctrl.queue.lock().expect("queue lock");
            q.step_next().is_some()
        };
        if advanced {
            self.state.sync_queue_snapshot();
            self.start_current_track(autoplay)
        } else {
            self.state.ctrl.player.stop();
            self.stop_video_pipe();
            self.broadcast_smtc();
            Task::none()
        }
    }

    fn step_previous_track(&mut self) -> Task<Message> {
        if self.state.telemetry.position_ms > 5000 {
            self.state.ctrl.player.seek_ms(0);
            return Task::none();
        }
        let moved = {
            let mut q = self.state.ctrl.queue.lock().expect("queue lock");
            q.step_previous().is_some()
        };
        if moved {
            self.state.sync_queue_snapshot();
            self.start_current_track(true)
        } else {
            self.state.ctrl.player.seek_ms(0);
            Task::none()
        }
    }

    fn start_current_track(&mut self, _autoplay: bool) -> Task<Message> {
        let Some(song) = self.state.current_song().cloned() else {
            return Task::none();
        };
        let _ = self.state.ctrl.player.consume_completion();
        self.state.telemetry.is_completed = false;
        self.stop_video_pipe();
        self.state.sponsorblock_segments.clear();
        self.state.translated_lyrics_lines.clear();
        self.state.stream_loading = true;
        self.state.last_telemetry_error_shown = None;
        self.state.stream_request_id = self.state.stream_request_id.wrapping_add(1);
        let req_id = self.state.stream_request_id;
        let want_video = self.state.video_mode_active
            || self.state.ctrl.settings.get_bool(
                metrolist_settings::keys::MUSIC_VIDEO_PLAYBACK_ENABLED,
                false,
            );

        let mut tasks = Vec::new();
        let ctrl_stream = Arc::clone(&self.state.ctrl);
        let song_stream = song.clone();
        tasks.push(Task::perform(
            async move {
                let res = ctrl_stream
                    .resolve_playback_source(&song_stream, want_video)
                    .await
                    .map(Box::new)
                    .map_err(|e| e.to_string());
                let vurl = res.as_ref().ok().and_then(|s| s.video_url.clone());
                (req_id, song_stream.id, vurl, res)
            },
            |(request_id, song_id, video_url, result)| Message::StreamResolved {
                request_id,
                song_id,
                video_url,
                result,
            },
        ));

        if self.state.ctrl.settings.sponsor_block_enabled() {
            let ctrl_sb = Arc::clone(&self.state.ctrl);
            let song_sb = song.clone();
            let sid = song.id.clone();
            tasks.push(Task::perform(
                async move {
                    let segs = ctrl_sb.sponsorblock.segments(Some(&song_sb), true).await;
                    (sid, segs)
                },
                |(id, segs)| Message::SponsorBlockLoaded(id, segs),
            ));
        }

        tasks.push(self.fetch_lyrics_task(song.clone()));

        if let Some(thumb) = song_thumbnail_url(&song) {
            if self.state.cover_handles.contains_key(&thumb) {
                tasks.push(self.spawn_cover_art_effects(thumb));
            } else {
                tasks.push(self.fetch_missing_covers(vec![thumb]));
            }
        }

        // Queue radio continuation if nearing end of queue
        let (should_radio, sid, pl_id, cont) = {
            let q = self.state.ctrl.queue.lock().expect("queue lock");
            let len = q.items().len();
            let cur = q.current_index().unwrap_or(0);
            (
                cur + 2 >= len,
                song.id.clone(),
                q.playlist_id.clone(),
                q.continuation.clone(),
            )
        };
        if should_radio && !song.is_local {
            let ctrl_rad = Arc::clone(&self.state.ctrl);
            tasks.push(Task::perform(
                async move {
                    match ctrl_rad
                        .youtube
                        .next_up(Some(&sid), pl_id.as_deref(), None, cont.as_deref())
                        .await
                    {
                        Ok((items, next_c)) => (sid, items, next_c),
                        Err(_) => (sid, Vec::new(), None),
                    }
                },
                |(s, items, c)| Message::RadioContinuationLoaded(s, items, c),
            ));
        }

        self.broadcast_smtc();
        Task::batch(tasks)
    }

    fn fetch_lyrics_task(&mut self, song: SongItem) -> Task<Message> {
        if self.rt.last_lyrics_song.as_deref() == Some(&song.id) {
            return Task::none();
        }
        self.rt.last_lyrics_song = Some(song.id.clone());
        self.state.lyrics_loading = true;
        let ctrl = Arc::clone(&self.state.ctrl);
        let sid = song.id.clone();
        Task::perform(
            async move {
                let res = ctrl
                    .fetch_or_load_lyrics(&song, false)
                    .await
                    .map_err(|e| e.to_string());
                (sid, res)
            },
            |(id, res)| Message::LyricsLoaded(id, res),
        )
    }

    fn fetch_missing_covers(&mut self, urls: Vec<String>) -> Task<Message> {
        static COVER_SEMAPHORE: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> =
            std::sync::OnceLock::new();
        let sem =
            Arc::clone(COVER_SEMAPHORE.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(6))));
        let mut tasks = Vec::new();
        for url in urls.into_iter().take(24) {
            if url.is_empty()
                || self.state.cover_handles.contains_key(&url)
                || self.state.pending_cover_fetches.contains(&url)
            {
                continue;
            }
            self.state.pending_cover_fetches.insert(url.clone());
            let ctrl = Arc::clone(&self.state.ctrl);
            let permit_sem = Arc::clone(&sem);
            tasks.push(Task::perform(
                async move {
                    let _permit = permit_sem.acquire().await;
                    let Some(bytes) = ctrl.image_cache.fetch_or_get(&url).await else {
                        return (url, ImageHandle::from_bytes(Vec::new()), false);
                    };
                    let handle = tokio::task::spawn_blocking(move || {
                        assets::decode_resized_handle(&bytes, 160)
                    })
                    .await
                    .unwrap_or_else(|_| ImageHandle::from_bytes(Vec::new()));
                    (url, handle, true)
                },
                |(u, handle, ok)| Message::CoverFetched(u, handle, ok),
            ));
        }
        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    fn spawn_cover_art_effects(&mut self, url: String) -> Task<Message> {
        if self.rt.last_cover_extract_song.as_deref() == Some(url.as_str()) {
            return Task::none();
        }
        self.rt.last_cover_extract_song = Some(url.clone());
        let ctrl = Arc::clone(&self.state.ctrl);
        Task::perform(
            async move {
                let bytes_opt = ctrl.image_cache.fetch_or_get(&url).await;
                let (seed, preblurred) = match bytes_opt {
                    Some(bytes) => {
                        let url_clone = url.clone();
                        tokio::task::spawn_blocking(move || {
                            let seed = metrolist_core::extract_seed_color_from_image_bytes(&bytes);
                            let preblurred =
                                PreblurredArtwork::from_encoded_bytes(url_clone, &bytes);
                            (seed, preblurred)
                        })
                        .await
                        .unwrap_or((None, None))
                    }
                    None => (None, None),
                };
                (url, seed, preblurred)
            },
            |(url, seed, preblurred)| Message::CoverEffectsReady {
                url,
                seed,
                preblurred,
            },
        )
    }

    fn refresh_theme_and_dwm(&mut self) {
        self.state.refresh_palette();
        let dark = self.state.active_scheme.is_dark;
        if self.rt.last_dwm_dark != Some(dark) {
            self.rt.last_dwm_dark = Some(dark);
            if let Some(hwnd) = *self.rt.hwnd_slot.lock().expect("hwnd slot") {
                let _ = update_dwm_dark_mode(hwnd, dark);
            }
        }
    }

    fn apply_eq_to_player(&self) {
        let cfg = EqualizerConfiguration {
            profile: self.state.eq_enabled.then(|| self.state.eq_profile.clone()),
            preamp_db: f64::from(self.state.eq_preamp_db),
        };
        self.state.ctrl.player.set_equalizer(cfg);
    }

    fn save_eq_profile(&self) {
        if let Ok(json) = serde_json::to_string(&self.state.eq_profile) {
            self.state
                .ctrl
                .settings
                .set_string(EQUALIZER_CURRENT_PROFILE_JSON, json);
        }
        self.state
            .ctrl
            .settings
            .set_f32(AUDIO_BOOST_DB, self.state.eq_preamp_db);
    }

    fn broadcast_smtc(&self) {
        if let Some(ref smtc) = self.state.smtc {
            let meta = AppController::smtc_metadata_for(self.state.current_song());
            smtc.update_metadata(meta);
        }
        self.update_playback_indicators();
    }

    fn update_playback_indicators(&self) {
        let pb = self.state.ctrl.smtc_playback_update();
        if let Some(ref smtc) = self.state.smtc {
            smtc.update_playback(pb);
        }
        if let Some(ref tb) = *self.rt.taskbar_slot.lock().expect("taskbar slot") {
            let progress = if pb.duration_ms > 0 {
                Some((pb.position_ms as f32 / pb.duration_ms as f32).clamp(0.0, 1.0))
            } else {
                None
            };
            tb.update(TaskbarThumbState {
                is_playing: pb.is_playing,
                can_previous: pb.can_previous,
                can_next: pb.can_next,
                progress,
            });
        }
        if let Some(ref tray) = self.state.tray {
            tray.update_playing(pb.is_playing);
            if let Some(s) = self.state.current_song() {
                let tip = format!("Metrowave - {}", s.title);
                let mut prev = self.rt.last_tray_tooltip.lock().expect("tray tip lock");
                if prev.as_deref() != Some(&tip) {
                    *prev = Some(tip.clone());
                    tray.update_tooltip(&tip);
                }
            }
        }
    }

    fn update_discord_presence(&self) {
        if !self.state.ctrl.settings.get_bool("discordEnabled", false) {
            return;
        }
        let Some(song) = self.state.current_song().cloned() else {
            return;
        };
        let is_playing = self.state.telemetry.is_playing;
        let cur_key = (song.id.clone(), is_playing);
        {
            let mut last = self.rt.last_discord_track.lock().expect("dc last");
            if last.as_ref() == Some(&cur_key) {
                return;
            }
            *last = Some(cur_key);
        }

        let artist = song
            .artists
            .first()
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "Unknown Artist".into());
        let artist_id = song
            .artists
            .first()
            .and_then(|a| a.id.clone())
            .unwrap_or_default();
        let album = song.album.as_ref().map(|a| a.name.clone());
        let album_id = song
            .album
            .as_ref()
            .and_then(|a| a.id.clone())
            .unwrap_or_default();
        let now_s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let pos_s = self.state.telemetry.position_ms / 1000;
        let dur_s = self.state.telemetry.duration_ms / 1000;
        let start_ts = is_playing.then_some(now_s - pos_s);
        let end_ts = (is_playing && dur_s > 0).then_some(now_s + (dur_s - pos_s));

        let activity = build_discord_activity(
            &DiscordTemplateConfig::default(),
            &song.id,
            &song.title,
            song.thumbnail.as_deref(),
            &artist,
            &artist_id,
            None,
            album.as_deref(),
            &album_id,
            start_ts,
            end_ts,
        );

        if let Ok(mut guard) = self.rt.discord_ipc.lock()
            && let Some(ref mut ipc) = *guard
        {
            let _ = ipc.set_activity(Some(&activity), !is_playing);
        }
        if let Some(gw) = self.rt.discord_gateway.lock().expect("gw").clone() {
            let frame = activity.to_gateway_presence_frame(DISCORD_APP_ID, !is_playing);
            tokio::spawn(async move {
                let _ = gw.send_presence(frame).await;
            });
        }
    }

    fn start_video_pipe(&self, url: &str) {
        self.stop_video_pipe();
        let Ok(runner) = FfmpegRunner::discover() else {
            return;
        };
        let Ok(mut pipe) = runner.spawn_rgba_video_stream(
            url,
            640,
            360,
            false,
            (self.state.telemetry.position_ms as f64) / 1000.0,
        ) else {
            return;
        };
        self.rt.video_stop.store(false, Ordering::Relaxed);
        let stop = Arc::clone(&self.rt.video_stop);
        let (tx, rx) = std::sync::mpsc::sync_channel(2);
        *self.rt.video_rx.lock().expect("vrx") = Some(rx);
        std::thread::Builder::new()
            .name("FFmpeg-Video-Pipe".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match pipe.next_rgba_frame() {
                        Ok(Some(rgba)) => {
                            if tx.try_send((pipe.width, pipe.height, rgba)).is_err() {
                                std::thread::sleep(Duration::from_millis(16));
                            }
                        }
                        _ => break,
                    }
                }
            })
            .ok();
    }

    fn stop_video_pipe(&self) {
        self.rt.video_stop.store(true, Ordering::Relaxed);
        *self.rt.video_rx.lock().expect("vrx") = None;
    }

    fn handle_listen_together_action(&mut self, act: ListenTogetherUiAction) -> Task<Message> {
        let server_url = self.state.ctrl.settings.listen_together_server_url();
        let username = self
            .state
            .account_info
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "Listener".into());
        let tx = self.rt.lt_tx.clone();
        let existing = self.rt.lt_client.lock().expect("lt").clone();

        match act {
            ListenTogetherUiAction::Leave => {
                if let Some(c) = self.rt.lt_client.lock().expect("lt").take() {
                    c.close();
                }
                self.state.lt_room_state = None;
                self.state.lt_status = "Left room".into();
                Task::none()
            }
            ListenTogetherUiAction::Create => {
                self.state.lt_status = "Creating Listen Together room...".into();
                let client_slot = existing;
                let url = server_url.clone();
                let tx_c = tx.clone();
                Task::perform(
                    async move {
                        let client = match client_slot {
                            Some(c) => c,
                            None => Arc::new(
                                ListenTogetherClient::connect(
                                    &url,
                                    env!("CARGO_PKG_VERSION"),
                                    tx_c,
                                )
                                .await
                                .map_err(|e| e.to_string())?,
                            ),
                        };
                        client
                            .send(
                                &ListenTogetherMessage::CreateRoom(CreateRoomPayload { username }),
                                1,
                            )
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(client)
                    },
                    |res: Result<Arc<ListenTogetherClient>, String>| match res {
                        Ok(_) => Message::ListenTogetherEventReceived("CreateRoom sent".into()),
                        Err(e) => Message::ListenTogetherEventReceived(format!("Error: {e}")),
                    },
                )
            }
            ListenTogetherUiAction::Join => {
                let code = self.state.lt_room_code_input.trim().to_string();
                if code.is_empty() {
                    self.state.push_toast("Enter a Listen Together room code");
                    return Task::none();
                }
                self.state.lt_status = format!("Joining room {code}...");
                Task::perform(
                    async move {
                        let client = match existing {
                            Some(c) => c,
                            None => Arc::new(
                                ListenTogetherClient::connect(
                                    &server_url,
                                    env!("CARGO_PKG_VERSION"),
                                    tx,
                                )
                                .await
                                .map_err(|e| e.to_string())?,
                            ),
                        };
                        client
                            .send(
                                &ListenTogetherMessage::JoinRoom(JoinRoomPayload {
                                    room_code: code,
                                    username,
                                }),
                                2,
                            )
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(())
                    },
                    |res: Result<(), String>| match res {
                        Ok(()) => Message::ListenTogetherEventReceived("JoinRoom sent".into()),
                        Err(e) => Message::ListenTogetherEventReceived(format!("Error: {e}")),
                    },
                )
            }
        }
    }

    fn process_listen_together_event(&mut self, ev: ListenTogetherEvent) {
        match ev {
            ListenTogetherEvent::Connected => {
                self.state.lt_status = "Connected to Listen Together server".into();
            }
            ListenTogetherEvent::Disconnected(reason) => {
                self.state.lt_status = if reason.is_empty() {
                    "Disconnected".into()
                } else {
                    format!("Disconnected: {reason}")
                };
            }
            ListenTogetherEvent::Message { message, .. } => match *message {
                ListenTogetherMessage::RoomCreated(p) => {
                    self.state.lt_room_code_input = p.room_code.clone();
                    self.state.lt_status = format!("Room created: {}", p.room_code);
                }
                ListenTogetherMessage::JoinApproved(p) => {
                    self.state.lt_room_state = p.state;
                    self.state.lt_status = "Joined room".into();
                }
                ListenTogetherMessage::UserJoined(u) => {
                    if let Some(ref mut room) = self.state.lt_room_state {
                        room.users.push(UserInfo {
                            user_id: u.user_id,
                            username: u.username,
                            is_host: false,
                            is_connected: true,
                        });
                    }
                }
                ListenTogetherMessage::JoinRequest(req) => {
                    self.state.lt_status = format!("Join request from {}", req.username);
                }
                ListenTogetherMessage::PlaybackAction(act) => {
                    self.state.lt_status = format!("Remote action: {}", act.action);
                }
                ListenTogetherMessage::Error(err) => {
                    self.state.lt_status = format!("Room error: {}", err.message);
                }
                _ => {}
            },
        }
    }

    fn handle_forwarded_uri(&mut self, raw: &str) -> Task<Message> {
        let trimmed = raw.trim();
        if trimmed.starts_with("metrolist-auth://discord/callback") {
            if let Some(code) = extract_query_param(trimmed, "code")
                && let Some(pkce) = self.rt.pending_discord_pkce.lock().expect("pkce").take()
            {
                let http = self.state.ctrl.http.clone();
                let settings = self.state.ctrl.settings.clone();
                return Task::perform(
                    async move {
                        let tok = exchange_discord_code(&http, &code, &pkce.verifier)
                            .await
                            .map_err(|e| e.to_string())?;
                        settings.set_string("discordAccessToken", &tok.access_token);
                        if let Some(rt) = tok.refresh_token {
                            settings.set_string("discordRefreshToken", rt);
                        }
                        fetch_discord_current_user(&http, &tok.access_token)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    Message::DiscordConnected,
                );
            }
            return Task::none();
        }
        if let Some(rest) = trimmed.strip_prefix("metrolist://") {
            let path = rest.trim_start_matches('/');
            if let Some(code) = path.strip_prefix("listen-together/") {
                self.state.lt_room_code_input = code.to_string();
                return self.navigate_to(NavDestination::ListenTogether);
            }
            if let Some(q) = path.strip_prefix("search/") {
                let decoded = urlencoding::decode(q)
                    .map(|s| s.into_owned())
                    .unwrap_or_else(|_| q.into());
                return self.navigate_to(NavDestination::Search(decoded));
            }
        }
        if Path::new(trimmed).is_file() && is_local_audio_file(Path::new(trimmed)) {
            let song = build_local_song_item(Path::new(trimmed));
            return self.update(Message::PlaySongList {
                songs: vec![song],
                start_index: 0,
                source_title: Some("Local File".into()),
                playlist_id: None,
            });
        }
        Task::none()
    }

    fn open_miniplayer_window(&mut self) -> Task<Message> {
        if let Some(mid) = self.state.mini_window {
            return window::gain_focus(mid);
        }
        let (id, task) = window::open(window::Settings {
            size: Size::new(360.0, 210.0),
            min_size: Some(Size::new(280.0, 140.0)),
            decorations: false,
            resizable: true,
            level: window::Level::AlwaysOnTop,
            exit_on_close_request: false,
            icon: make_window_icon(),
            ..Default::default()
        });
        self.state.mini_window = Some(id);
        task.map(Message::MiniWindowOpened)
    }

    fn reopen_main_window(&mut self) -> Task<Message> {
        let (w, h) = self.state.ctrl.settings.saved_window_size();
        let enable_sys_frame = self.state.ctrl.settings.enable_system_window_frame();
        let (id, task) = window::open(window::Settings {
            size: Size::new(w as f32, h as f32),
            min_size: Some(Size::new(820.0, 560.0)),
            decorations: enable_sys_frame,
            exit_on_close_request: false,
            icon: make_window_icon(),
            ..Default::default()
        });
        self.state.main_window = Some(id);
        if let Some(ref tray) = self.state.tray {
            tray.update_window_visible(true);
        }
        task.map(Message::MainWindowOpened)
    }

    fn perform_clean_shutdown(&mut self) {
        self.stop_video_pipe();
        if let Some(gw) = self.rt.discord_gateway.lock().expect("gw").take() {
            gw.close();
        }
        if let Some(lt) = self.rt.lt_client.lock().expect("lt").take() {
            lt.close();
        }
        if let Some(px) = self.rt.cast_proxy.lock().expect("px").take() {
            px.stop();
        }
        self.state.ctrl.clean_shutdown();
    }
}

fn parse_hex_argb(raw: &str) -> Option<u32> {
    let trimmed = raw.trim().trim_start_matches('#');
    if trimmed.len() == 6 {
        u32::from_str_radix(trimmed, 16)
            .ok()
            .map(|rgb| 0xFF00_0000 | rgb)
    } else if trimmed.len() == 8 {
        u32::from_str_radix(trimmed, 16).ok()
    } else {
        None
    }
}

fn save_sidebar_nav_items(ctrl: &AppController, items: &[NavItem]) {
    let encoded = items
        .iter()
        .map(|i| format!("{}:{}", i.id, i.visible))
        .collect::<Vec<_>>()
        .join(",");
    ctrl.settings.set_string("sidebarNavItems", encoded);
}

fn read_log_tail(path: &Path) -> String {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let lines: Vec<&str> = raw.lines().collect();
    let start = lines.len().saturating_sub(200);
    lines[start..].join("\n")
}

fn extract_query_param(url: &str, key: &str) -> Option<String> {
    let (_, query) = url.split_once('?')?;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
        {
            return Some(
                urlencoding::decode(v)
                    .map(|s| s.into_owned())
                    .unwrap_or_else(|_| v.into()),
            );
        }
    }
    None
}

fn open_system_browser(url: &str) -> std::io::Result<()> {
    std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn()?;
    Ok(())
}

fn build_local_song_item(path: &Path) -> SongItem {
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Local Track")
        .to_string();
    let path_str = path.to_string_lossy().to_string();
    let mut id = format!(
        "local_{}",
        metrolist_core::cache::sanitize_filename_component(&title)
    );
    if id.len() < 12 {
        id.push_str(&format!("_{}", path_str.len()));
    }
    SongItem {
        id,
        title,
        custom_title: None,
        custom_artist: None,
        thumbnail: None,
        artists: vec![ArtistTiny {
            id: None,
            name: "Local File".into(),
            thumbnail: None,
        }],
        album: None,
        duration: None,
        is_explicit: false,
        playlist_set_video_id: None,
        endpoint_params: Some(path_str),
        library_add_token: None,
        library_remove_token: None,
        music_video_type: None,
        explicitness: None,
        is_unavailable: false,
        is_uploaded: false,
        is_local: true,
        year: None,
        upload_entity_id: None,
        play_count_text: None,
        is_new: false,
        podcast_id: None,
    }
}

fn scan_local_folder_into_db(ctrl: &AppController, folder: &Path) -> usize {
    let mut count = 0usize;
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if is_local_audio_file(&path) {
                let item = build_local_song_item(&path);
                let mut entity = SongEntity::new(&item.id, &item.title);
                entity.is_local = true;
                entity.in_library = Some(now_epoch_ms());
                let _ = ctrl.db.with_conn(|c| {
                    upsert_song(c, &entity)?;
                    upsert_format(
                        c,
                        &FormatEntity {
                            id: item.id.clone(),
                            itag: 0,
                            mime_type: "audio/local".into(),
                            codecs: "local".into(),
                            bitrate: 0,
                            sample_rate: None,
                            content_length: entry.metadata().map(|m| m.len() as i64).unwrap_or(0),
                            loudness_db: None,
                            perceptual_loudness_db: None,
                            playback_url: Some(path.to_string_lossy().to_string()),
                        },
                    )
                });
                count += 1;
            }
        }
    }
    count
}

fn speed_dial_from_yt(item: &YTItem, index: i32) -> SpeedDialItem {
    let now = now_epoch_ms();
    match item {
        YTItem::Song(s) => SpeedDialItem {
            id: s.id.clone(),
            secondary_id: None,
            title: s.title.clone(),
            subtitle: Some(
                s.artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            subtitle_ids: None,
            thumbnail_url: s.thumbnail.clone(),
            r#type: "SONG".into(),
            explicit: s.is_explicit,
            index,
            create_date: now,
            album_id: s.album.as_ref().and_then(|a| a.id.clone()),
            album_name: s.album.as_ref().map(|a| a.name.clone()),
            music_video_type: s.music_video_type.clone(),
            explicitness: s.explicitness,
        },
        YTItem::Album(a) => SpeedDialItem {
            id: a.id.clone(),
            secondary_id: None,
            title: a.title.clone(),
            subtitle: a.year.map(|y| y.to_string()),
            subtitle_ids: None,
            thumbnail_url: a.thumbnail.clone(),
            r#type: "ALBUM".into(),
            explicit: a.is_explicit,
            index,
            create_date: now,
            album_id: Some(a.id.clone()),
            album_name: Some(a.title.clone()),
            music_video_type: None,
            explicitness: None,
        },
        YTItem::Artist(ar) => SpeedDialItem {
            id: ar.id.clone(),
            secondary_id: None,
            title: ar.title.clone(),
            subtitle: Some("Artist".into()),
            subtitle_ids: None,
            thumbnail_url: ar.thumbnail.clone(),
            r#type: "ARTIST".into(),
            explicit: false,
            index,
            create_date: now,
            album_id: None,
            album_name: None,
            music_video_type: None,
            explicitness: None,
        },
        YTItem::Playlist(pl) => SpeedDialItem {
            id: pl.id.clone(),
            secondary_id: None,
            title: pl.title.clone(),
            subtitle: pl.author.clone(),
            subtitle_ids: None,
            thumbnail_url: pl.thumbnail.clone(),
            r#type: "PLAYLIST".into(),
            explicit: false,
            index,
            create_date: now,
            album_id: None,
            album_name: None,
            music_video_type: None,
            explicitness: None,
        },
        YTItem::Podcast(pod) => SpeedDialItem {
            id: pod.id.clone(),
            secondary_id: None,
            title: pod.title.clone(),
            subtitle: pod.author.clone(),
            subtitle_ids: None,
            thumbnail_url: pod.thumbnail.clone(),
            r#type: "PLAYLIST".into(),
            explicit: false,
            index,
            create_date: now,
            album_id: None,
            album_name: None,
            music_video_type: None,
            explicitness: None,
        },
        YTItem::Episode(ep) => SpeedDialItem {
            id: ep.id.clone(),
            secondary_id: None,
            title: ep.title.clone(),
            subtitle: Some(
                ep.author
                    .as_ref()
                    .map(|a| a.name.clone())
                    .unwrap_or_default(),
            ),
            subtitle_ids: None,
            thumbnail_url: ep.thumbnail.clone(),
            r#type: "SONG".into(),
            explicit: false,
            index,
            create_date: now,
            album_id: None,
            album_name: None,
            music_video_type: None,
            explicitness: None,
        },
        YTItem::Browse(b) => SpeedDialItem {
            id: b.id.clone(),
            secondary_id: None,
            title: b.title.clone(),
            subtitle: None,
            subtitle_ids: None,
            thumbnail_url: b.thumbnail.clone(),
            r#type: "PLAYLIST".into(),
            explicit: false,
            index,
            create_date: now,
            album_id: None,
            album_name: None,
            music_video_type: None,
            explicitness: None,
        },
    }
}

fn collect_home_cover_urls(home: &HomePageData) -> Vec<String> {
    let mut urls = Vec::new();
    for sec in &home.sections {
        for item in &sec.items {
            if let Some(u) = yt_item_thumb(item) {
                urls.push(u);
            }
        }
    }
    urls
}

fn collect_browse_cover_urls(page: &BrowsePageData) -> Vec<String> {
    let mut urls = Vec::new();
    for sec in &page.sections {
        for item in &sec.items {
            if let Some(u) = yt_item_thumb(item) {
                urls.push(u);
            }
        }
    }
    urls
}

fn collect_search_cover_urls(page: &metrolist_innertube::models::SearchSummaryPage) -> Vec<String> {
    let mut urls = Vec::new();
    for sec in &page.summaries {
        for item in &sec.items {
            if let Some(u) = yt_item_thumb(item) {
                urls.push(u);
            }
        }
    }
    urls
}

fn yt_item_thumb(item: &YTItem) -> Option<String> {
    match item {
        YTItem::Song(s) => song_thumbnail_url(s),
        YTItem::Album(a) => a.thumbnail.clone(),
        YTItem::Artist(ar) => ar.thumbnail.clone(),
        YTItem::Playlist(p) => p.thumbnail.clone(),
        YTItem::Podcast(pod) => pod.thumbnail.clone(),
        YTItem::Episode(ep) => ep.thumbnail.clone(),
        YTItem::Browse(b) => b.thumbnail.clone(),
    }
}

async fn import_playlist_url(
    http: &reqwest::Client,
    url: &str,
    sp_dc: Option<String>,
    dz_arl: Option<String>,
    amz_cookie: Option<String>,
) -> Result<(String, Vec<ImportedTrack>), String> {
    let lower = url.to_ascii_lowercase();
    if lower.contains("open.spotify.com/playlist/") {
        let id = lower
            .split("playlist/")
            .nth(1)
            .and_then(|s| s.split(['?', '/']).next())
            .unwrap_or("");
        let mut imp = SpotifyImporter::new(http.clone(), sp_dc);
        let pl = imp
            .fetch_playlist_tracks(id)
            .await
            .map_err(|e| e.to_string())?;
        return Ok((pl.title, pl.tracks));
    }
    if lower.contains("deezer.com") {
        let id = lower
            .split("playlist/")
            .nth(1)
            .and_then(|s| s.split(['?', '/']).next())
            .unwrap_or("");
        let imp = DeezerImporter::new(http.clone(), dz_arl);
        let pl = imp
            .fetch_public_playlist(id)
            .await
            .map_err(|e| e.to_string())?;
        return Ok((pl.title, pl.tracks));
    }
    if lower.contains("music.apple.com") {
        let imp = AppleMusicImporter::new(http.clone());
        let pl = imp
            .fetch_public_playlist(url)
            .await
            .map_err(|e| e.to_string())?;
        return Ok((pl.title, pl.tracks));
    }
    if lower.contains("tidal.com") {
        let html = http
            .get(url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .text()
            .await
            .map_err(|e| e.to_string())?;
        let pl = parse_tidal_html(&html).map_err(|e| e.to_string())?;
        return Ok((pl.title, pl.tracks));
    }
    if lower.contains("amazon.") {
        let _imp = AmazonMusicImporter::new(http.clone(), amz_cookie, "music.amazon.com")
            .map_err(|e| e.to_string())?;
        return Err(
            "Sign in to Amazon Music WebView first, then select playlists from your library".into(),
        );
    }
    let text = http
        .get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let tracks = UniversalPlaylistParser::parse(&text).map_err(|e| e.to_string())?;
    Ok(("Imported URL Playlist".into(), tracks))
}

#[allow(clippy::too_many_arguments)]
async fn cast_song_to_device(
    ctrl: &AppController,
    dev: CastDevice,
    song: SongItem,
    position_ms: i64,
    proxy_slot: Arc<Mutex<Option<Arc<CastProxyServer>>>>,
    gc_slot: Arc<Mutex<Option<Arc<GoogleCastClient>>>>,
    fc_slot: Arc<Mutex<Option<Arc<FcastClient>>>>,
    dlna_slot: Arc<Mutex<Option<Arc<DlnaClient>>>>,
) -> Result<String, String> {
    let resolved = ctrl
        .resolve_playback_source(&song, false)
        .await
        .map_err(|e| e.to_string())?;

    let existing = proxy_slot.lock().expect("proxy lock").clone();
    let proxy = match existing {
        Some(p) => p,
        None => {
            let p = Arc::new(
                CastProxyServer::start(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
                    .await
                    .map_err(|e| e.to_string())?,
            );
            *proxy_slot.lock().expect("proxy lock") = Some(Arc::clone(&p));
            p
        }
    };

    let token = match resolved.spec.input {
        metrolist_media::player::MediaInput::File(path) => {
            let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
            proxy
                .stage(ProxySource::InMemory {
                    bytes: Arc::new(bytes),
                    mime_type: resolved.mime_type.unwrap_or_else(|| "audio/mp4".into()),
                })
                .map_err(|e| e.to_string())?
        }
        metrolist_media::player::MediaInput::Bytes { data, .. } => proxy
            .stage(ProxySource::InMemory {
                bytes: Arc::new(data),
                mime_type: resolved.mime_type.unwrap_or_else(|| "audio/mp4".into()),
            })
            .map_err(|e| e.to_string())?,
        metrolist_media::player::MediaInput::HttpRange { url, .. } => proxy
            .stage(ProxySource::UpstreamUrl {
                url,
                mime_type: resolved.mime_type.unwrap_or_else(|| "audio/mp4".into()),
                content_length: 0,
                user_agent: None,
            })
            .map_err(|e| e.to_string())?,
        metrolist_media::player::MediaInput::Hls { .. } => {
            return Err("HLS streams cannot be directly proxied to Cast yet".into());
        }
        metrolist_media::player::MediaInput::Sabr { bootstrap, .. } => {
            let bytes = metrolist_innertube::sabr::download_sabr_audio(
                &ctrl.http,
                &bootstrap,
                64 * 1024 * 1024,
            )
            .await
            .map_err(|e| e.to_string())?;
            proxy
                .stage(ProxySource::InMemory {
                    bytes: Arc::new(bytes),
                    mime_type: resolved.mime_type.unwrap_or_else(|| "audio/webm".into()),
                })
                .map_err(|e| e.to_string())?
        }
    };

    let host_ip = local_ipv4_for_target(&dev.host).unwrap_or_else(|| "127.0.0.1".into());
    let media_url = proxy.media_url(&host_ip, &token);
    let media = CastMedia {
        title: song.title,
        artist: song.artists.first().map(|a| a.name.clone()),
        album: song.album.map(|a| a.name),
        artwork_url: song.thumbnail,
        mime_type: "audio/mp4".into(),
        duration_ms: song.duration.map(|s| s * 1000).unwrap_or(0),
        content_length_bytes: 0,
    };

    match dev.protocol {
        CastProtocol::GoogleCast => {
            let (gc, _rx) = GoogleCastClient::connect(&dev.host, dev.port)
                .await
                .map_err(|e| e.to_string())?;
            gc.launch_default_receiver()
                .await
                .map_err(|e| e.to_string())?;
            gc.load(&media_url, &media, position_ms, true)
                .await
                .map_err(|e| e.to_string())?;
            *gc_slot.lock().expect("gc lock") = Some(Arc::new(gc));
        }
        CastProtocol::Fcast => {
            let (fc, _rx) = FcastClient::connect(&dev.host, dev.port, env!("CARGO_PKG_VERSION"))
                .await
                .map_err(|e| e.to_string())?;
            fc.load(&media_url, &media, position_ms)
                .await
                .map_err(|e| e.to_string())?;
            *fc_slot.lock().expect("fc lock") = Some(Arc::new(fc));
        }
        CastProtocol::Dlna => {
            let loc = dev
                .location
                .ok_or_else(|| "Missing UPnP descriptor URL for DLNA device".to_string())?;
            let dlna = DlnaClient::connect(ctrl.http.clone(), &loc)
                .await
                .map_err(|e| e.to_string())?;
            dlna.load(&media_url, &media, position_ms, true)
                .await
                .map_err(|e| e.to_string())?;
            *dlna_slot.lock().expect("dlna lock") = Some(Arc::new(dlna));
        }
    }
    Ok("Playing".into())
}

fn local_ipv4_for_target(target_ip: &str) -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect(format!("{target_ip}:80")).ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}
