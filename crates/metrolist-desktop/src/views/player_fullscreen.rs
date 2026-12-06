use iced::widget::{
    Column, Space, button, column, container, image, mouse_area, row, scrollable, stack, text,
};
use iced::{Alignment, Background, Color, Element, Length};
use metrolist_settings::{PlayerBackgroundStyle, RepeatMode, SliderStyle};

use crate::icons::{Icon, render_icon};
use crate::shader_bg::{ArtworkShaderProgram, liquid_artwork_shader};
use crate::state::{DesktopAppState, Message, ModalOverlay, RightPanelMode};
use crate::theme::{
    MetroColors, danger_btn, expressive_play_btn, ghost_btn, surface_container_style,
    thin_scrollable_style, tonal_btn,
};
use crate::widgets::{
    SeekSliderWidget, cover_art_widget, equalizer_bars_widget, format_duration_ms,
    loading_indicator_row, loading_spinner, seek_slider, spectrum_visualizer_widget,
};

pub fn view_fullscreen_player<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let bg_style = state.ctrl.settings.player_background_style();
    let background: Element<'a, Message> = match bg_style {
        PlayerBackgroundStyle::SOLID => container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(surface_container_style(c.surface_container, 0.0))
            .into(),
        PlayerBackgroundStyle::GRADIENT | PlayerBackgroundStyle::ANIMATED_GRADIENT => {
            if !state.software_renderer && state.current_preblurred.is_some() {
                liquid_artwork_shader(ArtworkShaderProgram {
                    current: state.current_preblurred.clone(),
                    previous: state.previous_preblurred.clone(),
                    elapsed_secs: state.elapsed_secs,
                    crossfade: state.artwork_crossfade,
                    liquid_mode: bg_style == PlayerBackgroundStyle::ANIMATED_GRADIENT,
                    scrim_alpha: 0.56,
                    mirror_seam: 0.0,
                    mirror_fade_start: 0.0,
                    fallback_rgb: [
                        c.primary_container.r,
                        c.primary_container.g,
                        c.primary_container.b,
                        1.0,
                    ],
                })
            } else {
                let pc = c.primary_container;
                let sc = c.secondary_container;
                let phase = if bg_style == PlayerBackgroundStyle::ANIMATED_GRADIENT {
                    0.5 + 0.5 * (state.elapsed_secs * 0.45).sin()
                } else {
                    0.25
                };
                let r = (pc.r * (0.42 + 0.14 * phase) + sc.r * 0.16).clamp(0.0, 1.0);
                let g = (pc.g * (0.42 + 0.14 * phase) + sc.g * 0.16).clamp(0.0, 1.0);
                let b = (pc.b * (0.42 + 0.14 * phase) + sc.b * 0.16).clamp(0.0, 1.0);
                container(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color::from_rgb(r, g, b))),
                        ..Default::default()
                    })
                    .into()
            }
        }
        PlayerBackgroundStyle::BLURRED_ARTWORK | PlayerBackgroundStyle::LIQUID => {
            if state.software_renderer {
                if let Some(ref h) = state.current_preblurred_img {
                    stack![
                        image(h.clone())
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .content_fit(iced::ContentFit::Cover),
                        container(Space::new())
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .style(|_| container::Style {
                                background: Some(Background::Color(Color {
                                    a: 0.45,
                                    r: 0.0,
                                    g: 0.0,
                                    b: 0.0,
                                })),
                                ..Default::default()
                            }),
                    ]
                    .into()
                } else {
                    container(Space::new())
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(surface_container_style(c.primary_container, 0.0))
                        .into()
                }
            } else {
                liquid_artwork_shader(ArtworkShaderProgram {
                    current: state.current_preblurred.clone(),
                    previous: state.previous_preblurred.clone(),
                    elapsed_secs: state.elapsed_secs,
                    crossfade: state.artwork_crossfade,
                    liquid_mode: bg_style == PlayerBackgroundStyle::LIQUID,
                    scrim_alpha: 0.45,
                    mirror_seam: 0.0,
                    mirror_fade_start: 0.0,
                    fallback_rgb: [c.surface.r, c.surface.g, c.surface.b, 1.0],
                })
            }
        }
    };

    let fg = if bg_style == PlayerBackgroundStyle::SOLID {
        c.on_surface
    } else {
        Color::WHITE
    };
    let fg_muted = Color { a: 0.72, ..fg };

    let song = state.current_song();
    let title = song
        .and_then(|s| {
            s.custom_title
                .as_deref()
                .filter(|t| !t.is_empty())
                .or(Some(&s.title))
        })
        .unwrap_or("Nothing Playing");
    let artist = song
        .map(|s| {
            s.custom_artist
                .as_deref()
                .filter(|a| !a.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    s.artists
                        .iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
        })
        .unwrap_or_default();

    let thumb = song.and_then(|s| state.cover_for_song(s));

    let top_controls = row![
        button(render_icon(Icon::Back, 20.0, fg))
            .padding(8)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::ToggleFullscreenPlayer),
        Space::new().width(Length::Fill),
        button(
            row![
                render_icon(Icon::Lyrics, 16.0, fg),
                text("Lyrics").size(12).color(fg),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(tonal_btn(
            c.clone(),
            state.right_panel == RightPanelMode::Lyrics,
            16.0,
        ))
        .on_press(Message::SetRightPanel(
            if state.right_panel == RightPanelMode::Lyrics {
                RightPanelMode::Closed
            } else {
                RightPanelMode::Lyrics
            }
        )),
        button(
            row![
                render_icon(Icon::Queue, 16.0, fg),
                text("Queue").size(12).color(fg),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(tonal_btn(
            c.clone(),
            state.right_panel == RightPanelMode::Queue,
            16.0,
        ))
        .on_press(Message::SetRightPanel(
            if state.right_panel == RightPanelMode::Queue {
                RightPanelMode::Closed
            } else {
                RightPanelMode::Queue
            }
        )),
        button(render_icon(Icon::Tune, 18.0, fg))
            .padding(8)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::OpenModal(ModalOverlay::TempoPitch)),
        button(render_icon(Icon::Equalizer, 18.0, fg))
            .padding(8)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::OpenModal(ModalOverlay::Equalizer)),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .padding([12, 20]);

    let media_display: Element<'a, Message> = if state.video_mode_active
        && let Some(ref vframe) = state.video_frame
    {
        container(
            image(vframe.clone())
                .width(Length::Fixed(480.0))
                .height(Length::Fixed(270.0))
                .content_fit(iced::ContentFit::Contain),
        )
        .clip(true)
        .style(surface_container_style(Color::BLACK, 16.0))
        .into()
    } else {
        cover_art_widget(thumb, 310.0, 20.0, title, c)
    };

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

    let left_player_pane = column![
        media_display,
        Space::new().height(Length::Fixed(18.0)),
        text(title).size(24).color(fg),
        text(artist).size(15).color(fg_muted),
        if state
            .ctrl
            .settings
            .get_bool(metrolist_settings::keys::SHOW_SPECTRUM_VISUALIZER, true)
        {
            Element::from(
                container(spectrum_visualizer_widget(
                    state.telemetry.spectrum_levels,
                    Length::Fixed(340.0),
                    36.0,
                    c.primary,
                    fg,
                ))
                .padding(iced::Padding {
                    top: 10.0,
                    right: 0.0,
                    bottom: 2.0,
                    left: 0.0,
                }),
            )
        } else {
            Space::new().height(Length::Fixed(14.0)).into()
        },
        container(
            column![
                seek_slider(SeekSliderWidget {
                    progress: frac,
                    style: slider_style,
                    thickness: 5.0,
                    phase_radians: state.slider_phase,
                    wave_amplitude: state.wave_amplitude_anim,
                    active_color: fg,
                    track_color: Color { a: 0.28, ..fg },
                    on_seek: Message::SeekFraction,
                }),
                row![
                    text(format_duration_ms(pos_ms)).size(12).color(fg_muted),
                    Space::new().width(Length::Fill),
                    text(format_duration_ms(dur_ms)).size(12).color(fg_muted),
                ],
            ]
            .spacing(4),
        )
        .max_width(440.0),
        Space::new().height(Length::Fixed(10.0)),
        row![
            button(render_icon(
                Icon::Shuffle,
                20.0,
                if state.is_shuffled {
                    c.primary
                } else {
                    fg_muted
                },
            ))
            .padding(10)
            .style(ghost_btn(c.clone(), 20.0))
            .on_press(Message::ToggleShuffle),
            button(render_icon(Icon::SkipPrevious, 28.0, fg))
                .padding(10)
                .style(ghost_btn(c.clone(), 22.0))
                .on_press(Message::PreviousTrack),
            button(if state.stream_loading {
                loading_spinner(28.0, c.on_primary, state.spin_phase)
            } else {
                render_icon(
                    if state.telemetry.is_playing {
                        Icon::Pause
                    } else {
                        Icon::Play
                    },
                    30.0,
                    c.on_primary,
                )
                .into()
            })
            .padding(14)
            .style(expressive_play_btn(c.clone(), state.play_morph_anim, 28.0))
            .on_press(Message::PlayPause),
            button(render_icon(Icon::SkipNext, 28.0, fg))
                .padding(10)
                .style(ghost_btn(c.clone(), 22.0))
                .on_press(Message::NextTrack),
            button(render_icon(
                if state.repeat_mode == RepeatMode::ONE {
                    Icon::RepeatOne
                } else {
                    Icon::Repeat
                },
                20.0,
                if state.repeat_mode != RepeatMode::OFF {
                    c.primary
                } else {
                    fg_muted
                },
            ))
            .padding(10)
            .style(ghost_btn(c.clone(), 20.0))
            .on_press(Message::CycleRepeat),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        Space::new().height(Length::Fixed(8.0)),
        row![
            button(text("Sleep Timer").size(12).color(fg))
                .padding([6, 12])
                .style(ghost_btn(c.clone(), 12.0))
                .on_press(Message::OpenModal(ModalOverlay::SleepTimer)),
            button(text("Video").size(12).color(if state.video_mode_active {
                c.primary
            } else {
                fg
            }))
            .padding([6, 12])
            .style(ghost_btn(c.clone(), 12.0))
            .on_press(Message::ToggleVideoMode),
            button(text("Miniplayer").size(12).color(fg))
                .padding([6, 12])
                .style(ghost_btn(c.clone(), 12.0))
                .on_press(Message::ToggleMiniplayer),
        ]
        .spacing(10),
    ]
    .width(Length::FillPortion(5))
    .align_x(Alignment::Center)
    .padding(20);

    let split_body: Element<'a, Message> = match state.right_panel {
        RightPanelMode::Closed => container(left_player_pane)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into(),
        RightPanelMode::Queue => row![
            container(left_player_pane)
                .width(Length::FillPortion(5))
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
            container(view_queue_list_content(state, c, fg, fg_muted))
                .width(Length::FillPortion(4))
                .height(Length::Fill)
                .padding(16),
        ]
        .into(),
        RightPanelMode::Lyrics => row![
            container(left_player_pane)
                .width(Length::FillPortion(5))
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
            container(view_lyrics_content(state, c, fg, fg_muted))
                .width(Length::FillPortion(4))
                .height(Length::Fill)
                .padding(16),
        ]
        .into(),
    };

    let fg_layer = column![top_controls, split_body].height(Length::Fill);
    stack![background, fg_layer]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

pub fn view_queue_side_sheet<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    container(view_queue_list_content(
        state,
        c,
        c.on_surface,
        c.on_surface_variant,
    ))
    .width(Length::Fixed(340.0))
    .height(Length::Fill)
    .padding(12)
    .style(surface_container_style(c.surface_container_low, 0.0))
    .into()
}

pub fn view_lyrics_side_sheet<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    container(view_lyrics_content(
        state,
        c,
        c.on_surface,
        c.on_surface_variant,
    ))
    .width(Length::Fixed(360.0))
    .height(Length::Fill)
    .padding(12)
    .style(surface_container_style(c.surface_container_low, 0.0))
    .into()
}

fn view_queue_list_content<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    fg: Color,
    fg_muted: Color,
) -> Element<'a, Message> {
    let header = row![
        text(format!("Queue ({})", state.queue_entries.len()))
            .size(16)
            .color(fg),
        Space::new().width(Length::Fill),
        button(render_icon(
            if state.queue_locked {
                Icon::Lock
            } else {
                Icon::LockOpen
            },
            16.0,
            if state.queue_locked {
                c.primary
            } else {
                fg_muted
            },
        ))
        .padding(6)
        .style(ghost_btn(c.clone(), 8.0))
        .on_press(Message::ToggleQueueLock),
        button(text("Clear").size(12).color(fg_muted))
            .padding([4, 8])
            .style(danger_btn(c.clone(), 8.0))
            .on_press(Message::ClearQueue),
    ]
    .align_y(Alignment::Center);

    let mut list = Column::new().spacing(6);
    for (idx, entry) in state.queue_entries.iter().enumerate() {
        let active = state.current_queue_idx == Some(idx);
        let artists = entry
            .song
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let thumb = state.cover_for_song(&entry.song);
        let q_lead: Element<'a, Message> =
            if active && (state.telemetry.is_playing || state.stream_loading) {
                if state.stream_loading {
                    loading_spinner(16.0, c.primary, state.spin_phase)
                } else {
                    equalizer_bars_widget(
                        16.0,
                        c.primary,
                        state.spin_phase,
                        state.telemetry.is_playing,
                    )
                }
            } else {
                cover_art_widget(thumb, 38.0, 6.0, &entry.song.title, c)
            };
        list = list.push(
            container(
                row![
                    mouse_area(
                        row![
                            q_lead,
                            Space::new().width(Length::Fixed(8.0)),
                            container(
                                column![
                                    text(crate::widgets::ellipsize(&entry.song.title, 34))
                                        .size(13)
                                        .wrapping(text::Wrapping::None)
                                        .color(if active { c.primary } else { fg }),
                                    text(crate::widgets::ellipsize(&artists, 36))
                                        .size(11)
                                        .wrapping(text::Wrapping::None)
                                        .color(fg_muted),
                                ]
                                .spacing(2)
                                .width(Length::Fill),
                            )
                            .width(Length::Fill)
                            .clip(true),
                        ]
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                    )
                    .interaction(iced::mouse::Interaction::Pointer)
                    .on_press(Message::JumpToQueueIndex(idx)),
                    button(text("^").size(11).color(fg_muted))
                        .padding([3, 6])
                        .style(ghost_btn(c.clone(), 6.0))
                        .on_press_maybe((idx > 0).then(|| Message::MoveQueueItem(idx, idx - 1)),),
                    button(text("v").size(11).color(fg_muted))
                        .padding([3, 6])
                        .style(ghost_btn(c.clone(), 6.0))
                        .on_press_maybe(
                            (idx + 1 < state.queue_entries.len())
                                .then(|| Message::MoveQueueItem(idx, idx + 1)),
                        ),
                    button(render_icon(Icon::Close, 14.0, fg_muted))
                        .padding(4)
                        .style(danger_btn(c.clone(), 6.0))
                        .on_press(Message::RemoveQueueIndex(idx)),
                ]
                .align_y(Alignment::Center)
                .padding([6, 8]),
            )
            .style(surface_container_style(
                if active {
                    Color {
                        a: 0.24,
                        ..c.primary
                    }
                } else {
                    Color { a: 0.08, ..fg }
                },
                10.0,
            )),
        );
    }

    column![
        header,
        Space::new().height(Length::Fixed(8.0)),
        scrollable(list)
            .height(Length::Fill)
            .style(thin_scrollable_style(c.clone())),
    ]
    .height(Length::Fill)
    .into()
}

