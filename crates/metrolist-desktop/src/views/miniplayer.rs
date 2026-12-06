use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::{Alignment, Color, Element, Length};
use metrolist_settings::{MiniPlayerType, SliderStyle};

use crate::icons::{Icon, render_icon};
use crate::state::{DesktopAppState, Message};
use crate::theme::{
    MetroColors, expressive_play_btn, ghost_btn, surface_container_style, tonal_btn,
};
use crate::widgets::{
    SeekSliderWidget, cover_art_widget, loading_spinner, seek_slider, spectrum_visualizer_widget,
};

pub fn view_miniplayer_window<'a>(state: &'a DesktopAppState) -> Element<'a, Message> {
    let c = MetroColors::from(&state.active_scheme);
    let mini_type = state.ctrl.settings.mini_player_type();
    let song = state.current_song();
    let title = song
        .and_then(|s| {
            s.custom_title
                .as_deref()
                .filter(|t| !t.is_empty())
                .or(Some(&s.title))
        })
        .unwrap_or("Metrowave Miniplayer");
    let artist = song
        .map(|s| {
            s.artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let thumb = song.and_then(|s| state.cover_for_song(s));

    let top_strip = mouse_area(
        row![
            text(match mini_type {
                MiniPlayerType::VINTAGE => "Miniplayer (Vintage)",
                MiniPlayerType::EXPRESSIVE => "Miniplayer (Expressive)",
                MiniPlayerType::MODERN => "Miniplayer",
            })
            .size(11)
            .color(c.on_surface_variant),
            Space::new().width(Length::Fill),
            button(render_icon(Icon::Fullscreen, 15.0, c.on_surface_variant))
                .padding(4)
                .style(ghost_btn(c.clone(), 8.0))
                .on_press(Message::ToggleMiniplayerFocusMode),
            button(render_icon(Icon::Home, 15.0, c.on_surface_variant))
                .padding(4)
                .style(ghost_btn(c.clone(), 8.0))
                .on_press(Message::FocusMainFromMiniplayer),
            button(render_icon(Icon::Close, 15.0, c.on_surface))
                .padding(4)
                .style(ghost_btn(c.clone(), 8.0))
                .on_press(Message::CloseMiniplayer),
        ]
        .align_y(Alignment::Center)
        .padding([4, 8]),
    )
    .on_press(Message::DragMiniWindow);

    if state.miniplayer_focus_mode {
        return container(
            column![
                top_strip,
                container(cover_art_widget(thumb, 180.0, 22.0, title, &c))
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
                text(title).size(14).color(c.on_surface),
                row![
                    button(render_icon(Icon::SkipPrevious, 20.0, c.on_surface))
                        .padding(8)
                        .style(tonal_btn(c.clone(), false, 18.0))
                        .on_press(Message::PreviousTrack),
                    button(if state.stream_loading {
                        loading_spinner(20.0, c.on_primary, state.spin_phase)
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
                    })
                    .padding(10)
                    .style(expressive_play_btn(c.clone(), state.play_morph_anim, 22.0))
                    .on_press(Message::PlayPause),
                    button(render_icon(Icon::SkipNext, 20.0, c.on_surface))
                        .padding(8)
                        .style(tonal_btn(c.clone(), false, 18.0))
                        .on_press(Message::NextTrack),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            ]
            .spacing(8)
            .align_x(Alignment::Center)
            .padding(8),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(surface_container_style(c.surface_container, 18.0))
        .into();
    }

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

    let active_lyric = state
        .parsed_lyrics
        .iter()
        .rfind(|l| pos_ms >= l.time)
        .map(|l| l.text.as_str())
        .unwrap_or("");

    let art_radius = match mini_type {
        MiniPlayerType::VINTAGE => 6.0,
        MiniPlayerType::EXPRESSIVE => 24.0,
        MiniPlayerType::MODERN => 12.0,
    };

    let surface_bg = if mini_type == MiniPlayerType::VINTAGE {
        c.surface_container_highest
    } else {
        c.surface_container
    };

    let liked = song.is_some_and(|s| {
        state
            .lib_songs
            .iter()
            .any(|db_s| db_s.song.id == s.id && db_s.song.liked)
    });

    container(
        column![
            top_strip,
            row![
                cover_art_widget(thumb, 72.0, art_radius, title, &c),
                Space::new().width(Length::Fixed(12.0)),
                column![
                    text(title).size(15).color(c.on_surface),
                    text(artist).size(12).color(c.on_surface_variant),
                    if !active_lyric.is_empty() {
                        Element::from(text(active_lyric).size(12).color(c.primary))
                    } else {
                        Space::new().into()
                    },
                ]
                .spacing(3)
                .width(Length::Fill),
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
                        .padding(6)
                        .style(ghost_btn(c.clone(), 16.0))
                        .on_press(Message::ToggleLikeSong(s.clone())),
                    )
                } else {
                    Space::new().into()
                },
            ]
            .align_y(Alignment::Center)
            .padding([0, 12]),
            container(seek_slider(SeekSliderWidget {
                progress: frac,
                style: if mini_type == MiniPlayerType::EXPRESSIVE {
                    SliderStyle::WAVY
                } else {
                    SliderStyle::SLIM
                },
                thickness: 3.5,
                phase_radians: state.slider_phase,
                wave_amplitude: state.wave_amplitude_anim,
                active_color: c.primary,
                track_color: Color {
                    a: 0.25,
                    ..c.on_surface_variant
                },
                on_seek: Message::SeekFraction,
            }))
            .padding([0, 12]),
            if state
                .ctrl
                .settings
                .get_bool(metrolist_settings::keys::SHOW_SPECTRUM_VISUALIZER, true)
            {
                Element::from(
                    container(spectrum_visualizer_widget(
                        state.telemetry.spectrum_levels,
                        Length::Fill,
                        22.0,
                        c.primary,
                        c.tertiary,
                    ))
                    .padding([0, 14]),
                )
            } else {
                Space::new().into()
            },
            row![
                button(render_icon(
                    Icon::Shuffle,
                    16.0,
                    if state.is_shuffled {
                        c.primary
                    } else {
                        c.on_surface_variant
                    },
                ))
                .padding(6)
                .style(ghost_btn(c.clone(), 12.0))
                .on_press(Message::ToggleShuffle),
                Space::new().width(Length::Fill),
                button(render_icon(Icon::SkipPrevious, 20.0, c.on_surface))
                    .padding(7)
                    .style(tonal_btn(c.clone(), false, 16.0))
                    .on_press(Message::PreviousTrack),
                button(if state.stream_loading {
                    loading_spinner(20.0, c.on_primary, state.spin_phase)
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
                })
                .padding(9)
                .style(expressive_play_btn(c.clone(), state.play_morph_anim, 20.0))
                .on_press(Message::PlayPause),
                button(render_icon(Icon::SkipNext, 20.0, c.on_surface))
                    .padding(7)
                    .style(tonal_btn(c.clone(), false, 16.0))
                    .on_press(Message::NextTrack),
                Space::new().width(Length::Fill),
                button(render_icon(
                    Icon::Repeat,
                    16.0,
                    if state.repeat_mode != metrolist_settings::RepeatMode::OFF {
                        c.primary
                    } else {
                        c.on_surface_variant
                    },
                ))
                .padding(6)
                .style(ghost_btn(c.clone(), 12.0))
                .on_press(Message::CycleRepeat),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .padding([4, 14]),
        ]
        .spacing(6),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(surface_container_style(surface_bg, 16.0))
    .into()
}
