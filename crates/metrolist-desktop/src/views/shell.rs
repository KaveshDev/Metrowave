use iced::widget::{
    Column, Row, Space, button, column, container, image, mouse_area, row, scrollable, slider,
    stack, text, text_input, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use metrolist_innertube::models::YTItem;
use metrolist_settings::keys::{REDUCE_MOTION, SHOW_PLAYER_CAST_BUTTON, SHOW_SPECTRUM_VISUALIZER};
use metrolist_settings::{RepeatMode, SliderStyle};

use crate::assets;
use crate::icons::{Icon, render_icon};
use crate::state::{
    DesktopAppState, Message, ModalOverlay, NavDestination, RightPanelMode, SettingsPageId,
    browse_destination,
};
use crate::theme::{
    MetroColors, danger_btn, expressive_play_btn, ghost_btn, mix_color, nav_item_btn,
    search_input_style, surface_container_style, thin_scrollable_style, tonal_btn,
};
use crate::views::{
    history_stats, home_explore, integrations_modals, library, player_fullscreen, settings,
};
use crate::widgets::{
    SeekSliderWidget, cover_art_widget, format_duration_ms, loading_spinner, seek_slider,
    smooth_cubic_out, spectrum_visualizer_widget,
};

pub fn view_main_window<'a>(state: &'a DesktopAppState) -> Element<'a, Message> {
    let c = MetroColors::from(&state.active_scheme);

    if state.fullscreen_player {
        let content = player_fullscreen::view_fullscreen_player(state, &c);
        return wrap_with_modals_and_toast(state, &c, content);
    }

    let top_bar = view_caption_top_bar(state, &c);
    let sidebar = view_sidebar(state, &c);
    let main_page = view_active_page(state, &c);

    let panel_w = (340.0 * state.right_panel_anim).round();
    let body_content: Element<'a, Message> = if panel_w >= 4.0 {
        let sheet = match state.right_panel {
            RightPanelMode::Lyrics => player_fullscreen::view_lyrics_side_sheet(state, &c),
            RightPanelMode::Queue | RightPanelMode::Closed => {
                player_fullscreen::view_queue_side_sheet(state, &c)
            }
        };
        row![
            container(main_page)
                .width(Length::Fill)
                .height(Length::Fill),
            container(sheet)
                .width(Length::Fixed(panel_w))
                .height(Length::Fill)
                .clip(true),
        ]
        .height(Length::Fill)
        .into()
    } else {
        main_page
    };

    let center_area: Element<'a, Message> = row![
        sidebar,
        container(body_content)
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .height(Length::Fill)
    .into();

    let player_bar = view_bottom_player_bar(state, &c);

    let root = container(column![top_bar, center_area, player_bar].height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(surface_container_style(c.background, 0.0));

    wrap_with_modals_and_toast(state, &c, root.into())
}

