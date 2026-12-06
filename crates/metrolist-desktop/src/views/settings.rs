use iced::widget::{
    Column, Row, Space, button, column, container, image, mouse_area, row, scrollable, slider,
    text, text_input, toggler,
};
use iced::{Alignment, Element, Length};
use metrolist_core::ContentFilterConfig;
use metrolist_settings::keys::{
    APPLE_MUSIC_ARTIST_IMAGES, AUDIO_OUTPUT_DEVICE, AUTO_BACKUP_ENABLED, AUTO_BACKUP_FREQUENCY,
    AUTO_INSTALL_UPDATES, BLOCK_AI_SLOP_ARTISTS, CACHE_WHOLE_SONG_WHILE_PLAYING, CAST_ENABLED,
    DESKTOP_RENDER_BACKEND, DEVICE_CONNECT_EXPERIMENTAL_ENABLED, DEVTOOLS_PLAYBACK_CLIENT,
    GLOBAL_HOTKEYS_ENABLED, GLOBAL_LYRICS_OFFSET_MS, HIDE_RECENT_SEARCHES, HIDE_SHORT_SONGS,
    KEEP_PAUSED_ON_SONG_CHANGE, LISTEN_BRAINZ_API_URL, LISTEN_TOGETHER_ENABLED,
    LYRICS_ACTIVE_BY_REAL_TIMING, LYRICS_OPEN_ROUTER_OAUTH, LYRICS_OVERLAY_CLICK_THROUGH,
    LYRICS_OVERLAY_FONT_SCALE, LYRICS_OVERLAY_OPACITY, LYRICS_PROGRESSIVE_BLUR,
    LYRICS_SHOW_ORIGINAL_LYRICS, LYRICS_YOUTUBE_CAPTIONS_ENABLED, MINIMUM_SONG_DURATION_SECONDS,
    MUSIC_VIDEO_PLAYBACK_ENABLED, PAUSE_ON_MUTE, PREFER_WORD_SYNCED_LYRICS, REDUCE_MOTION,
    REPLAYGAIN_LOCAL_SCAN_ENABLED, RESUME_ON_BLUETOOTH_CONNECT, SEEK_DURATION_SECONDS,
    SENTRY_ENABLED, SHOW_LYRICS_ON_PLAYER, SHOW_PLAYER_CAST_BUTTON, SHOW_PLAYER_VIDEO_BUTTON,
    SHOW_SPECTRUM_VISUALIZER, SLIDER_TRACK_THICKNESS_DP, SPONSOR_BLOCK_ENABLED, USE_LEGACY_SHUFFLE,
    WATCH_LOCAL_AUDIO_FOLDERS,
};
use metrolist_settings::{
    AppLayout, AutoBackupFrequency, BlockedArtist, BlockedSong, DensityScale, LoudnessLevel,
    MiniPlayerType, MusicVideoQuality, PlayerBackgroundStyle, PlayerType, SliderStyle, ThemeMode,
    ThemePaletteStyle, navigation_id,
};
use metrolist_win::webview::WebLoginTarget;

use crate::icons::{Icon, render_icon};
use crate::state::{DesktopAppState, Message, ModalOverlay, SettingsPageId};
use crate::theme::{
    MetroColors, danger_btn, dialog_card_style, filled_btn, ghost_btn, nav_item_btn, outlined_btn,
    outlined_card_style, search_input_style, surface_container_style, thin_scrollable_style,
    tonal_btn,
};
use crate::widgets::{cover_art_widget, format_bytes};

pub fn view_settings_overlay<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    page: SettingsPageId,
) -> Element<'a, Message> {
    let query = state.settings_search.trim().to_ascii_lowercase();

    let mut nav_col = Column::new().spacing(4);
    for &p in SettingsPageId::ALL_VISIBLE {
        let title = p.title();
        if !query.is_empty() && !title.to_ascii_lowercase().contains(&query) {
            continue;
        }
        let active = p == page;
        let icon_opt = match p {
            SettingsPageId::Appearance | SettingsPageId::AppearanceNavigation => {
                Some(Icon::Palette)
            }
            SettingsPageId::Privacy | SettingsPageId::BlockedContent => Some(Icon::Shield),
            SettingsPageId::About => Some(Icon::Info),
            _ => None,
        };
        let row_content: Element<'a, Message> = if let Some(ic) = icon_opt {
            row![
                render_icon(
                    ic,
                    16.0,
                    if active {
                        c.on_secondary_container
                    } else {
                        c.on_surface_variant
                    }
                ),
                text(title).size(13),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        } else {
            text(title).size(13).into()
        };
        nav_col = nav_col.push(
            button(row_content)
                .padding([8, 12])
                .width(Length::Fill)
                .style(nav_item_btn(c.clone(), active))
                .on_press(Message::OpenModal(ModalOverlay::Settings(p))),
        );
    }

    let left_rail = container(
        column![
            row![
                render_icon(Icon::Settings, 20.0, c.primary),
                text("Settings").size(18).color(c.on_surface),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text_input("Filter settings...", &state.settings_search)
                .on_input(Message::SettingsSearchChanged)
                .style(search_input_style(c.clone()))
                .padding([7, 12]),
            scrollable(nav_col)
                .height(Length::Fill)
                .style(thin_scrollable_style(c.clone())),
        ]
        .spacing(12)
        .padding(14),
    )
    .width(Length::Fixed(230.0))
    .height(Length::Fill)
    .style(surface_container_style(c.surface_container, 16.0));

    let page_body = match page {
        SettingsPageId::Appearance => view_appearance(state, c),
        SettingsPageId::AppearanceNavigation => view_appearance_navigation(state, c),
        SettingsPageId::Player => view_player(state, c),
        SettingsPageId::PlayerQueue => view_player_queue(state, c),
        SettingsPageId::Content => view_content(state, c),
        SettingsPageId::ContentHome => view_content_home(state, c),
        SettingsPageId::BlockedContent => view_blocked_content(state, c),
        SettingsPageId::Lyrics => view_lyrics(state, c),
        SettingsPageId::LyricsAiTranslation => view_lyrics_ai(state, c),
        SettingsPageId::LyricsRomanization => view_lyrics_romanization(state, c),
        SettingsPageId::Privacy => view_privacy(state, c),
        SettingsPageId::Storage => view_storage(state, c),
        SettingsPageId::BackupRestore => view_backup_restore(state, c),
        SettingsPageId::PlaylistImport => view_playlist_import(state, c),
        SettingsPageId::Integrations => view_integrations(state, c),
        SettingsPageId::Updates => view_updates(state, c),
        SettingsPageId::Devtools => view_devtools(state, c),
        SettingsPageId::About => view_about(state, c),
    };

    let right_header = row![
        text(page.title()).size(20).color(c.on_surface),
        Space::new().width(Length::Fill),
        button(render_icon(Icon::Close, 18.0, c.on_surface_variant))
            .padding(6)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::CloseModal),
    ]
    .align_y(Alignment::Center);

    let right_pane = container(
        column![
            right_header,
            scrollable(page_body)
                .height(Length::Fill)
                .style(thin_scrollable_style(c.clone())),
        ]
        .spacing(14)
        .padding([18, 22]),
    )
    .width(Length::Fill)
    .height(Length::Fill);

    let mc = c.clone();
    let card = container(row![left_rail, right_pane].spacing(6).padding(8))
        .width(Length::Fixed(940.0))
        .height(Length::Fixed(640.0))
        .style(move |_| dialog_card_style(&mc));

    mouse_area(card).on_press(Message::Noop).into()
}

fn section_card<'a>(
    c: &MetroColors,
    title: &'a str,
    content: Element<'a, Message>,
) -> Element<'a, Message> {
    container(
        column![text(title).size(14).color(c.primary), content,]
            .spacing(10)
            .padding(14),
    )
    .width(Length::Fill)
    .style(outlined_card_style(
        c.surface_container_low,
        c.outline_variant,
        14.0,
    ))
    .into()
}

fn bool_row<'a>(
    c: &MetroColors,
    label: &'a str,
    subtitle: &'a str,
    value: bool,
    msg: Message,
) -> Element<'a, Message> {
    row![
        column![
            text(label).size(13).color(c.on_surface),
            text(subtitle).size(11).color(c.on_surface_variant),
        ]
        .spacing(2)
        .width(Length::Fill),
        toggler(value).on_toggle(move |_| msg.clone()),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}