fn view_lyrics_content<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    fg: Color,
    fg_muted: Color,
) -> Element<'a, Message> {
    let offset_ms = state
        .current_lyrics
        .as_ref()
        .map(|l| l.offset_ms)
        .unwrap_or(0);
    let provider_lbl = state
        .current_lyrics
        .as_ref()
        .map(|l| l.provider.as_str())
        .unwrap_or("None");

    let header = row![
        column![
            text("Lyrics").size(16).color(fg),
            text(format!("Provider: {provider_lbl} | Offset: {offset_ms} ms"))
                .size(11)
                .color(fg_muted),
        ],
        Space::new().width(Length::Fill),
        button(text("-50ms").size(11).color(fg))
            .padding([4, 7])
            .style(tonal_btn(c.clone(), false, 8.0))
            .on_press(Message::AdjustLyricsOffset(-50)),
        button(text("+50ms").size(11).color(fg))
            .padding([4, 7])
            .style(tonal_btn(c.clone(), false, 8.0))
            .on_press(Message::AdjustLyricsOffset(50)),
        button(text("Translate").size(11).color(fg))
            .padding([4, 8])
            .style(tonal_btn(c.clone(), false, 8.0))
            .on_press(Message::RequestTranslateLyrics),
        button(render_icon(Icon::Refresh, 15.0, fg_muted))
            .padding(5)
            .style(ghost_btn(c.clone(), 8.0))
            .on_press(Message::RefreshLyrics),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let pos_ms = state.telemetry.position_ms + i64::from(offset_ms);
    let active_idx = state
        .parsed_lyrics
        .iter()
        .enumerate()
        .rfind(|(_, l)| pos_ms >= l.time)
        .map(|(i, _)| i);

    let mut body = Column::new().spacing(10).padding([8, 4]);
    if state.lyrics_loading {
        body = body.push(loading_indicator_row(
            c,
            "Fetching synced lyrics...",
            state.spin_phase,
        ));
    } else if state.parsed_lyrics.is_empty() {
        body = body.push(
            text("No lyrics available for this track.")
                .size(14)
                .color(fg_muted),
        );
    } else {
        for (i, line) in state.parsed_lyrics.iter().enumerate() {
            let is_active = active_idx == Some(i);
            let line_color = if is_active { c.primary } else { fg_muted };
            let mut lcol = Column::new().spacing(2);
            lcol = lcol.push(
                text(&line.text)
                    .size(if is_active { 19 } else { 15 })
                    .color(if is_active { fg } else { line_color }),
            );
            if let Some(ref rom) = line.romanized_text
                && !rom.trim().is_empty()
            {
                lcol = lcol.push(text(rom).size(12).color(fg_muted));
            }
            if let Some(tr) = state
                .translated_lyrics_lines
                .get(i)
                .or(line.translated_text.as_ref())
                && !tr.trim().is_empty()
            {
                lcol = lcol.push(text(tr).size(12).color(c.secondary));
            }
            body = body.push(
                mouse_area(container(lcol).width(Length::Fill).padding([6, 8]).style(
                    surface_container_style(
                        if is_active {
                            Color {
                                a: 0.16,
                                ..c.primary
                            }
                        } else {
                            Color::TRANSPARENT
                        },
                        8.0,
                    ),
                ))
                .on_press(Message::SeekToMs(line.time)),
            );
        }
    }

    column![
        header,
        Space::new().height(Length::Fixed(8.0)),
        scrollable(body)
            .height(Length::Fill)
            .style(thin_scrollable_style(c.clone())),
    ]
    .height(Length::Fill)
    .into()
}