fn wrap_with_modals_and_toast<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    base: Element<'a, Message>,
) -> Element<'a, Message> {
    let mut layers: Vec<Element<'a, Message>> = vec![base];

    if state.search_overlay_open
        && state.modal == ModalOverlay::None
        && !state.fullscreen_player
        && let Some(overlay) = view_floating_search_overlay(state, c)
    {
        let dismiss_backdrop = mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::SetSearchOverlay(false));
        layers.push(stack![dismiss_backdrop, overlay].into());
    }

    if state.modal != ModalOverlay::None {
        let modal_el = match &state.modal {
            ModalOverlay::Settings(page) => settings::view_settings_overlay(state, c, *page),
            ModalOverlay::Equalizer => integrations_modals::view_equalizer_modal(state, c),
            ModalOverlay::SleepTimer => integrations_modals::view_sleep_timer_modal(state, c),
            ModalOverlay::TempoPitch => integrations_modals::view_tempo_pitch_modal(state, c),
            ModalOverlay::Recognition => integrations_modals::view_recognition_modal(state, c),
            ModalOverlay::DeviceConnect => integrations_modals::view_device_connect_modal(state, c),
            ModalOverlay::CastPicker => integrations_modals::view_cast_picker_modal(state, c),
            ModalOverlay::ShortcutsHelp => integrations_modals::view_shortcuts_modal(state, c),
            ModalOverlay::LogsViewer => integrations_modals::view_logs_modal(state, c),
            ModalOverlay::CrashRecovery => integrations_modals::view_crash_modal(state, c),
            ModalOverlay::Onboarding => integrations_modals::view_onboarding_modal(state, c),
            ModalOverlay::MetadataEditor {
                original_title,
                original_artist,
                ..
            } => integrations_modals::view_metadata_editor_modal(
                state,
                c,
                original_title,
                original_artist,
            ),
            ModalOverlay::AddToPlaylist(song) => {
                integrations_modals::view_add_to_playlist_modal(state, c, song.as_ref())
            }
            ModalOverlay::CreatePlaylist => {
                integrations_modals::view_create_playlist_modal(state, c)
            }
            ModalOverlay::None => Space::new().into(),
        };

        let scrim = mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(surface_container_style(
                    Color::from_rgba(0.0, 0.0, 0.0, 0.52),
                    0.0,
                )),
        )
        .on_press(Message::CloseModal);

        let centered = container(modal_el)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .padding(24);

        layers.push(stack![scrim, centered].into());
    }

    if state.drop_overlay_active {
        let drop_scrim = container(
            container(
                column![
                    render_icon(Icon::Folder, 32.0, c.primary),
                    text("Drop Local Audio or YouTube Music Links")
                        .size(16)
                        .color(c.on_surface),
                    text("MP3, FLAC, OGG, M4A, WAV, or music.youtube.com URL / .url file")
                        .size(12)
                        .color(c.on_surface_variant),
                ]
                .spacing(8)
                .align_x(Alignment::Center)
                .padding([24, 32]),
            )
            .style({
                let mc = c.clone();
                move |_| container::Style {
                    background: Some(Background::Color(Color {
                        a: 0.94,
                        ..mc.surface_container_high
                    })),
                    border: Border {
                        color: mc.primary,
                        width: 2.0,
                        radius: 18.0.into(),
                    },
                    ..Default::default()
                }
            }),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(|_| container::Style {
            background: Some(Background::Color(Color {
                a: 0.45,
                r: 0.0,
                g: 0.0,
                b: 0.0,
            })),
            ..Default::default()
        });
        layers.push(drop_scrim.into());
    }

    if let Some((msg, _)) = &state.toast_message {
        let alpha = state.toast_anim.clamp(0.05, 1.0);
        let slide_y = (1.0 - alpha) * 14.0;
        let toast_bg = Color {
            a: alpha * 0.96,
            ..c.surface_container_highest
        };
        let toast_fg = Color {
            a: alpha,
            ..c.on_surface
        };
        let toast_muted = Color {
            a: alpha,
            ..c.on_surface_variant
        };
        let toast_border = Color {
            a: alpha * 0.85,
            ..c.outline_variant
        };
        let toast_card = container(
            row![
                text(msg).size(13).color(toast_fg),
                Space::new().width(Length::Fixed(10.0)),
                button(render_icon(Icon::Close, 16.0, toast_muted))
                    .padding(4)
                    .style(ghost_btn(c.clone(), 8.0))
                    .on_press(Message::DismissToast),
            ]
            .align_y(Alignment::Center)
            .padding([10, 16]),
        )
        .max_width(640.0)
        .style(move |_| container::Style {
            background: Some(Background::Color(toast_bg)),
            border: Border {
                color: toast_border,
                width: 1.0,
                radius: 14.0.into(),
            },
            ..Default::default()
        });

        let anchored = container(toast_card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(iced::Bottom)
            .padding(Padding {
                top: 0.0,
                right: 24.0,
                bottom: 112.0 - slide_y,
                left: 24.0,
            });
        layers.push(anchored.into());
    }

    stack(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_caption_top_bar<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let custom_frame = !state.ctrl.settings.enable_system_window_frame() && !state.main_fullscreen;
    let logo_handle = assets::app_logo_handle();

    let drag_brand = mouse_area(
        row![
            image(logo_handle)
                .width(Length::Fixed(22.0))
                .height(Length::Fixed(22.0)),
            Space::new().width(Length::Fixed(8.0)),
            text("Metrowave").size(14).color(c.on_surface),
        ]
        .align_y(Alignment::Center)
        .padding([4, 8]),
    )
    .on_press(Message::DragMainWindow)
    .on_double_click(Message::ToggleMaximizeMainWindow);

    let nav_arrows = row![
        button(render_icon(
            Icon::Back,
            18.0,
            if state.back_stack.is_empty() {
                c.outline
            } else {
                c.on_surface
            },
        ))
        .padding(6)
        .style(ghost_btn(c.clone(), 16.0))
        .on_press_maybe((!state.back_stack.is_empty()).then_some(Message::NavigateBack)),
        button(render_icon(
            Icon::Forward,
            18.0,
            if state.forward_stack.is_empty() {
                c.outline
            } else {
                c.on_surface
            },
        ))
        .padding(6)
        .style(ghost_btn(c.clone(), 16.0))
        .on_press_maybe((!state.forward_stack.is_empty()).then_some(Message::NavigateForward)),
        button(render_icon(Icon::Refresh, 17.0, c.on_surface_variant))
            .padding(6)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::RefreshCurrent),
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    let mut search_inner = row![
        button(render_icon(Icon::Search, 17.0, c.on_surface_variant))
            .padding(4)
            .style(ghost_btn(c.clone(), 12.0))
            .on_press(Message::SetSearchOverlay(!state.search_overlay_open)),
        Space::new().width(Length::Fixed(4.0)),
        text_input(
            "Search songs, videos, albums, artists...",
            &state.search_query
        )
        .id("global-search-input")
        .on_input(Message::SearchInputChanged)
        .on_submit(Message::SearchSubmitted)
        .size(13)
        .padding([6, 8])
        .width(Length::Fill)
        .style(search_input_style(c.clone())),
    ]
    .align_y(Alignment::Center)
    .padding([0, 6]);

    if !state.search_query.is_empty() {
        search_inner = search_inner.push(
            button(render_icon(Icon::Close, 15.0, c.on_surface_variant))
                .padding(5)
                .style(ghost_btn(c.clone(), 12.0))
                .on_press(Message::SearchInputChanged(String::new())),
        );
    }

    let search_box = container(search_inner)
        .width(Length::FillPortion(4))
        .max_width(480.0);

    let drag_left_spacer = mouse_area(Space::new().width(Length::Fill).height(Length::Fixed(36.0)))
        .on_press(Message::DragMainWindow)
        .on_double_click(Message::ToggleMaximizeMainWindow);

    let drag_right_spacer =
        mouse_area(Space::new().width(Length::Fill).height(Length::Fixed(36.0)))
            .on_press(Message::DragMainWindow)
            .on_double_click(Message::ToggleMaximizeMainWindow);

    let mut actions = Row::new().spacing(4).align_y(Alignment::Center);

    actions = actions.push(tooltip(
        button(render_icon(Icon::Mic, 18.0, c.on_surface))
            .padding(7)
            .style(ghost_btn(c.clone(), 18.0))
            .on_press(Message::OpenModal(ModalOverlay::Recognition)),
        text("Recognize Music (Shazam)").size(12),
        tooltip::Position::Bottom,
    ));

    actions = actions.push(tooltip(
        button(render_icon(Icon::Devices, 18.0, c.on_surface))
            .padding(7)
            .style(ghost_btn(c.clone(), 18.0))
            .on_press(Message::OpenModal(ModalOverlay::DeviceConnect)),
        text("Device Connect").size(12),
        tooltip::Position::Bottom,
    ));

    let account_btn_label = state
        .account_info
        .as_ref()
        .map(|a| a.name.clone())
        .unwrap_or_else(|| "Sign in".into());
    actions = actions.push(
        button(text(account_btn_label).size(12))
            .padding([5, 10])
            .style(tonal_btn(c.clone(), state.account_info.is_some(), 16.0))
            .on_press(Message::OpenModal(ModalOverlay::Settings(
                SettingsPageId::Integrations,
            ))),
    );

    actions = actions.push(tooltip(
        button(render_icon(Icon::Settings, 18.0, c.on_surface))
            .padding(7)
            .style(ghost_btn(c.clone(), 18.0))
            .on_press(Message::OpenModal(ModalOverlay::Settings(
                SettingsPageId::Appearance,
            ))),
        text("Settings (Ctrl+,)").size(12),
        tooltip::Position::Bottom,
    ));

    if custom_frame {
        actions = actions.push(Space::new().width(Length::Fixed(6.0)));
        actions = actions.push(
            button(render_icon(Icon::Minimize, 16.0, c.on_surface))
                .padding([6, 10])
                .style(ghost_btn(c.clone(), 6.0))
                .on_press(Message::MinimizeMainWindow),
        );
        actions = actions.push(
            button(render_icon(Icon::Maximize, 15.0, c.on_surface))
                .padding([6, 10])
                .style(ghost_btn(c.clone(), 6.0))
                .on_press(Message::ToggleMaximizeMainWindow),
        );
        actions = actions.push(
            button(render_icon(Icon::Close, 16.0, c.on_surface))
                .padding([6, 10])
                .style(danger_btn(c.clone(), 6.0))
                .on_press(Message::CloseMainWindow),
        );
    }

    container(
        row![
            row![
                button(render_icon(Icon::Menu, 18.0, c.on_surface))
                    .padding(7)
                    .style(ghost_btn(c.clone(), 16.0))
                    .on_press(Message::ToggleSidebar),
                drag_brand,
                nav_arrows,
            ]
            .align_y(Alignment::Center)
            .spacing(2),
            drag_left_spacer,
            search_box,
            drag_right_spacer,
            actions,
        ]
        .align_y(Alignment::Center)
        .padding([6, 10]),
    )
    .width(Length::Fill)
    .height(Length::Fixed(52.0))
    .style(surface_container_style(c.surface_container_low, 0.0))
    .into()
}

fn view_sidebar<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let nav_items = state.ctrl.settings.sidebar_nav_items();
    let width = state.sidebar_width_anim.round().clamp(66.0, 220.0);
    let compact = width < 130.0;

    let mut list = Column::new().spacing(4).padding(8);

    for item in nav_items.iter().filter(|n| n.visible) {
        let (icon, label, dest) = match item.id.as_str() {
            "HOME" => (Icon::Home, "Home", NavDestination::Home),
            "LIBRARY" => (Icon::Library, "Library", NavDestination::Library),
            "HISTORY" => (Icon::History, "History", NavDestination::History),
            "STATISTICS" => (Icon::Statistics, "Statistics", NavDestination::Statistics),
            "LISTEN_TOGETHER" => (
                Icon::ListenTogether,
                "Listen Together",
                NavDestination::ListenTogether,
            ),
            _ => continue,
        };
        list = list.push(sidebar_button(state, c, icon, label, dest, compact));
    }

    list = list.push(Space::new().height(Length::Fixed(6.0)));
    list = list.push(sidebar_button(
        state,
        c,
        Icon::Explore,
        "Explore",
        NavDestination::Explore,
        compact,
    ));
    list = list.push(sidebar_button(
        state,
        c,
        Icon::Statistics,
        "Charts",
        NavDestination::Charts,
        compact,
    ));
    list = list.push(sidebar_button(
        state,
        c,
        Icon::Downloads,
        "Downloads",
        NavDestination::Downloads,
        compact,
    ));

    if !compact {
        list = list.push(Space::new().height(Length::Fixed(12.0)));
        list = list.push(
            row![
                text("Playlists").size(12).color(c.on_surface_variant),
                Space::new().width(Length::Fill),
                button(render_icon(Icon::Add, 16.0, c.on_surface_variant))
                    .padding(4)
                    .style(ghost_btn(c.clone(), 8.0))
                    .on_press(Message::OpenModal(ModalOverlay::CreatePlaylist)),
            ]
            .align_y(Alignment::Center)
            .padding([4, 8]),
        );

        for pl in state.lib_playlists.iter().take(18) {
            let active = matches!(&state.destination, NavDestination::LocalPlaylist(id) if id == &pl.playlist.id)
                || matches!(&state.destination, NavDestination::Playlist { id, .. } if id == &pl.playlist.id);
            let target = if pl.playlist.browse_id.is_some() && !pl.playlist.is_local {
                NavDestination::Playlist {
                    id: pl
                        .playlist
                        .browse_id
                        .clone()
                        .unwrap_or_else(|| pl.playlist.id.clone()),
                    title: pl.playlist.name.clone(),
                }
            } else {
                NavDestination::LocalPlaylist(pl.playlist.id.clone())
            };
            list = list.push(
                button(
                    row![
                        container(
                            text(crate::widgets::ellipsize(&pl.playlist.name, 20))
                                .size(13)
                                .wrapping(text::Wrapping::None)
                                .color(if active {
                                    c.on_secondary_container
                                } else {
                                    c.on_surface
                                }),
                        )
                        .width(Length::Fill)
                        .clip(true),
                        text(format!("{}", pl.song_count))
                            .size(11)
                            .color(c.on_surface_variant),
                    ]
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([7, 10])
                .style(nav_item_btn(c.clone(), active))
                .on_press(Message::Navigate(target)),
            );
        }
    }

    container(
        scrollable(list)
            .height(Length::Fill)
            .style(thin_scrollable_style(c.clone())),
    )
    .width(Length::Fixed(width))
    .height(Length::Fill)
    .clip(true)
    .style(surface_container_style(c.surface_container_low, 0.0))
    .into()
}

fn sidebar_button<'a>(
    state: &DesktopAppState,
    c: &MetroColors,
    icon: Icon,
    label: &'static str,
    dest: NavDestination,
    collapsed: bool,
) -> Element<'a, Message> {
    let active = state.destination == dest;
    let fg = if active {
        c.on_secondary_container
    } else {
        c.on_surface_variant
    };
    let content: Element<'a, Message> = if collapsed {
        container(render_icon(icon, 20.0, fg))
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .into()
    } else {
        row![
            render_icon(icon, 19.0, fg),
            Space::new().width(Length::Fixed(10.0)),
            text(label)
                .size(13)
                .wrapping(text::Wrapping::None)
                .color(fg),
        ]
        .align_y(Alignment::Center)
        .into()
    };

    button(content)
        .width(Length::Fill)
        .padding(if collapsed { [10, 6] } else { [9, 12] })
        .style(nav_item_btn(c.clone(), active))
        .on_press(Message::Navigate(dest))
        .into()
}