fn chip_row<'a, T: Copy + PartialEq + 'static>(
    c: &MetroColors,
    options: &[(&'a str, T)],
    current: T,
    to_msg: impl Fn(T) -> Message,
) -> Element<'a, Message> {
    let mut r = Row::new().spacing(8);
    for (label, val) in options {
        let active = *val == current;
        r = r.push(
            button(text(*label).size(12))
                .padding([6, 12])
                .style(tonal_btn(c.clone(), active, 14.0))
                .on_press(to_msg(*val)),
        );
    }
    r.wrap().into()
}

fn view_appearance<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let theme_mode = s.theme_mode();
    let palette_style = s.theme_palette_style();
    let player_type = s.player_type();
    let mini_type = s.mini_player_type();
    let bg_style = s.player_background_style();
    let slider_style =
        SliderStyle::from_ordinal(s.get_i32("sliderStyle", 0)).unwrap_or(SliderStyle::DEFAULT);
    let thickness = s.get_f32(SLIDER_TRACK_THICKNESS_DP, 4.0);
    let density = s.density_scale_factor();

    let mut density_row = Row::new().spacing(6);
    for ds in DensityScale::ALL {
        let v = ds.value();
        let active = (density - v).abs() < 0.01;
        density_row = density_row.push(
            button(text(format!("{v:.2}x")).size(11))
                .padding([5, 10])
                .style(tonal_btn(c.clone(), active, 12.0))
                .on_press(Message::SetDensityScale(v)),
        );
    }
    let density_row = density_row.wrap();

    column![
        section_card(
            c,
            "Theme Mode",
            column![
                chip_row(
                    c,
                    &[
                        (
                            if cfg!(target_os = "windows") {
                                "Auto (Windows)"
                            } else {
                                "Auto (System)"
                            },
                            ThemeMode::AUTO,
                        ),
                        ("Light", ThemeMode::LIGHT),
                        ("Dark", ThemeMode::DARK),
                        ("Pure Black", ThemeMode::PURE_BLACK),
                    ],
                    theme_mode,
                    Message::SetThemeMode,
                ),
                bool_row(
                    c,
                    "Auto Pure Black in Dark Mode",
                    "Use true #000000 surface when dark theme is active",
                    s.auto_pure_black(),
                    Message::SetPureBlack(!s.auto_pure_black()),
                ),
            ]
            .spacing(12)
            .into(),
        ),
        section_card(
            c,
            "Dynamic Color & Material You",
            column![
                bool_row(
                    c,
                    "Dynamic Album Artwork Theme",
                    "Extract Material You palette from currently playing artwork",
                    s.dynamic_theme(),
                    Message::SetDynamicTheme(!s.dynamic_theme()),
                ),
                bool_row(
                    c,
                    if cfg!(target_os = "windows") {
                        "Follow Windows Accent Color"
                    } else {
                        "Follow System Accent Color"
                    },
                    if cfg!(target_os = "macos") {
                        "Sync app seed color with macOS accent colorization"
                    } else if cfg!(target_os = "linux") {
                        "Sync app seed color with desktop environment accent colorization"
                    } else {
                        "Sync app seed color with Windows DWM accent colorization"
                    },
                    s.material_you_enabled(),
                    Message::SetMaterialYou(!s.material_you_enabled()),
                ),
                bool_row(
                    c,
                    "External Matugen Palette Watcher",
                    "Live-reload Material colors from colors.json or colors-dark.json",
                    s.matugen_theme(),
                    Message::SetMatugenTheme(!s.matugen_theme()),
                ),
                text("Palette Variant").size(12).color(c.on_surface_variant),
                chip_row(
                    c,
                    &[
                        ("Tonal Spot", ThemePaletteStyle::TONAL_SPOT),
                        ("Vibrant", ThemePaletteStyle::VIBRANT),
                        ("Expressive", ThemePaletteStyle::EXPRESSIVE),
                        ("Rainbow", ThemePaletteStyle::RAINBOW),
                        ("Fruit Salad", ThemePaletteStyle::FRUIT_SALAD),
                        ("Monochrome", ThemePaletteStyle::MONOCHROME),
                        ("Neutral", ThemePaletteStyle::NEUTRAL),
                        ("Content", ThemePaletteStyle::CONTENT),
                    ],
                    palette_style,
                    Message::SetThemeStyle,
                ),
                row![
                    text("Custom Seed Hex")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(130.0)),
                    text_input("#D0BCFF", &state.custom_seed_input)
                        .on_input(Message::SetCustomSeedHex)
                        .style(search_input_style(c.clone()))
                        .padding([6, 10])
                        .width(Length::Fixed(140.0)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(12)
            .into(),
        ),
        section_card(
            c,
            "Player & Slider Style",
            column![
                text("Fullscreen Player Style")
                    .size(12)
                    .color(c.on_surface_variant),
                chip_row(
                    c,
                    &[
                        ("Modern", PlayerType::MODERN),
                        ("Vintage", PlayerType::VINTAGE),
                        ("Classic", PlayerType::CLASSIC),
                    ],
                    player_type,
                    Message::SetPlayerType,
                ),
                text("Miniplayer Style")
                    .size(12)
                    .color(c.on_surface_variant),
                chip_row(
                    c,
                    &[
                        ("Modern", MiniPlayerType::MODERN),
                        ("Vintage", MiniPlayerType::VINTAGE),
                        ("Expressive", MiniPlayerType::EXPRESSIVE),
                    ],
                    mini_type,
                    Message::SetMiniPlayerType,
                ),
                text("Fullscreen Background")
                    .size(12)
                    .color(c.on_surface_variant),
                chip_row(
                    c,
                    &[
                        ("Blurred Artwork", PlayerBackgroundStyle::BLURRED_ARTWORK),
                        ("Solid", PlayerBackgroundStyle::SOLID),
                        ("Gradient", PlayerBackgroundStyle::GRADIENT),
                        (
                            "Animated Gradient",
                            PlayerBackgroundStyle::ANIMATED_GRADIENT
                        ),
                        ("Liquid Shader", PlayerBackgroundStyle::LIQUID),
                    ],
                    bg_style,
                    Message::SetPlayerBgStyle,
                ),
                text("Seek Slider Style")
                    .size(12)
                    .color(c.on_surface_variant),
                chip_row(
                    c,
                    &[
                        ("Default", SliderStyle::DEFAULT),
                        ("Wavy", SliderStyle::WAVY),
                        ("Squiggly", SliderStyle::SQUIGGLY),
                        ("Linear", SliderStyle::LINEAR),
                        ("Linear Wavy", SliderStyle::LINEAR_WAVY),
                        ("Slim", SliderStyle::SLIM),
                    ],
                    slider_style,
                    Message::SetSliderStyle,
                ),
                row![
                    text("Track Thickness")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(120.0)),
                    slider(2.0f32..=10.0f32, thickness, Message::SetSliderThickness)
                        .step(0.5f32)
                        .width(Length::Fill),
                    text(format!("{thickness:.1} px"))
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                text("UI Density Scale")
                    .size(12)
                    .color(c.on_surface_variant),
                density_row,
                bool_row(
                    c,
                    "Reduce Motion",
                    "Snap tab transitions and card hover fades immediately",
                    s.get_bool(REDUCE_MOTION, false),
                    Message::SetBoolSetting(REDUCE_MOTION, !s.get_bool(REDUCE_MOTION, false)),
                ),
                {
                    let cur_backend = s.get_string(DESKTOP_RENDER_BACKEND, "tiny-skia");
                    let is_gpu = cur_backend.eq_ignore_ascii_case("wgpu");
                    bool_row(
                        c,
                        "Hardware GPU Shaders (High RAM Mode, restart to apply)",
                        "Off (recommended): ~58 MB RAM CPU renderer; On: DirectX/wgpu liquid shaders (~170 MB RAM)",
                        is_gpu,
                        Message::SetStringSetting(
                            DESKTOP_RENDER_BACKEND,
                            if is_gpu { "tiny-skia".into() } else { "wgpu".into() },
                        ),
                    )
                },
            ]
            .spacing(10)
            .into(),
        ),
    ]
    .spacing(14)
    .into()
}

fn view_appearance_navigation<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let layout = s.app_layout();
    let nav_items = s.sidebar_nav_items();
    let nav_len = nav_items.len();
    let mut nav_col = Column::new().spacing(6);
    for (idx, item) in nav_items.into_iter().enumerate() {
        let label = match item.id.as_str() {
            navigation_id::HOME => "Home".to_string(),
            navigation_id::LIBRARY => "Library".to_string(),
            navigation_id::HISTORY => "History".to_string(),
            navigation_id::STATISTICS => "Statistics".to_string(),
            navigation_id::LISTEN_TOGETHER => "Listen Together".to_string(),
            _ => item.id.clone(),
        };
        let id = item.id;
        nav_col = nav_col.push(
            container(
                row![
                    text(label).size(13).color(c.on_surface).width(Length::Fill),
                    button(text("Up").size(11))
                        .padding([4, 8])
                        .style(ghost_btn(c.clone(), 8.0))
                        .on_press_maybe((idx > 0).then_some(Message::MoveSidebarNavItem(idx, -1))),
                    button(text("Down").size(11))
                        .padding([4, 8])
                        .style(ghost_btn(c.clone(), 8.0))
                        .on_press_maybe(
                            (idx + 1 < nav_len).then_some(Message::MoveSidebarNavItem(idx, 1))
                        ),
                    toggler(item.visible)
                        .on_toggle(move |_| Message::ToggleSidebarNavItem(id.clone())),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .padding([6, 10]),
            )
            .style(surface_container_style(c.surface_container, 10.0)),
        );
    }

    column![
        section_card(
            c,
            "Desktop Layout Density",
            chip_row(
                c,
                &[
                    ("Express", AppLayout::EXPRESS),
                    ("Comfortable", AppLayout::COMFORTABLE),
                    ("Focused (Rail)", AppLayout::FOCUSED),
                    ("Dynamic", AppLayout::DYNAMIC),
                ],
                layout,
                Message::SetAppLayout,
            ),
        ),
        section_card(c, "Sidebar Navigation Order & Visibility", nav_col.into()),
        section_card(
            c,
            if cfg!(target_os = "macos") {
                "macOS Desktop Chrome & Menu Bar"
            } else if cfg!(target_os = "linux") {
                "Linux Desktop Chrome & Tray"
            } else {
                "Windows Desktop Chrome & Tray"
            },
            column![
                bool_row(
                    c,
                    "Use System Window Title Bar",
                    "Takes effect on next launch; switches between custom M3 titlebar and native frame",
                    s.enable_system_window_frame(),
                    Message::SetBoolSetting("enableSystemWindowFrame", !s.enable_system_window_frame()),
                ),
                bool_row(
                    c,
                    "Minimize to System Tray on Close",
                    "Keep playback running in notification area when closing the main window",
                    s.minimize_to_tray_on_close(),
                    Message::SetBoolSetting("minimizeToTrayOnClose", !s.minimize_to_tray_on_close()),
                ),
                bool_row(
                    c,
                    "Tray Left-Click Toggles Play/Pause",
                    "Click tray icon to toggle playback or double-click to restore window",
                    s.desktop_tray_toggle_on_click(),
                    Message::SetBoolSetting(
                        "desktopTrayToggleOnClick",
                        !s.desktop_tray_toggle_on_click(),
                    ),
                ),
            ]
            .spacing(10)
            .into(),
        ),
    ]
    .spacing(14)
    .into()
}

fn view_player<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let aq = s.get_i32("audioQuality", 0);
    let mv_q = MusicVideoQuality::from_ordinal(s.get_i32("musicVideoQuality", 0))
        .unwrap_or(MusicVideoQuality::AUTO);
    let loudness = s.loudness_level();
    let crossfade_s = s.crossfade_duration();

    column![
        section_card(
            c,
            "Audio Streaming Quality & DSP",
            column![
                text("Preferred Audio Quality")
                    .size(12)
                    .color(c.on_surface_variant),
                chip_row(
                    c,
                    &[
                        ("Auto (Best)", 0i32),
                        ("Low (Data Saver)", 1),
                        ("High (Maximum)", 2),
                    ],
                    aq,
                    Message::SetAudioQuality,
                ),
                bool_row(
                    c,
                    "Audio Normalization (ReplayGain / LUFS)",
                    "Balance playback loudness across tracks",
                    s.audio_normalization(),
                    Message::SetBoolSetting("audioNormalization", !s.audio_normalization()),
                ),
                chip_row(
                    c,
                    &[
                        ("Quiet (-19 LUFS)", LoudnessLevel::QUIET),
                        ("Balanced (-14 LUFS)", LoudnessLevel::BALANCED),
                        ("Loud (-11 LUFS)", LoudnessLevel::LOUD),
                        ("Aggressive (-7 LUFS)", LoudnessLevel::AGGRESSIVE),
                    ],
                    loudness,
                    |lvl| Message::SetI32Setting("loudnessLevel", lvl.ordinal()),
                ),
                row![
                    button(text("Open 10-Band Equalizer & AutoEq").size(12))
                        .padding([8, 14])
                        .style(tonal_btn(c.clone(), false, 14.0))
                        .on_press(Message::OpenModal(ModalOverlay::Equalizer)),
                    button(text("Tempo & Pitch").size(12))
                        .padding([8, 14])
                        .style(tonal_btn(c.clone(), false, 14.0))
                        .on_press(Message::OpenModal(ModalOverlay::TempoPitch)),
                ]
                .spacing(8),
                bool_row(
                    c,
                    "Show Real-Time Audio Spectrum Visualizer",
                    "Display 18-band FFT meter in player, bottom bar, and miniplayer while active",
                    s.get_bool(SHOW_SPECTRUM_VISUALIZER, true),
                    Message::SetBoolSetting(
                        SHOW_SPECTRUM_VISUALIZER,
                        !s.get_bool(SHOW_SPECTRUM_VISUALIZER, true),
                    ),
                ),
            ]
            .spacing(10)
            .into(),
        ),
        {
            let selected = state.selected_audio_device.as_deref().unwrap_or("");
            let mut dev_row = Row::new().spacing(8);
            dev_row = dev_row.push(
                button(text("System Default (WASAPI)").size(12))
                    .padding([6, 12])
                    .style(tonal_btn(c.clone(), selected.is_empty(), 14.0))
                    .on_press(Message::SelectAudioOutputDevice(None)),
            );
            for dev in &state.audio_output_devices {
                let is_sel = selected == dev.name;
                let suffix = if dev.is_default { " [Default]" } else { "" };
                let label = format!("{}{suffix}", dev.name);
                dev_row = dev_row.push(
                    button(text(label).size(12))
                        .padding([6, 12])
                        .style(tonal_btn(c.clone(), is_sel, 14.0))
                        .on_press(Message::SelectAudioOutputDevice(Some(dev.name.clone()))),
                );
            }
            let _ = s.get_string(AUDIO_OUTPUT_DEVICE, "");
            section_card(
                c,
                "Audio Output Device & Global Hotkeys",
                column![
                    row![
                        text("Selected Output:")
                            .size(12)
                            .color(c.on_surface_variant)
                            .width(Length::Fill),
                        button(text("Refresh Devices").size(12))
                            .padding([6, 12])
                            .style(outlined_btn(c.clone(), false, 12.0))
                            .on_press(Message::RefreshAudioDevices),
                    ]
                    .align_y(Alignment::Center),
                    dev_row.wrap(),
                    bool_row(
                        c,
                        "Enable Global Windows Hotkeys",
                        "Control playback from any application or game",
                        s.get_bool(GLOBAL_HOTKEYS_ENABLED, true),
                        Message::SetBoolSetting(
                            GLOBAL_HOTKEYS_ENABLED,
                            !s.get_bool(GLOBAL_HOTKEYS_ENABLED, true),
                        ),
                    ),
                    button(
                        row![
                            render_icon(Icon::Keyboard, 15.0, c.on_secondary_container),
                            text("Customize Global Hotkeys & Shortcuts").size(12),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 14])
                    .style(tonal_btn(c.clone(), false, 14.0))
                    .on_press(Message::OpenModal(ModalOverlay::ShortcutsHelp)),
                ]
                .spacing(10)
                .into(),
            )
        },
        section_card(
            c,
            "Crossfade, Silence Skip & SponsorBlock",
            column![
                bool_row(
                    c,
                    "Enable Crossfade",
                    "Smoothly blend end of track into next track",
                    s.crossfade_enabled(),
                    Message::SetBoolSetting("crossfadeEnabled", !s.crossfade_enabled()),
                ),
                row![
                    text("Crossfade Duration")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(130.0)),
                    slider(1.0f32..=15.0f32, crossfade_s, |v| {
                        Message::SetF32Setting("crossfadeDuration", v)
                    })
                    .step(0.5f32)
                    .width(Length::Fill),
                    text(format!("{crossfade_s:.1} s"))
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                bool_row(
                    c,
                    "Preserve Gapless on Same Album",
                    "Skip crossfade between consecutive tracks of the same album",
                    s.crossfade_gapless(),
                    Message::SetBoolSetting("crossfadeGapless", !s.crossfade_gapless()),
                ),
                bool_row(
                    c,
                    "Skip Silence",
                    "Detect and skip silent intros, outros, and dead air",
                    s.skip_silence(),
                    Message::SetBoolSetting("skipSilence", !s.skip_silence()),
                ),
                bool_row(
                    c,
                    "Instant Silence Skip",
                    "Trim silent runs strictly above threshold",
                    s.skip_silence_instant(),
                    Message::SetBoolSetting("skipSilenceInstant", !s.skip_silence_instant()),
                ),
                bool_row(
                    c,
                    "SponsorBlock Auto-Skip",
                    "Automatically skip non-music segments on YouTube videos",
                    s.sponsor_block_enabled(),
                    Message::SetBoolSetting(SPONSOR_BLOCK_ENABLED, !s.sponsor_block_enabled()),
                ),
            ]
            .spacing(10)
            .into(),
        ),
        section_card(
            c,
            "Music Video & Player Toolbar",
            column![
                bool_row(
                    c,
                    "Enable Music Video Playback (FFmpeg)",
                    "Display synced video feed in Fullscreen / Miniplayer when available",
                    s.get_bool(MUSIC_VIDEO_PLAYBACK_ENABLED, false),
                    Message::SetMusicVideoEnabled(!s.get_bool(MUSIC_VIDEO_PLAYBACK_ENABLED, false)),
                ),
                text("Preferred Video Resolution")
                    .size(12)
                    .color(c.on_surface_variant),
                chip_row(
                    c,
                    &[
                        ("Auto", MusicVideoQuality::AUTO),
                        ("2160p", MusicVideoQuality::P2160),
                        ("1440p", MusicVideoQuality::P1440),
                        ("1080p", MusicVideoQuality::P1080),
                        ("720p", MusicVideoQuality::P720),
                        ("480p", MusicVideoQuality::P480),
                    ],
                    mv_q,
                    Message::SetMusicVideoQuality,
                ),
                bool_row(
                    c,
                    "Show Cast Button in Player Bar",
                    "Quick access to Google Cast, DLNA, and FCast receivers",
                    s.get_bool(SHOW_PLAYER_CAST_BUTTON, true),
                    Message::SetBoolSetting(
                        SHOW_PLAYER_CAST_BUTTON,
                        !s.get_bool(SHOW_PLAYER_CAST_BUTTON, true),
                    ),
                ),
                bool_row(
                    c,
                    "Show Video Mode Toggle Button",
                    "Allow toggling audio/video mode from fullscreen player",
                    s.get_bool(SHOW_PLAYER_VIDEO_BUTTON, true),
                    Message::SetBoolSetting(
                        SHOW_PLAYER_VIDEO_BUTTON,
                        !s.get_bool(SHOW_PLAYER_VIDEO_BUTTON, true),
                    ),
                ),
            ]
            .spacing(10)
            .into(),
        ),
    ]
    .spacing(14)
    .into()
}

fn view_player_queue<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let seek_s = s.get_i32(SEEK_DURATION_SECONDS, 10);
    column![section_card(
        c,
        "Queue Behavior & Controls",
        column![
            bool_row(
                c,
                "Preload Next Track in Queue",
                "Resolve stream URL of upcoming song before current track finishes",
                s.get_bool("preloadNextTrack", true),
                Message::SetBoolSetting("preloadNextTrack", !s.get_bool("preloadNextTrack", true)),
            ),
            bool_row(
                c,
                "Keep Paused on Song Change",
                "Do not auto-resume playback when skipping tracks while paused",
                s.keep_paused_on_song_change(),
                Message::SetBoolSetting(
                    KEEP_PAUSED_ON_SONG_CHANGE,
                    !s.keep_paused_on_song_change(),
                ),
            ),
            bool_row(
                c,
                "Legacy Shuffle Mode",
                "Keep original queue order intact when toggling shuffle off",
                s.use_legacy_shuffle(),
                Message::SetBoolSetting(USE_LEGACY_SHUFFLE, !s.use_legacy_shuffle()),
            ),
            bool_row(
                c,
                "Pause Playback on Mute",
                "Automatically pause audio when volume hits zero or muted",
                s.get_bool(PAUSE_ON_MUTE, false),
                Message::SetBoolSetting(PAUSE_ON_MUTE, !s.get_bool(PAUSE_ON_MUTE, false)),
            ),
            bool_row(
                c,
                "Resume on Audio Device Connect",
                "Automatically resume when headphones or Bluetooth speakers reconnect",
                s.get_bool(RESUME_ON_BLUETOOTH_CONNECT, false),
                Message::SetBoolSetting(
                    RESUME_ON_BLUETOOTH_CONNECT,
                    !s.get_bool(RESUME_ON_BLUETOOTH_CONNECT, false),
                ),
            ),
            row![
                text("Keyboard Seek Step")
                    .size(12)
                    .color(c.on_surface)
                    .width(Length::Fixed(140.0)),
                slider(5..=30, seek_s, |v| Message::SetI32Setting(
                    SEEK_DURATION_SECONDS,
                    v
                ))
                .step(5)
                .width(Length::Fill),
                text(format!("{seek_s} s"))
                    .size(12)
                    .color(c.on_surface_variant),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .into(),
    ),]
    .spacing(14)
    .into()
}

fn view_content<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let app_lang = s.app_language();
    let content_lang = s.content_language();
    let content_country = s.content_country();
    let min_dur = s.get_i32(MINIMUM_SONG_DURATION_SECONDS, 30);

    let mut lang_row = Row::new().spacing(6);
    for (code, label) in [
        ("SYSTEM", "System"),
        ("en", "English"),
        ("es", "Espanol"),
        ("fr", "Francais"),
        ("de", "Deutsch"),
        ("ja", "Japanese"),
        ("ko", "Korean"),
        ("zh-CN", "Chinese"),
    ] {
        let active = app_lang == code;
        lang_row = lang_row.push(
            button(text(label).size(12))
                .padding([5, 11])
                .style(tonal_btn(c.clone(), active, 14.0))
                .on_press(Message::SetAppLanguage(code.into())),
        );
    }
    let lang_row = lang_row.wrap();

    column![
        section_card(
            c,
            "Locale & Region",
            column![
                text("Interface Language")
                    .size(12)
                    .color(c.on_surface_variant),
                lang_row,
                row![
                    text("YouTube Content Language")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(165.0)),
                    text_input("SYSTEM or ISO code (e.g. en, ja)", &content_lang)
                        .on_input(Message::SetContentLanguage)
                        .style(search_input_style(c.clone()))
                        .padding([6, 10])
                        .width(Length::Fixed(160.0)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                row![
                    text("YouTube Content Country")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(165.0)),
                    text_input("SYSTEM or ISO country (e.g. US, JP)", &content_country)
                        .on_input(Message::SetContentCountry)
                        .style(search_input_style(c.clone()))
                        .padding([6, 10])
                        .width(Length::Fixed(160.0)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(10)
            .into(),
        ),
        section_card(
            c,
            "Content Filters & Enrichment",
            column![
                bool_row(
                    c,
                    "Hide Explicit Tracks",
                    "Filter songs marked explicit from Home, Explore, Search, and Radio",
                    s.get_bool("hideExplicit", false),
                    Message::SetBoolSetting("hideExplicit", !s.get_bool("hideExplicit", false)),
                ),
                bool_row(
                    c,
                    "Explicit Only Mode",
                    "Prefer explicit versions over clean edits when available",
                    s.get_bool("explicitOnly", false),
                    Message::SetBoolSetting("explicitOnly", !s.get_bool("explicitOnly", false)),
                ),
                bool_row(
                    c,
                    "Hide Video Songs",
                    "Exclude non-album YouTube video uploads from playlists and Home",
                    s.get_bool("hideVideoSongs", false),
                    Message::SetBoolSetting("hideVideoSongs", !s.get_bool("hideVideoSongs", false)),
                ),
                bool_row(
                    c,
                    "Hide YouTube Shorts",
                    "Filter out #shorts entries and 'Heard in Shorts' shelves",
                    s.get_bool("hideYouTubeShorts", false),
                    Message::SetBoolSetting(
                        "hideYouTubeShorts",
                        !s.get_bool("hideYouTubeShorts", false),
                    ),
                ),
                bool_row(
                    c,
                    "Hide Podcasts",
                    "Exclude podcast shows and episodes from feeds",
                    s.get_bool("hidePodcasts", false),
                    Message::SetBoolSetting("hidePodcasts", !s.get_bool("hidePodcasts", false)),
                ),
                bool_row(
                    c,
                    "Hide Short Local Audio Files",
                    "Skip short notification/sound clips when scanning folders",
                    s.get_bool(HIDE_SHORT_SONGS, false),
                    Message::SetBoolSetting(HIDE_SHORT_SONGS, !s.get_bool(HIDE_SHORT_SONGS, false)),
                ),
                row![
                    text("Minimum Audio Length")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(150.0)),
                    slider(5..=120, min_dur, |v| {
                        Message::SetI32Setting(MINIMUM_SONG_DURATION_SECONDS, v)
                    })
                    .step(5)
                    .width(Length::Fill),
                    text(format!("{min_dur} s"))
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                bool_row(
                    c,
                    "Block Known AI-Slop Artists",
                    "Automatically filter known spam / synthetic AI music uploaders",
                    s.get_bool(BLOCK_AI_SLOP_ARTISTS, false),
                    Message::SetBoolSetting(
                        BLOCK_AI_SLOP_ARTISTS,
                        !s.get_bool(BLOCK_AI_SLOP_ARTISTS, false),
                    ),
                ),
                bool_row(
                    c,
                    "Enrich Artist Covers with Apple Music",
                    "Fetch high-resolution artist editorial artwork when available",
                    s.get_bool(APPLE_MUSIC_ARTIST_IMAGES, true),
                    Message::SetBoolSetting(
                        APPLE_MUSIC_ARTIST_IMAGES,
                        !s.get_bool(APPLE_MUSIC_ARTIST_IMAGES, true),
                    ),
                ),
            ]
            .spacing(10)
            .into(),
        ),
    ]
    .spacing(14)
    .into()
}

fn view_content_home<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let mut keys: Vec<(String, bool)> = state
        .ctrl
        .settings
        .home_section_visibility_map()
        .into_iter()
        .collect();

    if let Some(ref home) = state.home_page {
        for sec in &home.sections {
            if !keys.iter().any(|(k, _)| k == &sec.title) {
                keys.push((
                    sec.title.clone(),
                    state
                        .ctrl
                        .settings
                        .should_show_home_section(&sec.title, &sec.title),
                ));
            }
        }
    }

    let mut list = Column::new().spacing(8);
    if keys.is_empty() {
        list = list.push(
            text("Load Home shelves once to populate individual section visibility toggles.")
                .size(13)
                .color(c.on_surface_variant),
        );
    } else {
        for (key, visible) in keys {
            let k_clone = key.clone();
            list = list.push(
                container(
                    row![
                        text(key).size(13).color(c.on_surface).width(Length::Fill),
                        toggler(visible).on_toggle(move |_| {
                            Message::ToggleHomeSectionVisibility(k_clone.clone(), !visible)
                        }),
                    ]
                    .align_y(Alignment::Center)
                    .padding([6, 10]),
                )
                .style(surface_container_style(c.surface_container, 10.0)),
            );
        }
    }

    column![section_card(c, "Home Shelf Visibility", list.into())]
        .spacing(14)
        .into()
}

fn view_blocked_content<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let stored_artists: Vec<BlockedArtist> =
        serde_json::from_str(&s.get_string("blockedArtistsJson", "[]")).unwrap_or_default();
    let stored_songs: Vec<BlockedSong> =
        serde_json::from_str(&s.get_string("blockedSongsJson", "[]")).unwrap_or_default();
    let aliases = s.artist_name_aliases();
    let filter_cfg = ContentFilterConfig::from_settings(s);

    let mut artist_col = Column::new().spacing(6);
    if stored_artists.is_empty() && filter_cfg.blocked_artist_ids.is_empty() {
        artist_col = artist_col.push(
            text("No blocked artists.")
                .size(13)
                .color(c.on_surface_variant),
        );
    } else {
        for a in stored_artists {
            let id = a.id.clone();
            artist_col = artist_col.push(
                row![
                    text(format!("{} ({})", a.name, a.id))
                        .size(13)
                        .color(c.on_surface)
                        .width(Length::Fill),
                    button(text("Unblock").size(11))
                        .padding([4, 10])
                        .style(tonal_btn(c.clone(), false, 10.0))
                        .on_press(Message::UnblockArtist(id)),
                ]
                .align_y(Alignment::Center),
            );
        }
    }

    let mut song_col = Column::new().spacing(6);
    if stored_songs.is_empty() && filter_cfg.blocked_song_ids.is_empty() {
        song_col = song_col.push(
            text("No blocked songs.")
                .size(13)
                .color(c.on_surface_variant),
        );
    } else {
        for bs in stored_songs {
            let sid = bs.id.clone();
            song_col = song_col.push(
                row![
                    text(format!("{} ({})", bs.title, bs.id))
                        .size(13)
                        .color(c.on_surface)
                        .width(Length::Fill),
                    button(text("Unblock").size(11))
                        .padding([4, 10])
                        .style(tonal_btn(c.clone(), false, 10.0))
                        .on_press(Message::UnblockSong(sid)),
                ]
                .align_y(Alignment::Center),
            );
        }
        for raw_id in filter_cfg.blocked_song_ids {
            let sid = raw_id.clone();
            song_col = song_col.push(
                row![
                    text(raw_id)
                        .size(12)
                        .color(c.on_surface_variant)
                        .width(Length::Fill),
                    button(text("Unblock").size(11))
                        .padding([4, 10])
                        .style(tonal_btn(c.clone(), false, 10.0))
                        .on_press(Message::UnblockSong(sid)),
                ]
                .align_y(Alignment::Center),
            );
        }
    }

    let mut alias_col = Column::new().spacing(8);
    alias_col = alias_col.push(
        row![
            text_input("Original artist name", &state.alias_key_input)
                .on_input(Message::AddArtistAliasKey)
                .style(search_input_style(c.clone()))
                .padding([6, 10])
                .width(Length::FillPortion(1)),
            text_input("Display alias", &state.alias_val_input)
                .on_input(Message::AddArtistAliasVal)
                .style(search_input_style(c.clone()))
                .padding([6, 10])
                .width(Length::FillPortion(1)),
            button(text("Save Alias").size(12))
                .padding([7, 12])
                .style(filled_btn(c.clone(), 12.0))
                .on_press(Message::SaveArtistAlias),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );
    for (orig, alias) in aliases {
        let key_del = orig.clone();
        alias_col = alias_col.push(
            row![
                text(format!("{orig} -> {alias}"))
                    .size(13)
                    .color(c.on_surface)
                    .width(Length::Fill),
                button(text("Remove").size(11))
                    .padding([4, 10])
                    .style(danger_btn(c.clone(), 10.0))
                    .on_press(Message::RemoveArtistAlias(key_del)),
            ]
            .align_y(Alignment::Center),
        );
    }

    let mut blocks = vec![
        section_card(c, "Blocked Artists", artist_col.into()),
        section_card(c, "Blocked Songs", song_col.into()),
        section_card(c, "Artist Display Aliases", alias_col.into()),
    ];
    if let Some(song) = state.current_song()
        && let Some(first_ar) = song.artists.first()
    {
        let ar_id = first_ar.id.clone().unwrap_or_default();
        let ar_name = first_ar.name.clone();
        blocks.insert(
            0,
            section_card(
                c,
                "Quick Action",
                row![
                    text(format!("Current artist: {ar_name}"))
                        .size(13)
                        .color(c.on_surface)
                        .width(Length::Fill),
                    button(text("Block Artist").size(12))
                        .padding([6, 12])
                        .style(danger_btn(c.clone(), 12.0))
                        .on_press(Message::BlockArtist(ar_id, ar_name)),
                ]
                .align_y(Alignment::Center)
                .into(),
            ),
        );
    }

    Column::with_children(blocks).spacing(14).into()
}

fn view_lyrics<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let offset_ms = s.get_i32(GLOBAL_LYRICS_OFFSET_MS, 0);

    let opacity = s.get_f32(LYRICS_OVERLAY_OPACITY, 0.84).clamp(0.25, 0.98);
    let font_scale = s.get_f32(LYRICS_OVERLAY_FONT_SCALE, 1.0).clamp(0.75, 1.75);
    let click_through = s.get_bool(LYRICS_OVERLAY_CLICK_THROUGH, false);

    column![
        section_card(
            c,
            "Synced Lyrics & Timing",
            column![
                bool_row(
                    c,
                    "Show Lyrics Overlay in Player",
                    "Enable quick lyrics toggle and synced captions",
                    s.get_bool(SHOW_LYRICS_ON_PLAYER, true),
                    Message::SetBoolSetting(
                        SHOW_LYRICS_ON_PLAYER,
                        !s.get_bool(SHOW_LYRICS_ON_PLAYER, true),
                    ),
                ),
                bool_row(
                    c,
                    "Prefer Word-Synced (Karaoke) Timing",
                    "Highlight individual syllables when BetterLyrics / KuGou word data exists",
                    s.get_bool(PREFER_WORD_SYNCED_LYRICS, true),
                    Message::SetBoolSetting(
                        PREFER_WORD_SYNCED_LYRICS,
                        !s.get_bool(PREFER_WORD_SYNCED_LYRICS, true),
                    ),
                ),
                bool_row(
                    c,
                    "Follow Real Audio Timing",
                    "Sync line highlighting strictly to audio sample clock",
                    s.get_bool(LYRICS_ACTIVE_BY_REAL_TIMING, true),
                    Message::SetBoolSetting(
                        LYRICS_ACTIVE_BY_REAL_TIMING,
                        !s.get_bool(LYRICS_ACTIVE_BY_REAL_TIMING, true),
                    ),
                ),
                bool_row(
                    c,
                    "Progressive Blur on Inactive Lines",
                    "Gradually soften distant lyric lines for readability",
                    s.get_bool(LYRICS_PROGRESSIVE_BLUR, true),
                    Message::SetBoolSetting(
                        LYRICS_PROGRESSIVE_BLUR,
                        !s.get_bool(LYRICS_PROGRESSIVE_BLUR, true),
                    ),
                ),
                bool_row(
                    c,
                    "Show Original Lyrics Alongside Translation",
                    "Render original line above translated or romanized text",
                    s.get_bool(LYRICS_SHOW_ORIGINAL_LYRICS, true),
                    Message::SetBoolSetting(
                        LYRICS_SHOW_ORIGINAL_LYRICS,
                        !s.get_bool(LYRICS_SHOW_ORIGINAL_LYRICS, true),
                    ),
                ),
                bool_row(
                    c,
                    "YouTube TimedText Fallback Captions",
                    "Use YouTube subtitle tracks when dedicated lyric providers miss",
                    s.get_bool(LYRICS_YOUTUBE_CAPTIONS_ENABLED, true),
                    Message::SetBoolSetting(
                        LYRICS_YOUTUBE_CAPTIONS_ENABLED,
                        !s.get_bool(LYRICS_YOUTUBE_CAPTIONS_ENABLED, true),
                    ),
                ),
                row![
                    text("Global Lyrics Timing Offset")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(165.0)),
                    slider(-3000..=3000, offset_ms, |v| {
                        Message::SetI32Setting(GLOBAL_LYRICS_OFFSET_MS, v)
                    })
                    .step(100)
                    .width(Length::Fill),
                    text(format!("{offset_ms:+} ms"))
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(10)
            .into(),
        ),
        section_card(
            c,
            "Floating Desktop Lyrics Overlay",
            column![
                row![
                    button(
                        text(if state.lyrics_window.is_some() {
                            "Close Floating Lyrics Overlay"
                        } else {
                            "Open Floating Lyrics Overlay"
                        })
                        .size(12)
                    )
                    .padding([8, 14])
                    .style(filled_btn(c.clone(), 14.0))
                    .on_press(Message::ToggleLyricsOverlay),
                ],
                row![
                    text("Overlay Opacity")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(145.0)),
                    slider(0.25f32..=0.98f32, opacity, |v| {
                        Message::SetF32Setting(LYRICS_OVERLAY_OPACITY, v)
                    })
                    .step(0.02f32)
                    .width(Length::Fill),
                    text(format!("{:.0}%", opacity * 100.0))
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                row![
                    text("Lyrics Text Scale")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(145.0)),
                    slider(0.75f32..=1.75f32, font_scale, |v| {
                        Message::SetF32Setting(LYRICS_OVERLAY_FONT_SCALE, v)
                    })
                    .step(0.05f32)
                    .width(Length::Fill),
                    text(format!("{font_scale:.2}x"))
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                bool_row(
                    c,
                    "Click-Through Lock",
                    "Let mouse clicks pass through the floating lyrics pill to underlying apps",
                    click_through,
                    Message::SetLyricsClickThrough(!click_through),
                ),
            ]
            .spacing(10)
            .into(),
        ),
    ]
    .spacing(14)
    .into()
}

fn view_lyrics_ai<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let provider = s.get_string("lyricsAiProvider", "Google Translate");
    let target_lang = s.get_string("lyricsTranslationLanguage", "en");
    let mode = s.get_string("lyricsTranslationMode", "Literal");
    let api_key = s.get_string("lyricsAiApiKey", "");
    let openrouter_key = s.get_string(LYRICS_OPEN_ROUTER_OAUTH, "");
    let endpoint = s.get_string("lyricsAiEndpoint", "");
    let model = s.get_string("lyricsAiModel", "google/gemini-2.5-flash");

    column![section_card(
        c,
        "Translation Engine & Credentials",
        column![
            text("Provider").size(12).color(c.on_surface_variant),
            row![
                button(text("Google Translate").size(12))
                    .padding([6, 12])
                    .style(tonal_btn(c.clone(), provider == "Google Translate", 14.0))
                    .on_press(Message::SetStringSetting(
                        "lyricsAiProvider",
                        "Google Translate".into(),
                    )),
                button(text("DeepL").size(12))
                    .padding([6, 12])
                    .style(tonal_btn(c.clone(), provider == "DeepL", 14.0))
                    .on_press(Message::SetStringSetting(
                        "lyricsAiProvider",
                        "DeepL".into()
                    )),
                button(text("OpenAI / OpenRouter").size(12))
                    .padding([6, 12])
                    .style(tonal_btn(
                        c.clone(),
                        provider == "OpenAI / OpenRouter" || provider == "OpenRouter",
                        14.0,
                    ))
                    .on_press(Message::SetStringSetting(
                        "lyricsAiProvider",
                        "OpenRouter".into(),
                    )),
            ]
            .spacing(8),
            row![
                text("Target Language")
                    .size(12)
                    .color(c.on_surface)
                    .width(Length::Fixed(130.0)),
                text_input("en, es, ja...", &target_lang)
                    .on_input(|v| Message::SetStringSetting("lyricsTranslationLanguage", v))
                    .style(search_input_style(c.clone()))
                    .padding([6, 10])
                    .width(Length::Fixed(150.0)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                text("Translation Style")
                    .size(12)
                    .color(c.on_surface)
                    .width(Length::Fixed(130.0)),
                button(text("Literal").size(12))
                    .padding([5, 12])
                    .style(tonal_btn(c.clone(), mode == "Literal", 12.0))
                    .on_press(Message::SetStringSetting(
                        "lyricsTranslationMode",
                        "Literal".into(),
                    )),
                button(text("Natural").size(12))
                    .padding([5, 12])
                    .style(tonal_btn(c.clone(), mode == "Natural", 12.0))
                    .on_press(Message::SetStringSetting(
                        "lyricsTranslationMode",
                        "Natural".into(),
                    )),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            row![
                text("API Key")
                    .size(12)
                    .color(c.on_surface)
                    .width(Length::Fixed(130.0)),
                text_input(
                    if cfg!(target_os = "windows") {
                        "DeepL or LLM API key (stored in Windows DPAPI)"
                    } else {
                        "DeepL or LLM API key (stored encrypted)"
                    },
                    &api_key,
                )
                .secure(true)
                .on_input(|v| Message::SetStringSetting("lyricsAiApiKey", v))
                .style(search_input_style(c.clone()))
                .padding([6, 10]),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                text("OpenRouter Key")
                    .size(12)
                    .color(c.on_surface)
                    .width(Length::Fixed(130.0)),
                text_input("Optional OpenRouter token", &openrouter_key)
                    .secure(true)
                    .on_input(|v| Message::SetStringSetting(LYRICS_OPEN_ROUTER_OAUTH, v))
                    .style(search_input_style(c.clone()))
                    .padding([6, 10]),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                text("Endpoint URL")
                    .size(12)
                    .color(c.on_surface)
                    .width(Length::Fixed(130.0)),
                text_input("https://openrouter.ai/api/v1", &endpoint)
                    .on_input(|v| Message::SetStringSetting("lyricsAiEndpoint", v))
                    .style(search_input_style(c.clone()))
                    .padding([6, 10]),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                text("Model ID")
                    .size(12)
                    .color(c.on_surface)
                    .width(Length::Fixed(130.0)),
                text_input("google/gemini-2.5-flash", &model)
                    .on_input(|v| Message::SetStringSetting("lyricsAiModel", v))
                    .style(search_input_style(c.clone()))
                    .padding([6, 10]),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .into(),
    ),]
    .spacing(14)
    .into()
}

fn view_lyrics_romanization<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    column![section_card(
        c,
        "Script Romanization",
        column![
            bool_row(
                c,
                "Enable Offline Lyrics Romanization",
                "Generate phonetic Latin reading lines under non-Latin scripts",
                s.get_bool("lyricsRomanize", true),
                Message::SetBoolSetting("lyricsRomanize", !s.get_bool("lyricsRomanize", true)),
            ),
            bool_row(
                c,
                "Romanize Japanese (Hiragana / Katakana)",
                "Convert Kana lines into Hepburn Romaji",
                s.get_bool("romanizeJapanese", true),
                Message::SetBoolSetting("romanizeJapanese", !s.get_bool("romanizeJapanese", true),),
            ),
            bool_row(
                c,
                "Romanize Korean (Hangul)",
                "Convert Hangul syllables to Revised Romanization",
                s.get_bool("romanizeKorean", true),
                Message::SetBoolSetting("romanizeKorean", !s.get_bool("romanizeKorean", true)),
            ),
            bool_row(
                c,
                "Romanize Cyrillic",
                "Transliterate Russian / Ukrainian Cyrillic text",
                s.get_bool("romanizeCyrillic", true),
                Message::SetBoolSetting("romanizeCyrillic", !s.get_bool("romanizeCyrillic", true),),
            ),
        ]
        .spacing(10)
        .into(),
    ),]
    .spacing(14)
    .into()
}

fn view_privacy<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    column![section_card(
        c,
        "Account Privacy & History",
        column![
            bool_row(
                c,
                "Use Authenticated Account for Browse",
                "Send YouTube Music session cookies on Home and Search requests",
                s.get_bool("useLoginForBrowse", true),
                Message::SetBoolSetting(
                    "useLoginForBrowse",
                    !s.get_bool("useLoginForBrowse", true),
                ),
            ),
            bool_row(
                c,
                "Hide Recent Search History",
                "Do not record new search queries or show history suggestions",
                s.get_bool(HIDE_RECENT_SEARCHES, false),
                Message::SetBoolSetting(
                    HIDE_RECENT_SEARCHES,
                    !s.get_bool(HIDE_RECENT_SEARCHES, false),
                ),
            ),
            bool_row(
                c,
                "Crash Telemetry Reporting",
                "Allow sending anonymized diagnostics reports when enabled",
                s.get_bool(SENTRY_ENABLED, false),
                Message::SetBoolSetting(SENTRY_ENABLED, !s.get_bool(SENTRY_ENABLED, false)),
            ),
            row![
                button(text("Clear Search History").size(12))
                    .padding([8, 14])
                    .style(danger_btn(c.clone(), 14.0))
                    .on_press(Message::ClearSearchHistory),
                button(text("Clear Listen History").size(12))
                    .padding([8, 14])
                    .style(danger_btn(c.clone(), 14.0))
                    .on_press(Message::ClearLocalHistory),
            ]
            .spacing(10),
        ]
        .spacing(12)
        .into(),
    ),]
    .spacing(14)
    .into()
}

fn view_storage<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let max_song_mb = s.max_song_cache_mb();
    let max_img_mb = s.max_image_cache_mb();
    let song_cache_bytes = state.ctrl.song_cache.total_bytes().unwrap_or(0).max(0) as u64;
    let img_cache_bytes: u64 = std::fs::read_dir(state.ctrl.paths.image_cache_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok().map(|m| m.len()))
        .sum();

    column![
        section_card(
            c,
            "Audio & Artwork Cache",
            column![
                bool_row(
                    c,
                    "Enable Song Stream Caching",
                    "Store played streams locally on disk for instant replay",
                    s.song_cache_enabled(),
                    Message::SetBoolSetting("songCacheEnabled", !s.song_cache_enabled()),
                ),
                bool_row(
                    c,
                    "Cache Whole Song While Playing",
                    "Write audio segments directly to disk cache while streaming",
                    s.get_bool(CACHE_WHOLE_SONG_WHILE_PLAYING, true),
                    Message::SetBoolSetting(
                        CACHE_WHOLE_SONG_WHILE_PLAYING,
                        !s.get_bool(CACHE_WHOLE_SONG_WHILE_PLAYING, true),
                    ),
                ),
                row![
                    text("Max Song Cache Size")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(150.0)),
                    slider(128..=8192, max_song_mb, Message::SetMaxSongCacheMb)
                        .step(128)
                        .width(Length::Fill),
                    text(format!("{max_song_mb} MB"))
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                row![
                    text("Max Image Cache Size")
                        .size(12)
                        .color(c.on_surface)
                        .width(Length::Fixed(150.0)),
                    slider(64..=2048, max_img_mb, |v| {
                        Message::SetI32Setting("maxImageCacheSize", v)
                    })
                    .step(64)
                    .width(Length::Fill),
                    text(format!("{max_img_mb} MB"))
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                text(format!(
                    "Current usage: Audio {} | Artwork {} | Downloads {}",
                    format_bytes(song_cache_bytes),
                    format_bytes(img_cache_bytes),
                    state.downloaded_entries.len(),
                ))
                .size(12)
                .color(c.on_surface_variant),
                row![
                    button(text("Clear Song Cache").size(12))
                        .padding([8, 14])
                        .style(danger_btn(c.clone(), 14.0))
                        .on_press(Message::ClearSongCache),
                    button(text("Clear Image Cache").size(12))
                        .padding([8, 14])
                        .style(danger_btn(c.clone(), 14.0))
                        .on_press(Message::ClearImageCache),
                    button(text("Scan Local Audio Folder").size(12))
                        .padding([8, 14])
                        .style(tonal_btn(c.clone(), false, 14.0))
                        .on_press(Message::ScanLocalAudioFolder),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .into(),
        ),
        section_card(c, "Local Music Folder Watcher & ReplayGain", {
            let mut rows = Column::new().spacing(8);
            rows = rows.push(bool_row(
                c,
                "Watch Configured Music Folders",
                "Automatically detect newly added or changed local audio files",
                s.get_bool(WATCH_LOCAL_AUDIO_FOLDERS, true),
                Message::SetBoolSetting(
                    WATCH_LOCAL_AUDIO_FOLDERS,
                    !s.get_bool(WATCH_LOCAL_AUDIO_FOLDERS, true),
                ),
            ));
            rows = rows.push(bool_row(
                c,
                "Background ReplayGain / Loudness Scan",
                "Analyze local track tags and LUFS loudness so Audio Normalization balances volume",
                s.get_bool(REPLAYGAIN_LOCAL_SCAN_ENABLED, true),
                Message::SetBoolSetting(
                    REPLAYGAIN_LOCAL_SCAN_ENABLED,
                    !s.get_bool(REPLAYGAIN_LOCAL_SCAN_ENABLED, true),
                ),
            ));
            if state.local_watched_folders.is_empty() {
                rows = rows.push(
                    text("No watched folders yet. Add a folder to keep your local library synced.")
                        .size(12)
                        .color(c.on_surface_variant),
                );
            } else {
                for folder in &state.local_watched_folders {
                    rows = rows.push(
                        row![
                            text(folder.to_string_lossy().to_string())
                                .size(12)
                                .color(c.on_surface)
                                .width(Length::Fill),
                            button(text("Remove").size(11))
                                .padding([4, 10])
                                .style(danger_btn(c.clone(), 10.0))
                                .on_press(Message::RemoveLocalWatchFolder(folder.clone())),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    );
                }
            }
            rows = rows.push(
                row![
                    button(text("Add Watched Folder").size(12))
                        .padding([7, 14])
                        .style(tonal_btn(c.clone(), false, 14.0))
                        .on_press(Message::AddLocalWatchFolder),
                    button(text("Scan ReplayGain Now").size(12))
                        .padding([7, 14])
                        .style(outlined_btn(c.clone(), false, 14.0))
                        .on_press(Message::RunReplayGainScanNow),
                ]
                .spacing(8),
            );
            rows.into()
        },),
        section_card(
            c,
            "Profile & Media Directories",
            column![
                text(format!("Data: {}", state.ctrl.paths.data_dir.display()))
                    .size(11)
                    .color(c.on_surface_variant),
                text(format!(
                    "Downloads: {}",
                    state.ctrl.paths.downloads_dir().display()
                ))
                .size(11)
                .color(c.on_surface_variant),
            ]
            .spacing(4)
            .into(),
        ),
    ]
    .spacing(14)
    .into()
}

fn view_backup_restore<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let freq_str = s.get_string(AUTO_BACKUP_FREQUENCY, "WEEKLY");
    let freq = AutoBackupFrequency::from_str_name(&freq_str).unwrap_or(AutoBackupFrequency::WEEKLY);

    column![
        section_card(
            c,
            "Backup & Library Migration",
            column![
                text("Export or restore compatible Metrowave / Metrolist ZIP backups (settings + SQLite v68 database), or import a foreign SongDatabase SQLite file.")
                    .size(12)
                    .color(c.on_surface_variant),
                row![
                    button(
                        row![
                            render_icon(Icon::CloudDownload, 16.0, c.on_primary),
                            text("Export Backup (.zip)").size(12),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([9, 14])
                    .style(filled_btn(c.clone(), 14.0))
                    .on_press(Message::ExportBackup),
                    button(
                        row![
                            render_icon(Icon::Upload, 16.0, c.on_secondary_container),
                            text("Restore Backup (.zip)").size(12),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([9, 14])
                    .style(tonal_btn(c.clone(), false, 14.0))
                    .on_press(Message::StageBackupRestore),
                    button(text("Import Foreign .db").size(12))
                        .padding([9, 14])
                        .style(outlined_btn(c.clone(), false, 14.0))
                        .on_press(Message::ImportForeignLibrary),
                ]
                .spacing(8),
                bool_row(
                    c,
                    "Automatic Scheduled Backups",
                    "Periodically archive local playlists, songs, and settings",
                    s.get_bool(AUTO_BACKUP_ENABLED, false),
                    Message::SetBoolSetting(
                        AUTO_BACKUP_ENABLED,
                        !s.get_bool(AUTO_BACKUP_ENABLED, false),
                    ),
                ),
                chip_row(
                    c,
                    &[
                        ("Daily", AutoBackupFrequency::DAILY),
                        ("Weekly", AutoBackupFrequency::WEEKLY),
                        ("Monthly", AutoBackupFrequency::MONTHLY),
                    ],
                    freq,
                    |f| Message::SetStringSetting(AUTO_BACKUP_FREQUENCY, f.as_str().into()),
                ),
            ]
            .spacing(12)
            .into(),
        ),
    ]
    .spacing(14)
    .into()
}

fn view_playlist_import<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let url_bar = row![
        text_input(
            "Paste Spotify, Apple Music, Tidal, Deezer, or M3U/CSV URL...",
            &state.import_url_input,
        )
        .on_input(Message::ImportUrlChanged)
        .on_submit(Message::ImportPlaylistFromUrl)
        .style(search_input_style(c.clone()))
        .padding([8, 12]),
        button(text("Fetch URL").size(12))
            .padding([8, 14])
            .style(filled_btn(c.clone(), 14.0))
            .on_press(Message::ImportPlaylistFromUrl),
        button(text("Open File (.csv / .m3u / .json)").size(12))
            .padding([8, 14])
            .style(tonal_btn(c.clone(), false, 14.0))
            .on_press(Message::ImportPlaylistFile),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let auth_buttons = row![
        button(text("Spotify WebView").size(11))
            .padding([6, 10])
            .style(outlined_btn(c.clone(), false, 12.0))
            .on_press(Message::OpenWebLogin(WebLoginTarget::Spotify)),
        button(text("Apple Music").size(11))
            .padding([6, 10])
            .style(outlined_btn(c.clone(), false, 12.0))
            .on_press(Message::OpenWebLogin(WebLoginTarget::AppleMusic)),
        button(text("Tidal").size(11))
            .padding([6, 10])
            .style(outlined_btn(c.clone(), false, 12.0))
            .on_press(Message::OpenWebLogin(WebLoginTarget::Tidal)),
        button(text("Deezer").size(11))
            .padding([6, 10])
            .style(outlined_btn(c.clone(), false, 12.0))
            .on_press(Message::OpenWebLogin(WebLoginTarget::Deezer)),
    ]
    .spacing(8);

    let mut preview_col = Column::new().spacing(8);
    if let Some((ref title, ref tracks)) = state.imported_tracks_preview {
        preview_col = preview_col.push(
            row![
                text(format!("Preview: {title} ({} tracks)", tracks.len()))
                    .size(13)
                    .color(c.on_surface)
                    .width(Length::Fill),
                button(text("Match on YouTube Music & Save").size(12))
                    .padding([8, 14])
                    .style(filled_btn(c.clone(), 14.0))
                    .on_press(Message::ResolveAndImportTracks),
            ]
            .align_y(Alignment::Center),
        );
        for tr in tracks.iter().take(40) {
            preview_col = preview_col.push(
                text(format!("{} - {}", tr.title, tr.artist))
                    .size(12)
                    .color(c.on_surface_variant),
            );
        }
    }

    column![section_card(
        c,
        "Import Playlists from External Services or Files",
        column![url_bar, auth_buttons, preview_col]
            .spacing(12)
            .into(),
    ),]
    .spacing(14)
    .into()
}

fn view_integrations<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let signed_in_yt = !s.inner_tube_cookie().is_empty();
    let lb_url = s.get_string(LISTEN_BRAINZ_API_URL, "https://api.listenbrainz.org");
    let lb_tok = s.get_string("listenBrainzToken", "");
    let lt_url = s.listen_together_server_url();

    let account_row: Element<'a, Message> = if let Some(ref acc) = state.account_info {
        let thumb = acc
            .thumbnail_url
            .as_deref()
            .and_then(|u| state.cover_handles.get(u).cloned());
        row![
            cover_art_widget(thumb, 42.0, 21.0, &acc.name, c),
            column![
                text(&acc.name).size(14).color(c.on_surface),
                text(
                    acc.email
                        .as_deref()
                        .or(acc.channel_handle.as_deref())
                        .unwrap_or("Signed in")
                )
                .size(11)
                .color(c.on_surface_variant),
            ]
            .width(Length::Fill),
            button(text("Sign Out").size(12))
                .padding([7, 14])
                .style(danger_btn(c.clone(), 14.0))
                .on_press(Message::SignOutYouTube),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
    } else {
        row![
            text(if signed_in_yt {
                "Session cookie saved; verifying profile..."
            } else {
                "Not signed in to YouTube Music"
            })
            .size(13)
            .color(c.on_surface_variant)
            .width(Length::Fill),
            button(
                text(if cfg!(target_os = "macos") {
                    "Sign in via WKWebView"
                } else if cfg!(target_os = "linux") {
                    "Sign in via WebKitGTK"
                } else {
                    "Sign in via WebView2"
                })
                .size(12),
            )
            .padding([8, 16])
            .style(filled_btn(c.clone(), 16.0))
            .on_press(Message::OpenWebLogin(WebLoginTarget::YouTubeMusic)),
        ]
        .align_y(Alignment::Center)
        .into()
    };

    column![
        section_card(c, "YouTube Music Account", account_row),
        section_card(
            c,
            "Scrobbling (Last.fm, Libre.fm, ListenBrainz)",
            column![
                bool_row(
                    c,
                    "Enable Scrobbling",
                    "Submit now-playing updates and track scrobbles after 50% playback",
                    s.get_bool("scrobbleEnabled", false),
                    Message::SetBoolSetting(
                        "scrobbleEnabled",
                        !s.get_bool("scrobbleEnabled", false),
                    ),
                ),
                row![
                    text_input("Last.fm username", &state.lastfm_user_input)
                        .on_input(Message::LastFmUsernameChanged)
                        .style(search_input_style(c.clone()))
                        .padding([6, 10]),
                    text_input("Last.fm password", &state.lastfm_pass_input)
                        .secure(true)
                        .on_input(Message::LastFmPasswordChanged)
                        .style(search_input_style(c.clone()))
                        .padding([6, 10]),
                    button(text("Sign In Last.fm").size(12))
                        .padding([7, 12])
                        .style(tonal_btn(c.clone(), false, 12.0))
                        .on_press(Message::SignInLastFm),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                bool_row(
                    c,
                    "Enable Libre.fm Scrobbling",
                    "Mirror scrobbles to Libre.fm using saved session",
                    s.get_bool("libreFmEnabled", false),
                    Message::SetBoolSetting(
                        "libreFmEnabled",
                        !s.get_bool("libreFmEnabled", false),
                    ),
                ),
                bool_row(
                    c,
                    "Enable ListenBrainz Scrobbling",
                    "Submit listens to ListenBrainz or compatible Maloja instance",
                    s.get_bool("listenBrainzEnabled", false),
                    Message::SetBoolSetting(
                        "listenBrainzEnabled",
                        !s.get_bool("listenBrainzEnabled", false),
                    ),
                ),
                row![
                    text("ListenBrainz Token").size(12).color(c.on_surface).width(Length::Fixed(130.0)),
                    text_input("User token", &lb_tok)
                        .secure(true)
                        .on_input(|v| Message::SetStringSetting("listenBrainzToken", v))
                        .style(search_input_style(c.clone()))
                        .padding([6, 10]),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                row![
                    text("ListenBrainz URL").size(12).color(c.on_surface).width(Length::Fixed(130.0)),
                    text_input("https://api.listenbrainz.org", &lb_url)
                        .on_input(|v| Message::SetStringSetting(LISTEN_BRAINZ_API_URL, v))
                        .style(search_input_style(c.clone()))
                        .padding([6, 10]),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                row![
                    button(text("Flush Offline Scrobble Queue").size(12))
                        .padding([7, 12])
                        .style(tonal_btn(c.clone(), false, 12.0))
                        .on_press(Message::FlushPendingScrobbles),
                    text(format!(
                        "{} queued · {}",
                        state.pending_scrobble_count, state.last_scrobble_status
                    ))
                    .size(12)
                    .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(10)
            .into(),
        ),
        section_card(
            c,
            "Discord Rich Presence",
            column![
                bool_row(
                    c,
                    "Enable Discord Presence",
                    "Broadcast current track via Discord IPC or Gateway WebSocket",
                    s.get_bool("discordEnabled", false),
                    Message::SetBoolSetting(
                        "discordEnabled",
                        !s.get_bool("discordEnabled", false),
                    ),
                ),
                row![
                    button(text("Authorize Discord (PKCE)").size(12))
                        .padding([7, 14])
                        .style(tonal_btn(c.clone(), false, 12.0))
                        .on_press(Message::DiscordAuthorize),
                    button(text("Reconnect Presence").size(12))
                        .padding([7, 14])
                        .style(tonal_btn(c.clone(), false, 12.0))
                        .on_press(Message::ReconnectDiscordPresence),
                    button(text("Test Local IPC Pipe").size(12))
                        .padding([7, 14])
                        .style(outlined_btn(c.clone(), false, 12.0))
                        .on_press(Message::TestDiscordIpc),
                    text(&state.discord_status)
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            ]
            .spacing(10)
            .into(),
        ),
        section_card(
            c,
            "Listen Together, Cast & Device Connect",
            column![
                bool_row(
                    c,
                    "Enable Listen Together",
                    "Shared synchronized playback rooms",
                    s.listen_together_enabled(),
                    Message::SetBoolSetting(
                        LISTEN_TOGETHER_ENABLED,
                        !s.listen_together_enabled(),
                    ),
                ),
                row![
                    text("Server WebSocket URL").size(12).color(c.on_surface).width(Length::Fixed(150.0)),
                    text_input("wss://...", &lt_url)
                        .on_input(|v| Message::SetStringSetting("listenTogetherServerUrl", v))
                        .style(search_input_style(c.clone()))
                        .padding([6, 10]),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                bool_row(
                    c,
                    "Enable Cast / DLNA / FCast Discovery",
                    "Allow discovering and casting media to local network speakers/TVs",
                    s.get_bool(CAST_ENABLED, true),
                    Message::SetBoolSetting(CAST_ENABLED, !s.get_bool(CAST_ENABLED, true)),
                ),
                bool_row(
                    c,
                    "Enable Experimental Device Connect",
                    "Encrypted local peer pairing over mDNS + WebSocket",
                    s.get_bool(DEVICE_CONNECT_EXPERIMENTAL_ENABLED, false),
                    Message::SetBoolSetting(
                        DEVICE_CONNECT_EXPERIMENTAL_ENABLED,
                        !s.get_bool(DEVICE_CONNECT_EXPERIMENTAL_ENABLED, false),
                    ),
                ),
            ]
            .spacing(10)
            .into(),
        ),
    ]
    .spacing(14)
    .into()
}

fn view_updates<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let release_info = match &state.latest_release {
        Some(rel) => format!("New update available: {} ({})", rel.tag_name, rel.html_url),
        None => format!("Running Metrowave v{}", env!("CARGO_PKG_VERSION")),
    };

    let mut col = Column::new().spacing(12);
    col = col.push(text(release_info).size(13).color(c.on_surface));
    if let Some(ref rel) = state.latest_release {
        if let Some(ref body) = rel.body
            && !body.trim().is_empty()
        {
            let snippet = body.lines().take(6).collect::<Vec<_>>().join("\n");
            col = col.push(text(snippet).size(12).color(c.on_surface_variant));
        }
        if let Some(asset) = rel.preferred_windows_asset() {
            let mb = (asset.size as f64 / (1024.0 * 1024.0)).max(0.1);
            col = col.push(
                row![
                    button(
                        text(if state.update_downloading {
                            "Downloading Installer..."
                        } else {
                            "Download & Install Update"
                        })
                        .size(12)
                    )
                    .padding([8, 16])
                    .style(filled_btn(c.clone(), 16.0))
                    .on_press_maybe(
                        (!state.update_downloading).then_some(Message::DownloadAndInstallUpdate)
                    ),
                    text(format!("{} ({mb:.1} MB)", asset.name))
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
    }
    if let Some(ref st) = state.update_download_status {
        col = col.push(text(st).size(12).color(c.primary));
    }
    col = col.push(
        button(text("Check GitHub Releases Now").size(12))
            .padding([8, 16])
            .style(tonal_btn(c.clone(), false, 16.0))
            .on_press(Message::CheckUpdates),
    );
    col = col.push(bool_row(
        c,
        "Automatically Check & Stage Updates",
        "Check releases quietly after startup",
        s.get_bool(AUTO_INSTALL_UPDATES, false),
        Message::SetBoolSetting(
            AUTO_INSTALL_UPDATES,
            !s.get_bool(AUTO_INSTALL_UPDATES, false),
        ),
    ));

    column![section_card(c, "Application Updates", col.into()),]
        .spacing(14)
        .into()
}

fn view_devtools<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let s = &state.ctrl.settings;
    let override_client = s.get_string(DEVTOOLS_PLAYBACK_CLIENT, "");

    column![section_card(
        c,
        "Playback Diagnostics & Tools",
        column![
            row![
                text("Force InnerTube Client")
                    .size(12)
                    .color(c.on_surface)
                    .width(Length::Fixed(160.0)),
                text_input(
                    "Optional (e.g. WEB_REMIX, ANDROID_VR, TVHTML5)",
                    &override_client
                )
                .on_input(|v| Message::SetStringSetting(DEVTOOLS_PLAYBACK_CLIENT, v))
                .style(search_input_style(c.clone()))
                .padding([6, 10]),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            row![
                button(text("Open Application Logs").size(12))
                    .padding([8, 14])
                    .style(tonal_btn(c.clone(), false, 14.0))
                    .on_press(Message::OpenModal(ModalOverlay::LogsViewer)),
                button(
                    row![
                        render_icon(Icon::Keyboard, 15.0, c.on_secondary_container),
                        text("Keyboard Shortcuts").size(12),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([8, 14])
                .style(tonal_btn(c.clone(), false, 14.0))
                .on_press(Message::OpenModal(ModalOverlay::ShortcutsHelp)),
                button(text("Crash Reports").size(12))
                    .padding([8, 14])
                    .style(outlined_btn(c.clone(), false, 14.0))
                    .on_press(Message::OpenModal(ModalOverlay::CrashRecovery)),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .into(),
    ),]
    .spacing(14)
    .into()
}

fn view_about<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let logo_img = image(crate::assets::app_logo_handle())
        .width(Length::Fixed(36.0))
        .height(Length::Fixed(36.0));
    column![
        section_card(
            c,
            "About Metrowave (Native Rust Edition)",
            column![
                row![
                    logo_img,
                    column![
                        text(format!("Metrowave v{}", env!("CARGO_PKG_VERSION")))
                            .size(16)
                            .color(c.on_surface),
                        text(if cfg!(target_os = "macos") {
                            "Pure-Rust macOS Desktop Client by Kavesh"
                        } else if cfg!(target_os = "linux") {
                            "Pure-Rust Linux Desktop Client by Kavesh"
                        } else {
                            "Pure-Rust Windows Desktop Client by Kavesh"
                        })
                            .size(12)
                            .color(c.on_surface_variant),
                    ]
                    .spacing(2),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
                text(if cfg!(target_os = "macos") {
                    "Native macOS desktop client powered by iced + wgpu Metal shaders, Symphonia pure-Rust audio decoding, RBJ parametric equalizer + AutoEq, CoreAudio output, Now Playing & Menu Bar integration, and 1:1 SQLite v68 library parity."
                } else if cfg!(target_os = "linux") {
                    "Native Linux desktop client powered by iced + wgpu GPU shaders, Symphonia pure-Rust audio decoding, RBJ parametric equalizer + AutoEq, ALSA/PulseAudio/PipeWire output, MPRIS2 & Tray integration, and 1:1 SQLite v68 library parity."
                } else {
                    "Native Windows desktop client powered by iced + wgpu GPU shaders, Symphonia pure-Rust audio decoding, RBJ parametric equalizer + AutoEq, WASAPI output, Windows SMTC & Tray integration, and 1:1 SQLite v68 library parity."
                })
                    .size(13)
                    .color(c.on_surface_variant),
                text(format!("Active profile: {}", state.ctrl.paths.data_dir.display()))
                    .size(12)
                    .color(c.on_surface_variant),
                button(text("Show Welcome Guide").size(12))
                    .padding([8, 14])
                    .style(tonal_btn(c.clone(), false, 14.0))
                    .on_press(Message::OpenModal(ModalOverlay::Onboarding)),
            ]
            .spacing(10)
            .into(),
        ),
    ]
    .spacing(14)
    .into()
}
