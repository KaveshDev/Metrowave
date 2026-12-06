use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::{Alignment, Background, Border, Color, Element, Length};
use metrolist_settings::keys::{
    LYRICS_OVERLAY_CLICK_THROUGH, LYRICS_OVERLAY_FONT_SCALE, LYRICS_OVERLAY_OPACITY,
};

use crate::icons::{Icon, render_icon};
use crate::state::{DesktopAppState, Message};
use crate::theme::{MetroColors, ghost_btn, mix_color};

/// Always-on-top translucent Desktop Lyrics overlay window.
/// Renders zero-latency synced lyric line + upcoming preview without continuous timers when paused.
pub fn view_lyrics_overlay_window<'a>(state: &'a DesktopAppState) -> Element<'a, Message> {
    let c = MetroColors::from(&state.active_scheme);
    let opacity = state
        .ctrl
        .settings
        .get_f32(LYRICS_OVERLAY_OPACITY, 0.84)
        .clamp(0.25, 0.98);
    let scale = state
        .ctrl
        .settings
        .get_f32(LYRICS_OVERLAY_FONT_SCALE, 1.0)
        .clamp(0.75, 1.75);
    let click_through = state
        .ctrl
        .settings
        .get_bool(LYRICS_OVERLAY_CLICK_THROUGH, false);

    let offset_ms = i64::from(
        state
            .ctrl
            .settings
            .get_i32(metrolist_settings::keys::GLOBAL_LYRICS_OFFSET_MS, 0),
    );
    let pos_ms = state.telemetry.position_ms + offset_ms;

    let (active_line, next_line) = if state.parsed_lyrics.is_empty() {
        let song_title = state
            .current_song()
            .map(|s| s.title.as_str())
            .unwrap_or("No track playing");
        (
            if state.lyrics_loading {
                "Fetching synced lyrics...".to_string()
            } else {
                song_title.to_string()
            },
            if state.current_song().is_some() && !state.lyrics_loading {
                "No synced lyrics available for this track".to_string()
            } else {
                "Play a track to display live synced lyrics".to_string()
            },
        )
    } else {
        let active_idx = state
            .parsed_lyrics
            .iter()
            .rposition(|l| pos_ms >= l.time)
            .unwrap_or(0);
        let cur = state
            .parsed_lyrics
            .get(active_idx)
            .map(|l| l.text.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("...")
            .to_string();
        let nxt = state
            .parsed_lyrics
            .get(active_idx + 1)
            .map(|l| l.text.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("")
            .to_string();
        (cur, nxt)
    };

    let song_label = state
        .current_song()
        .map(|s| s.title.as_str())
        .unwrap_or("Desktop Lyrics");

    let header = mouse_area(
        row![
            container(
                Space::new()
                    .width(Length::Fixed(7.0))
                    .height(Length::Fixed(7.0))
            )
            .style({
                let dot = if state.telemetry.is_playing {
                    c.primary
                } else {
                    c.on_surface_variant
                };
                move |_| container::Style {
                    background: Some(Background::Color(dot)),
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            }),
            text(crate::widgets::ellipsize(song_label, 38))
                .size(11)
                .color(c.on_surface_variant),
            Space::new().width(Length::Fill),
            button(render_icon(
                if click_through {
                    Icon::Lock
                } else {
                    Icon::LockOpen
                },
                14.0,
                if click_through {
                    c.primary
                } else {
                    c.on_surface_variant
                },
            ))
            .padding(4)
            .style(ghost_btn(c.clone(), 8.0))
            .on_press(Message::SetLyricsClickThrough(!click_through)),
            button(render_icon(Icon::Close, 14.0, c.on_surface))
                .padding(4)
                .style(ghost_btn(c.clone(), 8.0))
                .on_press(Message::ToggleLyricsOverlay),
        ]
        .spacing(7)
        .align_y(Alignment::Center)
        .padding([6, 12]),
    )
    .interaction(iced::mouse::Interaction::Grab)
    .on_press(Message::DragLyricsWindow);

    let bg_color = Color {
        a: opacity,
        ..mix_color(c.surface_container_lowest, c.surface_container, 0.45)
    };
    let border_color = Color {
        a: 0.42,
        ..c.outline_variant
    };
    let active_fg = mix_color(c.on_surface, c.primary, 0.25);

    let body = column![
        header,
        column![
            text(active_line)
                .size((19.0 * scale).round())
                .color(active_fg)
                .align_x(Alignment::Center),
            if next_line.is_empty() {
                Element::from(Space::new().height(Length::Fixed(0.0)))
            } else {
                Element::from(
                    text(next_line)
                        .size((13.0 * scale).round())
                        .color(Color {
                            a: 0.78,
                            ..c.on_surface_variant
                        })
                        .align_x(Alignment::Center),
                )
            },
        ]
        .spacing(5)
        .padding(iced::Padding {
            top: 2.0,
            right: 16.0,
            bottom: 12.0,
            left: 16.0,
        })
        .width(Length::Fill)
        .align_x(Alignment::Center),
    ]
    .width(Length::Fill);

    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg_color)),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 16.0.into(),
            },
            ..Default::default()
        })
        .into()
}