fn view_active_page<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let page: Element<'a, Message> = match &state.destination {
        NavDestination::Home => home_explore::view_home(state, c),
        NavDestination::Explore => home_explore::view_explore(state, c),
        NavDestination::Charts => home_explore::view_charts(state, c),
        NavDestination::Search(_) => home_explore::view_search(state, c),
        NavDestination::Library => library::view_library(state, c),
        NavDestination::Album { id, title } => library::view_album_detail(state, c, id, title),
        NavDestination::Artist { id, name } => library::view_artist_detail(state, c, id, name),
        NavDestination::AboutArtist { id, name } => library::view_about_artist(state, c, id, name),
        NavDestination::Playlist { id, title } => {
            library::view_playlist_detail(state, c, id, title)
        }
        NavDestination::AutoPlaylist(kind) => library::view_auto_playlist(state, c, kind.clone()),
        NavDestination::LocalPlaylist(id) => library::view_local_playlist(state, c, id),
        NavDestination::Podcast { id, title } => library::view_podcast_detail(state, c, id, title),
        NavDestination::Browse { id, title, params } => {
            library::view_browse_detail(state, c, id, title, params.as_deref())
        }
        NavDestination::History => history_stats::view_history(state, c),
        NavDestination::Statistics => history_stats::view_statistics(state, c),
        NavDestination::Wrapped => history_stats::view_wrapped(state, c),
        NavDestination::Downloads => history_stats::view_downloads(state, c),
        NavDestination::ListenTogether => {
            integrations_modals::view_listen_together_screen(state, c)
        }
    };

    let reduce_motion = state.ctrl.settings.get_bool(REDUCE_MOTION, false);
    let anim_t = if reduce_motion {
        1.0
    } else {
        smooth_cubic_out(state.page_fade_anim)
    };
    let body: Element<'a, Message> = if anim_t < 0.999 {
        let slide_px = (1.0 - anim_t) * 14.0;
        let veil_alpha = (1.0 - anim_t) * 0.72;
        let veil_bg = Color {
            a: veil_alpha,
            ..c.surface
        };
        let shifted = container(
            column![
                Space::new().height(Length::Fixed(slide_px)),
                container(page).width(Length::Fill).height(Length::Fill),
            ]
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true);
        let veil = container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(veil_bg)),
                ..Default::default()
            });
        stack![shifted, veil].into()
    } else {
        page
    };

    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([12, 18])
        .style(surface_container_style(c.surface, 0.0))
        .into()
}

