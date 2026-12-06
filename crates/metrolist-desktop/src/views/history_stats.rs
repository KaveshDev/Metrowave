use iced::widget::{Column, Space, button, column, container, mouse_area, row, scrollable, text};
use iced::{Alignment, Element, Length};
use metrolist_innertube::models::{ArtistTiny, SongItem};

use crate::icons::{Icon, render_icon};
use crate::state::{DesktopAppState, Message, NavDestination, StatsRange};
use crate::theme::{
    MetroColors, danger_btn, outlined_card_style, surface_container_style, thin_scrollable_style,
    tonal_btn,
};
use crate::widgets::{cover_art_widget, format_bytes, format_duration_ms, virtual_window_range};

pub fn view_history<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let mut col = Column::new().spacing(14).padding([4, 8]);
    col = col.push(
        row![
            text("Playback History").size(24).color(c.on_background),
            Space::new().width(Length::Fill),
            button(text("Clear Local History").size(12))
                .padding([7, 12])
                .style(danger_btn(c.clone(), 14.0))
                .on_press(Message::ClearLocalHistory),
        ]
        .align_y(Alignment::Center),
    );

    if state.history_rows.is_empty() {
        col = col.push(
            container(
                text("No playback history recorded yet.")
                    .size(14)
                    .color(c.on_surface_variant),
            )
            .padding(20),
        );
    } else {
        const ROW_HEIGHT: f32 = 60.0;
        const ROW_GAP: f32 = 14.0;
        const ROW_STRIDE: f32 = ROW_HEIGHT + ROW_GAP;
        let total = state.history_rows.len();
        let rel_scroll = (state.scroll_offset_for("history:main") - 48.0).max(0.0);
        let (start_idx, end_idx) =
            virtual_window_range(total, ROW_STRIDE, rel_scroll, state.main_viewport_height, 6);
        if start_idx > 0 {
            col = col.push(
                Space::new().height(Length::Fixed((start_idx as f32) * ROW_STRIDE - ROW_GAP)),
            );
        }
        for item in state.history_rows.iter().take(end_idx).skip(start_idx) {
            let thumb = item
                .thumbnail_url
                .as_deref()
                .and_then(|u| state.cover_handles.get(u).cloned());
            let song_item = SongItem {
                id: item.song_id.clone(),
                title: item.title.clone(),
                custom_title: None,
                custom_artist: None,
                thumbnail: item.thumbnail_url.clone(),
                artists: vec![ArtistTiny {
                    id: None,
                    name: item.artists.clone(),
                    thumbnail: None,
                }],
                album: item
                    .album
                    .as_ref()
                    .map(|a| metrolist_innertube::models::AlbumTiny {
                        id: None,
                        name: a.clone(),
                    }),
                duration: item.duration,
                is_explicit: false,
                playlist_set_video_id: None,
                endpoint_params: None,
                library_add_token: None,
                library_remove_token: None,
                music_video_type: None,
                explicitness: None,
                is_unavailable: false,
                is_uploaded: false,
                is_local: false,
                year: None,
                upload_entity_id: None,
                play_count_text: None,
                is_new: false,
                podcast_id: None,
            };
            col = col.push(
                container(
                    row![
                        mouse_area(
                            row![
                                cover_art_widget(thumb, 44.0, 8.0, &item.title, c),
                                Space::new().width(Length::Fixed(12.0)),
                                column![
                                    text(&item.title).size(14).color(c.on_surface),
                                    text(&item.artists).size(12).color(c.on_surface_variant),
                                ]
                                .spacing(2)
                                .width(Length::Fill),
                                text(&item.source).size(11).color(c.on_surface_variant),
                            ]
                            .align_y(Alignment::Center)
                            .width(Length::Fill),
                        )
                        .on_press(Message::PlaySongList {
                            songs: vec![song_item],
                            start_index: 0,
                            source_title: Some("History".into()),
                            playlist_id: None,
                        }),
                        button(render_icon(Icon::Delete, 16.0, c.on_surface_variant))
                            .padding(6)
                            .style(danger_btn(c.clone(), 8.0))
                            .on_press(Message::DeleteHistoryEvent(item.id)),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .padding([8, 10]),
                )
                .height(Length::Fixed(ROW_HEIGHT))
                .style(surface_container_style(c.surface_container_low, 10.0)),
            );
        }
        if end_idx < total {
            let rem = total - end_idx;
            col = col.push(Space::new().height(Length::Fixed(
                ((rem as f32) * ROW_STRIDE - ROW_GAP).max(0.0),
            )));
        }
    }

    scrollable(col)
        .on_scroll(|vp| Message::ScrollChanged {
            key: "history:main".into(),
            offset_y: vp.absolute_offset().y,
            viewport_h: vp.bounds().height,
        })
        .height(Length::Fill)
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_statistics<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let mut col = Column::new().spacing(16).padding([4, 8]);
    let ranges = [
        (StatsRange::Week, "This Week"),
        (StatsRange::Month, "This Month"),
        (StatsRange::Year, "This Year"),
        (StatsRange::AllTime, "All Time"),
    ];

    let mut hdr = row![
        text("Listening Statistics").size(24).color(c.on_background),
        Space::new().width(Length::Fill),
        button(text("Open Wrapped").size(12))
            .padding([6, 14])
            .style(tonal_btn(c.clone(), false, 14.0))
            .on_press(Message::Navigate(NavDestination::Wrapped)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    for (r, label) in ranges {
        hdr = hdr.push(
            button(text(label).size(12))
                .padding([6, 12])
                .style(tonal_btn(c.clone(), state.stats_range == r, 14.0))
                .on_press(Message::SetStatsRange(r)),
        );
    }
    col = col.push(hdr);

    // Summary KPI cards
    let (plays, ms) = state.stats_totals;
    let total_hours = ms as f64 / 3_600_000.0;
    col = col.push(
        row![
            stat_summary_card(c, "Total Plays", &plays.to_string()),
            stat_summary_card(c, "Listening Time", &format!("{total_hours:.1} hrs")),
            stat_summary_card(c, "Top Songs", &state.stats_songs.len().to_string()),
            stat_summary_card(c, "Top Artists", &state.stats_artists.len().to_string()),
        ]
        .spacing(12),
    );

    // Top Songs
    col = col.push(text("Top Tracks").size(17).color(c.on_surface));
    for (i, g) in state.stats_songs.iter().take(12).enumerate() {
        let thumb = g
            .thumbnail_url
            .as_deref()
            .and_then(|u| state.cover_handles.get(u).cloned());
        col = col.push(
            container(
                row![
                    text(format!("#{}", i + 1)).size(13).color(c.primary),
                    cover_art_widget(thumb, 42.0, 8.0, &g.title, c),
                    column![
                        text(&g.title).size(14).color(c.on_surface),
                        text(&g.artists).size(12).color(c.on_surface_variant),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    text(format!(
                        "{} plays | {}",
                        g.play_count,
                        format_duration_ms(g.play_time_ms)
                    ))
                    .size(12)
                    .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .padding([8, 12]),
            )
            .style(surface_container_style(c.surface_container_low, 10.0)),
        );
    }

    // Top Artists
    col = col.push(text("Top Artists").size(17).color(c.on_surface));
    for (i, a) in state.stats_artists.iter().take(10).enumerate() {
        col = col.push(
            container(
                row![
                    text(format!("#{}", i + 1)).size(13).color(c.secondary),
                    text(&a.name)
                        .size(14)
                        .color(c.on_surface)
                        .width(Length::Fill),
                    text(format!(
                        "{} plays | {}",
                        a.play_count,
                        format_duration_ms(a.play_time_ms)
                    ))
                    .size(12)
                    .color(c.on_surface_variant),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .padding([8, 12]),
            )
            .style(surface_container_style(c.surface_container_low, 10.0)),
        );
    }

    scrollable(col)
        .height(Length::Fill)
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_wrapped<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let top_artist = state
        .stats_artists
        .first()
        .map(|a| a.name.as_str())
        .unwrap_or("No data yet");
    let top_song = state
        .stats_songs
        .first()
        .map(|s| s.title.as_str())
        .unwrap_or("No data yet");
    let (plays, ms) = state.stats_totals;

    container(
        column![
            row![
                text("Metrowave Wrapped")
                    .size(28)
                    .color(c.on_primary_container),
                Space::new().width(Length::Fill),
                button(text("Back to Statistics").size(12))
                    .padding([6, 14])
                    .style(tonal_btn(c.clone(), false, 14.0))
                    .on_press(Message::Navigate(NavDestination::Statistics)),
            ]
            .align_y(Alignment::Center),
            Space::new().height(Length::Fixed(18.0)),
            text(format!("{plays} total tracks played"))
                .size(20)
                .color(c.on_primary_container),
            text(format!(
                "Total listening duration: {}",
                format_duration_ms(ms)
            ))
            .size(15)
            .color(c.on_primary_container),
            Space::new().height(Length::Fixed(14.0)),
            container(
                column![
                    text("Top Artist").size(12).color(c.on_surface_variant),
                    text(top_artist).size(22).color(c.primary),
                    Space::new().height(Length::Fixed(10.0)),
                    text("Top Track").size(12).color(c.on_surface_variant),
                    text(top_song).size(20).color(c.secondary),
                ]
                .spacing(4)
                .padding(20),
            )
            .width(Length::Fill)
            .style(surface_container_style(c.surface, 16.0)),
        ]
        .padding(24),
    )
    .width(Length::Fill)
    .style(outlined_card_style(c.primary_container, c.primary, 24.0))
    .into()
}

pub fn view_downloads<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let mut col = Column::new().spacing(14).padding([4, 8]);
    let total_size: u64 = state
        .downloaded_entries
        .iter()
        .map(|e| e.file_size.max(0) as u64)
        .sum();
    let cache_size = state.ctrl.song_cache.total_bytes().unwrap_or(0).max(0) as u64;

    col = col.push(
        row![
            column![
                text("Offline Downloads").size(24).color(c.on_background),
                text(format!(
                    "{} downloaded ({}) | Audio cache: {}",
                    state.downloaded_entries.len(),
                    format_bytes(total_size),
                    format_bytes(cache_size)
                ))
                .size(13)
                .color(c.on_surface_variant),
            ]
            .spacing(4),
            Space::new().width(Length::Fill),
            button(text("Clear Audio Cache").size(12))
                .padding([7, 12])
                .style(tonal_btn(c.clone(), false, 14.0))
                .on_press(Message::ClearSongCache),
        ]
        .align_y(Alignment::Center),
    );

    if state.downloaded_entries.is_empty() {
        col = col.push(
            container(
                text("No songs downloaded for offline playback yet.")
                    .size(14)
                    .color(c.on_surface_variant),
            )
            .padding(20),
        );
    } else {
        for entry in &state.downloaded_entries {
            let sid = entry.song_id.clone();
            let thumb = entry
                .thumbnail_url
                .as_deref()
                .and_then(|u| state.cover_handles.get(u).cloned());
            col = col.push(
                container(
                    row![
                        cover_art_widget(thumb, 44.0, 8.0, &entry.title, c),
                        Space::new().width(Length::Fixed(12.0)),
                        column![
                            text(&entry.title).size(14).color(c.on_surface),
                            text(format!(
                                "{} | {}",
                                entry.artist,
                                format_bytes(entry.file_size.max(0) as u64)
                            ))
                            .size(12)
                            .color(c.on_surface_variant),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        button(render_icon(Icon::Delete, 16.0, c.on_surface_variant))
                            .padding(6)
                            .style(danger_btn(c.clone(), 8.0))
                            .on_press(Message::RemoveDownload(sid)),
                    ]
                    .align_y(Alignment::Center)
                    .padding([8, 12]),
                )
                .style(surface_container_style(c.surface_container_low, 10.0)),
            );
        }
    }

    scrollable(col)
        .height(Length::Fill)
        .style(thin_scrollable_style(c.clone()))
        .into()
}

fn stat_summary_card<'a>(c: &MetroColors, label: &'a str, value: &str) -> Element<'a, Message> {
    container(
        column![
            text(label).size(12).color(c.on_surface_variant),
            text(value.to_string()).size(20).color(c.primary),
        ]
        .spacing(4)
        .padding(14),
    )
    .width(Length::FillPortion(1))
    .style(outlined_card_style(
        c.surface_container_low,
        c.outline_variant,
        14.0,
    ))
    .into()
}