fn view_bottom_player_bar<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let song = state.current_song();
    let title = song
        .and_then(|s| {
            s.custom_title
                .as_deref()
                .filter(|t| !t.is_empty())
                .or(Some(&s.title))
        })
        .unwrap_or("Nothing playing");
    let artist = song
        .map(|s| {
            s.custom_artist
                .as_deref()
                .filter(|a| !a.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    let joined = s
                        .artists
                        .iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    if joined.is_empty() {
                        s.album
                            .as_ref()
                            .map(|al| al.name.clone())
                            .unwrap_or_default()
                    } else {
                        joined
                    }
                })
        })
        .unwrap_or_else(|| "Select a track to start".into());

    let thumb_handle = song.and_then(|s| state.cover_for_song(s));

    let liked = song.is_some_and(|s| {
        state
            .lib_songs
            .iter()
            .any(|db_s| db_s.song.id == s.id && db_s.song.liked)
    });

    let mut meta_col = Column::new().spacing(2).width(Length::Fill);
    meta_col = meta_col.push(
        text(crate::widgets::ellipsize(title, 34))
            .size(14)
            .wrapping(text::Wrapping::None)
            .color(c.on_surface),
    );
    if !artist.is_empty() {
        meta_col = meta_col.push(
            text(crate::widgets::ellipsize(&artist, 36))
                .size(12)
                .wrapping(text::Wrapping::None)
                .color(c.on_surface_variant),
        );
    }

    let left_track = row![
        mouse_area(
            row![
                cover_art_widget(thumb_handle, 48.0, 10.0, title, c),
                Space::new().width(Length::Fixed(12.0)),
                container(meta_col).width(Length::Fill).clip(true),
            ]
            .width(Length::Fill)
            .align_y(Alignment::Center),
        )
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(Message::ToggleFullscreenPlayer),
        Space::new().width(Length::Fixed(6.0)),
        if let Some(s) = song {
            Element::from(
                button(render_icon(
                    if liked {
                        Icon::Favorite
                    } else {
                        Icon::FavoriteBorder
                    },
                    18.0,
                    if liked {
                        c.primary
                    } else {
                        c.on_surface_variant
                    },
                ))
                .padding(7)
                .style(ghost_btn(c.clone(), 16.0))
                .on_press(Message::ToggleLikeSong(s.clone())),
            )
        } else {
            Space::new().into()
        },
    ]
    .width(Length::FillPortion(4))
    .align_y(Alignment::Center);

    let pos_ms = state.telemetry.position_ms;
    let dur_ms = state
        .telemetry
        .duration_ms
        .max(song.and_then(|s| s.duration).map(|s| s * 1000).unwrap_or(0));
    let frac = if dur_ms > 0 {
        (pos_ms as f32 / dur_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let slider_style = SliderStyle::from_ordinal(
        state
            .ctrl
            .settings
            .get_i32("sliderStyle", SliderStyle::WAVY.ordinal()),
    )
    .unwrap_or(SliderStyle::WAVY);
    let thickness = state.ctrl.settings.get_f32("sliderTrackThicknessDp", 4.0);

    let progress_strip = row![
        text(format_duration_ms(pos_ms))
            .size(11)
            .color(c.on_surface_variant),
        seek_slider(SeekSliderWidget {
            progress: frac,
            style: slider_style,
            thickness,
            phase_radians: state.slider_phase,
            wave_amplitude: state.wave_amplitude_anim,
            active_color: c.primary,
            track_color: c.surface_container_highest,
            on_seek: Message::SeekFraction,
        }),
        text(format_duration_ms(dur_ms))
            .size(11)
            .color(c.on_surface_variant),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let repeat_icon = match state.repeat_mode {
        RepeatMode::ONE => Icon::RepeatOne,
        _ => Icon::Repeat,
    };

    let play_inner: Element<'a, Message> = if state.stream_loading {
        loading_spinner(22.0, c.on_primary, state.spin_phase)
    } else {
        render_icon(
            if state.telemetry.is_playing {
                Icon::Pause
            } else {
                Icon::Play
            },
            22.0,
            c.on_primary,
        )
        .into()
    };

    let transport = container(
        row![
            button(render_icon(
                Icon::Shuffle,
                18.0,
                if state.is_shuffled {
                    c.primary
                } else {
                    c.on_surface_variant
                },
            ))
            .padding(7)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::ToggleShuffle),
            button(render_icon(Icon::SkipPrevious, 22.0, c.on_surface))
                .padding(7)
                .style(ghost_btn(c.clone(), 18.0))
                .on_press(Message::PreviousTrack),
            button(play_inner)
                .padding(11)
                .style(expressive_play_btn(c.clone(), state.play_morph_anim, 22.0))
                .on_press(Message::PlayPause),
            button(render_icon(Icon::SkipNext, 22.0, c.on_surface))
                .padding(7)
                .style(ghost_btn(c.clone(), 18.0))
                .on_press(Message::NextTrack),
            button(render_icon(
                repeat_icon,
                18.0,
                if state.repeat_mode != RepeatMode::OFF {
                    c.primary
                } else {
                    c.on_surface_variant
                },
            ))
            .padding(7)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::CycleRepeat),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::FillPortion(3))
    .align_x(Alignment::Center);

    let show_cast = state.ctrl.settings.get_bool(SHOW_PLAYER_CAST_BUTTON, true);
    let mut right_tools = Row::new()
        .width(Length::FillPortion(4))
        .spacing(2)
        .align_y(Alignment::Center);

    right_tools = right_tools.push(Space::new().width(Length::Fill));

    if state.ctrl.settings.get_bool(SHOW_SPECTRUM_VISUALIZER, true) && state.telemetry.is_playing {
        right_tools = right_tools.push(
            container(spectrum_visualizer_widget(
                state.telemetry.spectrum_levels,
                Length::Fixed(48.0),
                20.0,
                c.primary,
                mix_color(c.primary, c.on_surface, 0.45),
            ))
            .padding([0, 6]),
        );
    }

    if state
        .ctrl
        .settings
        .get_bool("musicVideoPlaybackEnabled", true)
    {
        right_tools = right_tools.push(
            button(render_icon(
                Icon::Video,
                18.0,
                if state.video_mode_active {
                    c.primary
                } else {
                    c.on_surface_variant
                },
            ))
            .padding(7)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::ToggleVideoMode),
        );
    }

    right_tools = right_tools.push(
        button(render_icon(
            Icon::Lyrics,
            18.0,
            if state.right_panel == RightPanelMode::Lyrics {
                c.primary
            } else {
                c.on_surface_variant
            },
        ))
        .padding(7)
        .style(ghost_btn(c.clone(), 16.0))
        .on_press(Message::SetRightPanel(
            if state.right_panel == RightPanelMode::Lyrics {
                RightPanelMode::Closed
            } else {
                RightPanelMode::Lyrics
            },
        )),
    );

    let upcoming_count = state
        .current_queue_idx
        .map(|i| state.queue_entries.len().saturating_sub(i + 1))
        .unwrap_or_else(|| state.queue_entries.len());

    right_tools = right_tools.push(tooltip(
        button(
            row![
                render_icon(
                    Icon::Queue,
                    18.0,
                    if state.right_panel == RightPanelMode::Queue {
                        c.primary
                    } else {
                        c.on_surface_variant
                    },
                ),
                if upcoming_count > 0 {
                    Element::from(text(format!("{upcoming_count}")).size(11).color(
                        if state.right_panel == RightPanelMode::Queue {
                            c.primary
                        } else {
                            c.on_surface_variant
                        },
                    ))
                } else {
                    Space::new().width(Length::Fixed(0.0)).into()
                },
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([6, 8])
        .style(ghost_btn(c.clone(), 16.0))
        .on_press(Message::SetRightPanel(
            if state.right_panel == RightPanelMode::Queue {
                RightPanelMode::Closed
            } else {
                RightPanelMode::Queue
            },
        )),
        container(
            text(if upcoming_count > 0 {
                format!("Up Next ({upcoming_count} queued)")
            } else {
                "Queue".into()
            })
            .size(11)
            .color(c.on_surface),
        )
        .padding([4, 8])
        .style(surface_container_style(c.surface_container_highest, 8.0)),
        tooltip::Position::Top,
    ));

    right_tools = right_tools.push(
        button(render_icon(
            Icon::Equalizer,
            18.0,
            if state.eq_enabled {
                c.primary
            } else {
                c.on_surface_variant
            },
        ))
        .padding(7)
        .style(ghost_btn(c.clone(), 16.0))
        .on_press(Message::OpenModal(ModalOverlay::Equalizer)),
    );

    if show_cast {
        right_tools = right_tools.push(
            button(render_icon(
                Icon::Cast,
                18.0,
                if state.active_cast_device.is_some() {
                    c.primary
                } else {
                    c.on_surface_variant
                },
            ))
            .padding(7)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::OpenModal(ModalOverlay::CastPicker)),
        );
    }

    right_tools = right_tools.push(
        button(render_icon(
            if state.volume <= 0.001 {
                Icon::VolumeMute
            } else {
                Icon::VolumeUp
            },
            18.0,
            c.on_surface_variant,
        ))
        .padding(7)
        .style(ghost_btn(c.clone(), 16.0))
        .on_press(Message::ToggleMute),
    );

    right_tools = right_tools.push(
        slider(0.0..=1.0, state.volume, Message::SetVolume)
            .step(0.01f32)
            .width(Length::Fixed(86.0)),
    );

    right_tools = right_tools.push(tooltip(
        button(
            text("LRC")
                .size(11)
                .color(if state.lyrics_window.is_some() {
                    c.primary
                } else {
                    c.on_surface_variant
                }),
        )
        .padding([6, 8])
        .style(ghost_btn(c.clone(), 12.0))
        .on_press(Message::ToggleLyricsOverlay),
        container(text("Floating Desktop Lyrics").size(11).color(c.on_surface))
            .padding([4, 8])
            .style(surface_container_style(c.surface_container_highest, 8.0)),
        tooltip::Position::Top,
    ));

    right_tools = right_tools.push(
        button(render_icon(
            Icon::Miniplayer,
            18.0,
            if state.mini_window.is_some() {
                c.primary
            } else {
                c.on_surface_variant
            },
        ))
        .padding(7)
        .style(ghost_btn(c.clone(), 16.0))
        .on_press(Message::ToggleMiniplayer),
    );

    right_tools = right_tools.push(
        button(render_icon(Icon::Fullscreen, 18.0, c.on_surface_variant))
            .padding(7)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::ToggleFullscreenPlayer),
    );

    let border_top = Border {
        color: c.outline_variant,
        width: 1.0,
        radius: 0.0.into(),
    };
    let bar_bg = c.surface_container_low;
    container(
        column![
            progress_strip,
            row![left_track, transport, right_tools]
                .align_y(Alignment::Center)
                .spacing(12),
        ]
        .spacing(6)
        .padding([6, 16]),
    )
    .width(Length::Fill)
    .height(Length::Fixed(104.0))
    .style(move |_| container::Style {
        background: Some(Background::Color(bar_bg)),
        border: border_top,
        ..Default::default()
    })
    .into()
}

fn view_floating_search_overlay<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Option<Element<'a, Message>> {
    let trimmed = state.search_query.trim();
    let lower = trimmed.to_ascii_lowercase();
    let matching_history: Vec<&String> = state
        .search_history
        .iter()
        .filter(|h| lower.is_empty() || h.to_ascii_lowercase().contains(&lower))
        .take(5)
        .collect();

    if trimmed.is_empty()
        && matching_history.is_empty()
        && state.search_suggestions.is_empty()
        && state.search_suggested_items.is_empty()
    {
        return None;
    }

    let mut list = Column::new().spacing(4);

    if !trimmed.is_empty() {
        list = list.push(
            button(
                row![
                    render_icon(Icon::Search, 16.0, c.primary),
                    Space::new().width(Length::Fixed(10.0)),
                    text(format!("Search \"{trimmed}\""))
                        .size(13)
                        .color(c.primary),
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(ghost_btn(c.clone(), 10.0))
            .on_press(Message::SearchSubmitted),
        );
    }

    for h in matching_history {
        let h_click = h.clone();
        let h_del = h.clone();
        list = list.push(
            row![
                button(
                    row![
                        render_icon(Icon::History, 16.0, c.on_surface_variant),
                        Space::new().width(Length::Fixed(10.0)),
                        text(h).size(13).color(c.on_surface),
                    ]
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([7, 10])
                .style(ghost_btn(c.clone(), 10.0))
                .on_press(Message::OpenSearchSuggestion(h_click)),
                button(render_icon(Icon::Close, 14.0, c.on_surface_variant))
                    .padding(6)
                    .style(ghost_btn(c.clone(), 10.0))
                    .on_press(Message::DeleteSearchHistoryQuery(h_del)),
            ]
            .align_y(Alignment::Center),
        );
    }

    for sug in state.search_suggestions.iter().take(7) {
        let q = sug.clone();
        list = list.push(
            button(
                row![
                    render_icon(Icon::Search, 16.0, c.on_surface_variant),
                    Space::new().width(Length::Fixed(10.0)),
                    text(sug).size(13).color(c.on_surface),
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([7, 10])
            .style(ghost_btn(c.clone(), 10.0))
            .on_press(Message::OpenSearchSuggestion(q)),
        );
    }

    if !state.search_suggested_items.is_empty() {
        list = list.push(Space::new().height(Length::Fixed(4.0)));
        list = list.push(
            container(text("Recommended").size(11).color(c.on_surface_variant)).padding([2, 10]),
        );
        for item in state.search_suggested_items.iter().take(5) {
            let thumb = match item {
                YTItem::Song(s) => state.cover_for_song(s),
                _ => item
                    .thumbnail()
                    .and_then(|u| state.cover_handles.get(u).cloned()),
            };
            let title = item.title().to_string();
            let (subtitle, action) = match item {
                YTItem::Song(s) => {
                    let artists = s
                        .artists
                        .iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let kind = if s.is_video_song() { "Video" } else { "Song" };
                    let sub = if artists.is_empty() {
                        kind.to_string()
                    } else {
                        format!("{kind} · {artists}")
                    };
                    (
                        sub,
                        Message::PlaySongList {
                            songs: vec![s.clone()],
                            start_index: 0,
                            source_title: Some(s.title.clone()),
                            playlist_id: None,
                        },
                    )
                }
                YTItem::Album(a) => (
                    "Album".into(),
                    Message::Navigate(NavDestination::Album {
                        id: a.id.clone(),
                        title: a.title.clone(),
                    }),
                ),
                YTItem::Artist(a) => (
                    "Artist".into(),
                    Message::Navigate(NavDestination::Artist {
                        id: a.id.clone(),
                        name: a.title.clone(),
                    }),
                ),
                YTItem::Playlist(p) => (
                    "Playlist".into(),
                    Message::Navigate(NavDestination::Playlist {
                        id: p.id.clone(),
                        title: p.title.clone(),
                    }),
                ),
                YTItem::Podcast(p) => (
                    "Podcast".into(),
                    Message::Navigate(NavDestination::Podcast {
                        id: p.id.clone(),
                        title: p.title.clone(),
                    }),
                ),
                YTItem::Episode(ep) => (
                    "Episode".into(),
                    Message::PlaySongList {
                        songs: vec![ep.to_song_item()],
                        start_index: 0,
                        source_title: Some(ep.title.clone()),
                        playlist_id: ep.podcast_id.clone(),
                    },
                ),
                YTItem::Browse(b) => (
                    "Browse".into(),
                    Message::Navigate(browse_destination(
                        b.id.clone(),
                        b.title.clone(),
                        b.params.clone(),
                    )),
                ),
            };
            let radius = if matches!(item, YTItem::Artist(_)) {
                19.0
            } else {
                8.0
            };
            list = list.push(
                button(
                    row![
                        cover_art_widget(thumb, 38.0, radius, &title, c),
                        Space::new().width(Length::Fixed(10.0)),
                        column![
                            text(title)
                                .size(13)
                                .wrapping(text::Wrapping::None)
                                .color(c.on_surface),
                            text(subtitle)
                                .size(11)
                                .wrapping(text::Wrapping::None)
                                .color(c.on_surface_variant),
                        ]
                        .spacing(2),
                    ]
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([6, 10])
                .style(ghost_btn(c.clone(), 10.0))
                .on_press(action),
            );
        }
    }

    let bg = c.surface_container_high;
    let border_col = c.outline_variant;
    let card = container(
        scrollable(list)
            .height(Length::Shrink)
            .style(thin_scrollable_style(c.clone())),
    )
    .width(Length::Fixed(520.0))
    .max_height(460.0)
    .padding(8)
    .style(move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_col,
            width: 1.0,
            radius: 16.0.into(),
        },
        ..Default::default()
    });

    Some(
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(iced::Top)
            .padding(Padding {
                top: 50.0,
                right: 24.0,
                bottom: 24.0,
                left: 24.0,
            })
            .into(),
    )
}
