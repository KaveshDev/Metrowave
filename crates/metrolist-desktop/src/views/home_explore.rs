use iced::widget::{
    Column, Row, Space, button, column, container, mouse_area, row, scrollable, text,
};
use iced::{Alignment, Background, Border, Color, Element, Length};
use metrolist_core::{AppController, apply_artist_alias};
use metrolist_innertube::models::{BrowseItem, HomeSection, SearchFilter, SongItem, YTItem};

use crate::icons::{Icon, render_icon};
use crate::state::{DesktopAppState, Message, ModalOverlay, NavDestination, browse_destination};
use crate::theme::{
    MetroColors, ghost_btn, list_row_btn, mix_color, outlined_card_style, surface_container_style,
    thin_scrollable_style, tonal_btn,
};
use crate::widgets::{
    cover_art_widget, ellipsize, format_duration_secs, hover_card, loading_indicator_row,
    pill_badge, smooth_cubic_out, virtual_window_range,
};

pub fn view_home<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let mut col = Column::new().spacing(18).padding([4, 8]);

    // Header + Chips
    let mut header_row = Row::new().spacing(8).align_y(Alignment::Center);
    header_row = header_row.push(text("Home").size(24).color(c.on_background));
    header_row = header_row.push(Space::new().width(Length::Fill));
    header_row = header_row.push(
        button(
            row![
                render_icon(Icon::Refresh, 16.0, c.on_secondary_container),
                text("Refresh").size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(tonal_btn(c.clone(), false, 18.0))
        .on_press(Message::HomeChipSelected(None, None)),
    );
    col = col.push(header_row);

    // Mood / Activity Filter Chips
    if let Some(ref home) = state.home_page
        && !home.chips.is_empty()
    {
        let mut chip_row = Row::new().spacing(8).align_y(Alignment::Center);
        for chip in &home.chips {
            let selected = state.active_home_chip.as_deref() == Some(&chip.title);
            chip_row = chip_row.push(
                button(text(&chip.title).size(12))
                    .padding([6, 14])
                    .style(tonal_btn(c.clone(), selected, 16.0))
                    .on_press(Message::HomeChipSelected(
                        Some(chip.title.clone()),
                        chip.params.clone(),
                    )),
            );
        }
        col = col.push(
            scrollable(chip_row)
                .direction(scrollable::Direction::Horizontal(Default::default()))
                .style(thin_scrollable_style(c.clone())),
        );
    }

    // Pinned Speed Dial shelf (if items pinned)
    if !state.speed_dial.is_empty() {
        let mut sd_grid = Row::new().spacing(12);
        for item in state.speed_dial.iter().take(12) {
            let thumb = item
                .thumbnail_url
                .as_deref()
                .and_then(|u| state.cover_handles.get(u).cloned());
            let nav_msg = match item.r#type.as_str() {
                "ALBUM" => NavDestination::Album {
                    id: item.id.clone(),
                    title: item.title.clone(),
                },
                "ARTIST" => NavDestination::Artist {
                    id: item.id.clone(),
                    name: item.title.clone(),
                },
                "PLAYLIST" => NavDestination::Playlist {
                    id: item.id.clone(),
                    title: item.title.clone(),
                },
                _ => NavDestination::Search(item.title.clone()),
            };
            let sd_id = item.id.clone();
            sd_grid = sd_grid.push(
                container(
                    column![
                        mouse_area(
                            column![
                                cover_art_widget(thumb, 118.0, 12.0, &item.title, c),
                                container(
                                    text(ellipsize(&item.title, 18))
                                        .size(13)
                                        .wrapping(text::Wrapping::None)
                                        .color(c.on_surface),
                                )
                                .width(Length::Fixed(118.0))
                                .clip(true),
                                container(
                                    text(ellipsize(item.subtitle.as_deref().unwrap_or(""), 22))
                                        .size(11)
                                        .wrapping(text::Wrapping::None)
                                        .color(c.on_surface_variant),
                                )
                                .width(Length::Fixed(118.0))
                                .clip(true),
                            ]
                            .spacing(6)
                            .width(Length::Fixed(126.0)),
                        )
                        .on_press(Message::Navigate(nav_msg)),
                        button(text("Unpin").size(10).color(c.on_surface_variant))
                            .padding([2, 6])
                            .style(ghost_btn(c.clone(), 6.0))
                            .on_press(Message::UnpinSpeedDial(sd_id)),
                    ]
                    .spacing(4),
                )
                .padding(8)
                .style(surface_container_style(c.surface_container_low, 14.0)),
            );
        }
        col = col.push(text("Speed Dial").size(18).color(c.on_surface));
        col = col.push(
            scrollable(sd_grid)
                .direction(scrollable::Direction::Horizontal(Default::default()))
                .style(thin_scrollable_style(c.clone())),
        );
    }

    if state.home_loading && state.home_page.is_none() {
        col = col.push(loading_indicator_row(
            c,
            "Loading personalized home shelves...",
            state.spin_phase,
        ));
    } else if let Some(ref home) = state.home_page {
        if home.sections.is_empty() {
            col = col.push(
                container(
                    column![
                        text("No home shelves available yet")
                            .size(16)
                            .color(c.on_surface),
                        text("Check your network connection or refresh to fetch discovery music.")
                            .size(13)
                            .color(c.on_surface_variant),
                    ]
                    .spacing(6),
                )
                .padding(20),
            );
        } else {
            for sec in &home.sections {
                col = col.push(view_home_section(state, c, sec));
            }
        }
    }

    scrollable(col)
        .height(Length::Fill)
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_home_section<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    sec: &'a HomeSection,
) -> Element<'a, Message> {
    let mut header = Row::new().align_y(Alignment::Center).spacing(8);
    header = header.push(text(&sec.title).size(18).color(c.on_surface));
    header = header.push(Space::new().width(Length::Fill));

    let section_songs: Vec<SongItem> = sec
        .items
        .iter()
        .filter_map(|it| match it {
            YTItem::Song(s) => Some(s.clone()),
            _ => None,
        })
        .collect();
    if !section_songs.is_empty() {
        header = header.push(
            button(text("Play all").size(12))
                .padding([5, 12])
                .style(tonal_btn(c.clone(), false, 14.0))
                .on_press(Message::PlaySongList {
                    songs: section_songs,
                    start_index: 0,
                    source_title: Some(sec.title.clone()),
                    playlist_id: sec.browse_id.clone(),
                }),
        );
    }
    if let Some(ref bid) = sec.browse_id {
        header = header.push(
            button(text("More").size(12))
                .padding([5, 10])
                .style(ghost_btn(c.clone(), 12.0))
                .on_press(Message::Navigate(browse_destination(
                    bid.clone(),
                    sec.title.clone(),
                    sec.params.clone(),
                ))),
        );
    }

    let all_browse =
        !sec.items.is_empty() && sec.items.iter().all(|it| matches!(it, YTItem::Browse(_)));
    if all_browse {
        let mut grid = Column::new().spacing(10);
        for chunk in sec.items.chunks(4) {
            let mut r = Row::new().spacing(10);
            for (offset, item) in chunk.iter().enumerate() {
                if let YTItem::Browse(b) = item {
                    r = r.push(view_browse_pill_card(state, c, b, offset + sec.title.len()));
                }
            }
            grid = grid.push(r);
        }
        return column![header, grid].spacing(10).into();
    }

    let mut shelf = Row::new().spacing(12);
    for (idx, item) in sec.items.iter().enumerate() {
        shelf = shelf.push(view_yt_item_card(state, c, item, sec, idx));
    }

    column![
        header,
        scrollable(shelf)
            .direction(scrollable::Direction::Horizontal(Default::default()))
            .style(thin_scrollable_style(c.clone())),
    ]
    .spacing(10)
    .into()
}

pub fn view_browse_pill_card<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    b: &'a BrowseItem,
    seed: usize,
) -> Element<'a, Message> {
    const STRIPES: &[Color] = &[
        Color::from_rgb(0.90, 0.45, 0.45),
        Color::from_rgb(0.45, 0.72, 0.92),
        Color::from_rgb(0.48, 0.78, 0.56),
        Color::from_rgb(0.88, 0.70, 0.38),
        Color::from_rgb(0.70, 0.52, 0.88),
        Color::from_rgb(0.90, 0.55, 0.72),
    ];
    let stripe_idx = (seed + b.title.bytes().map(usize::from).sum::<usize>()) % STRIPES.len();
    let stripe = STRIPES[stripe_idx];
    let hkey = format!("browse:{}:{}", b.id, b.title);
    let t = smooth_cubic_out(state.hover_progress(&hkey));
    let bg = mix_color(c.surface_container_low, c.surface_container_high, 0.85 * t);
    let fg = c.on_surface;
    let border_col = mix_color(c.outline_variant, stripe, 0.45 * t);

    mouse_area(
        button(
            row![
                container(
                    Space::new()
                        .width(Length::Fixed(6.0))
                        .height(Length::Fixed(28.0))
                )
                .style(move |_| container::Style {
                    background: Some(Background::Color(stripe)),
                    border: Border {
                        radius: 3.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                Space::new().width(Length::Fixed(10.0)),
                container(
                    text(ellipsize(&b.title, 28))
                        .size(13)
                        .wrapping(text::Wrapping::None)
                        .color(fg),
                )
                .width(Length::Fill)
                .clip(true),
                render_icon(Icon::Forward, 15.0, c.on_surface_variant),
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::FillPortion(1))
        .padding([10, 12])
        .style(move |_, status| {
            let pressed = matches!(status, button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if pressed {
                    mix_color(bg, fg, 0.1)
                } else {
                    bg
                })),
                text_color: fg,
                border: Border {
                    color: border_col,
                    width: 1.0,
                    radius: 12.0.into(),
                },
                ..Default::default()
            }
        })
        .on_press(Message::Navigate(browse_destination(
            b.id.clone(),
            b.title.clone(),
            b.params.clone(),
        ))),
    )
    .on_enter(Message::CardHoverChanged(hkey.clone(), true))
    .on_exit(Message::CardHoverChanged(hkey, false))
    .into()
}

pub fn view_yt_item_card<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    item: &'a YTItem,
    sec: &'a HomeSection,
    idx_in_sec: usize,
) -> Element<'a, Message> {
    let aliases = state.ctrl.settings.artist_name_aliases();
    let thumb = match item {
        YTItem::Song(s) => state.cover_for_song(s),
        _ => item
            .thumbnail()
            .and_then(|u| state.cover_handles.get(u).cloned()),
    };
    let title = item.title().to_string();

    let (subtitle, msg) = match item {
        YTItem::Song(s) => {
            let mut sub = s
                .artists
                .iter()
                .map(|a| apply_artist_alias(&a.name, &aliases))
                .collect::<Vec<_>>()
                .join(", ");
            if s.is_video_song() {
                sub = if sub.is_empty() {
                    "Video".into()
                } else {
                    format!("Video · {sub}")
                };
            }
            let songs: Vec<SongItem> = sec
                .items
                .iter()
                .filter_map(|it| match it {
                    YTItem::Song(x) => Some(x.clone()),
                    _ => None,
                })
                .collect();
            let target_idx = songs
                .iter()
                .position(|x| x.id == s.id)
                .unwrap_or(idx_in_sec.min(songs.len().saturating_sub(1)));
            (
                sub,
                Message::PlaySongList {
                    songs,
                    start_index: target_idx,
                    source_title: Some(sec.title.clone()),
                    playlist_id: sec.browse_id.clone(),
                },
            )
        }
        YTItem::Album(a) => {
            let sub = a
                .artists
                .iter()
                .map(|x| apply_artist_alias(&x.name, &aliases))
                .collect::<Vec<_>>()
                .join(", ");
            (
                if sub.is_empty() {
                    a.subtitle.clone().unwrap_or_else(|| "Album".into())
                } else {
                    sub
                },
                Message::Navigate(NavDestination::Album {
                    id: a.id.clone(),
                    title: a.title.clone(),
                }),
            )
        }
        YTItem::Artist(a) => (
            a.subscribers.clone().unwrap_or_else(|| "Artist".into()),
            Message::Navigate(NavDestination::Artist {
                id: a.id.clone(),
                name: a.title.clone(),
            }),
        ),
        YTItem::Playlist(p) => (
            p.author.clone().unwrap_or_else(|| "Playlist".into()),
            Message::Navigate(NavDestination::Playlist {
                id: p.id.clone(),
                title: p.title.clone(),
            }),
        ),
        YTItem::Podcast(p) => (
            p.author.clone().unwrap_or_else(|| "Podcast".into()),
            Message::Navigate(NavDestination::Podcast {
                id: p.id.clone(),
                title: p.title.clone(),
            }),
        ),
        YTItem::Episode(ep) => (
            ep.author
                .as_ref()
                .map(|a| a.name.clone())
                .unwrap_or_else(|| "Episode".into()),
            Message::PlaySongList {
                songs: vec![ep.to_song_item()],
                start_index: 0,
                source_title: Some(ep.title.clone()),
                playlist_id: ep.podcast_id.clone(),
            },
        ),
        YTItem::Browse(b) => (
            "Explore".into(),
            Message::Navigate(browse_destination(
                b.id.clone(),
                b.title.clone(),
                b.params.clone(),
            )),
        ),
    };

    let art_radius = if matches!(item, YTItem::Artist(_)) {
        70.0
    } else {
        12.0
    };

    let item_pin = item.clone();
    let card_key = format!("yt:{}:{}:{idx_in_sec}", sec.title, title);
    let hover_t = state.hover_progress(&card_key);
    let card_content: Element<'a, Message> = column![
        mouse_area(
            column![
                cover_art_widget(thumb, 140.0, art_radius, &title, c),
                container(
                    text(ellipsize(&title, 20))
                        .size(13)
                        .wrapping(text::Wrapping::None)
                        .color(c.on_surface),
                )
                .width(Length::Fixed(140.0))
                .clip(true),
                container(
                    text(ellipsize(&subtitle, 23))
                        .size(11)
                        .wrapping(text::Wrapping::None)
                        .color(c.on_surface_variant),
                )
                .width(Length::Fixed(140.0))
                .clip(true),
            ]
            .spacing(6)
            .width(Length::Fixed(140.0)),
        )
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(msg),
        row![
            Space::new().width(Length::Fill),
            button(text("Pin").size(10).color(c.on_surface_variant))
                .padding([2, 6])
                .style(ghost_btn(c.clone(), 6.0))
                .on_press(Message::PinSpeedDial(item_pin)),
        ]
        .width(Length::Fixed(140.0)),
    ]
    .spacing(4)
    .into();

    hover_card(c, hover_t, card_key, 14.0, 10, card_content, None, true)
}

pub fn view_explore<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let mut col = Column::new().spacing(18).padding([4, 8]);
    col = col.push(
        row![
            text("Explore").size(24).color(c.on_background),
            Space::new().width(Length::Fill),
            button(text("Charts").size(12))
                .padding([7, 14])
                .style(tonal_btn(c.clone(), false, 16.0))
                .on_press(Message::Navigate(NavDestination::Charts)),
        ]
        .align_y(Alignment::Center),
    );

    if let Some(ref page) = state.explore_page {
        for sec in &page.sections {
            col = col.push(view_home_section(state, c, sec));
        }
    } else {
        col = col.push(loading_indicator_row(
            c,
            "Loading Explore feed...",
            state.spin_phase,
        ));
    }

    scrollable(col)
        .height(Length::Fill)
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_charts<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let mut col = Column::new().spacing(18).padding([4, 8]);
    col = col.push(text("Music Charts").size(24).color(c.on_background));

    if let Some(ref page) = state.charts_page {
        for sec in &page.sections {
            col = col.push(view_home_section(state, c, sec));
        }
    } else {
        col = col.push(loading_indicator_row(
            c,
            "Loading global and regional charts...",
            state.spin_phase,
        ));
    }

    scrollable(col)
        .height(Length::Fill)
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_search<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let mut col = Column::new().spacing(14).padding([4, 8]);

    let title = if state.search_query.trim().is_empty() {
        "Search YouTube Music & Local Library".to_string()
    } else {
        format!("Results for \"{}\"", state.search_query)
    };
    col = col.push(text(title).size(22).color(c.on_background));

    // Filter chips row
    let mut chips = Row::new().spacing(6);
    chips = chips.push(
        button(text("All").size(12))
            .padding([6, 12])
            .style(tonal_btn(c.clone(), state.search_filter.is_none(), 16.0))
            .on_press(Message::SetSearchFilter(None)),
    );
    for &f in SearchFilter::ALL {
        let label = match f {
            SearchFilter::Song => "Songs",
            SearchFilter::Video => "Videos",
            SearchFilter::Album => "Albums",
            SearchFilter::Artist => "Artists",
            SearchFilter::FeaturedPlaylist => "Featured Playlists",
            SearchFilter::CommunityPlaylist => "Playlists",
            SearchFilter::Podcast => "Podcasts",
            SearchFilter::Episode => "Episodes",
            SearchFilter::Profile => "Profiles",
        };
        let active = state.search_filter == Some(f);
        chips = chips.push(
            button(text(label).size(12))
                .padding([6, 12])
                .style(tonal_btn(c.clone(), active, 16.0))
                .on_press(Message::SetSearchFilter(Some(f))),
        );
    }
    col = col.push(
        scrollable(chips)
            .direction(scrollable::Direction::Horizontal(Default::default()))
            .style(thin_scrollable_style(c.clone())),
    );

    if !state.search_history.is_empty() && state.search_query.trim().is_empty() {
        let mut hist_row = Row::new().spacing(8).align_y(Alignment::Center);
        hist_row = hist_row.push(text("Recent:").size(12).color(c.on_surface_variant));
        for q in state.search_history.iter().take(10) {
            hist_row = hist_row.push(
                button(text(q).size(12))
                    .padding([5, 10])
                    .style(tonal_btn(c.clone(), false, 14.0))
                    .on_press(Message::Navigate(NavDestination::Search(q.clone()))),
            );
        }
        hist_row = hist_row.push(
            button(text("Clear").size(12))
                .padding([5, 10])
                .style(ghost_btn(c.clone(), 10.0))
                .on_press(Message::ClearSearchHistory),
        );
        col = col.push(
            scrollable(hist_row)
                .direction(scrollable::Direction::Horizontal(Default::default()))
                .style(thin_scrollable_style(c.clone())),
        );
    }

    let mut enable_virtual_scroll = false;

    if state.search_loading {
        col = col.push(loading_indicator_row(
            c,
            "Searching YouTube Music...",
            state.spin_phase,
        ));
    } else if let Some(ref filtered_page) = state.search_filtered_page {
        let total_items: usize = filtered_page.sections.iter().map(|s| s.items.len()).sum();
        if total_items == 0 {
            col = col.push(
                container(
                    column![
                        text("No results found for this category")
                            .size(16)
                            .color(c.on_surface),
                        text("Try switching to All or a different filter tab.")
                            .size(13)
                            .color(c.on_surface_variant),
                    ]
                    .spacing(6),
                )
                .padding(16),
            );
        } else {
            enable_virtual_scroll = total_items > 48;
            let mut y_cursor: f32 = 96.0;
            for sec in &filtered_page.sections {
                col = col.push(view_search_items_list_windowed(
                    state,
                    c,
                    &sec.title,
                    sec.items.clone(),
                    enable_virtual_scroll.then_some(y_cursor),
                ));
                y_cursor += search_section_height(&sec.title, sec.items.len()) + 14.0;
            }
            if filtered_page.continuation.is_some() {
                if state.search_loading_more {
                    col = col.push(loading_indicator_row(
                        c,
                        "Loading more results...",
                        state.spin_phase,
                    ));
                } else {
                    col = col.push(
                        container(
                            button(text("Load more results").size(13))
                                .padding([8, 18])
                                .style(tonal_btn(c.clone(), false, 16.0))
                                .on_press(Message::LoadMoreSearch),
                        )
                        .padding([6, 0]),
                    );
                }
            }
        }
    } else if let Some(ref summary) = state.search_summary {
        let mut y_cursor: f32 = 96.0;
        let trimmed = state.search_query.trim().to_ascii_lowercase();
        let local_matches: Vec<YTItem> = if !trimmed.is_empty() {
            state
                .lib_songs
                .iter()
                .filter(|s| {
                    s.song.title.to_ascii_lowercase().contains(&trimmed)
                        || s.artists
                            .iter()
                            .any(|a| a.name.to_ascii_lowercase().contains(&trimmed))
                })
                .take(8)
                .map(|s| YTItem::Song(AppController::song_item_from_db(s)))
                .collect()
        } else {
            Vec::new()
        };
        let total_items: usize = local_matches.len()
            + summary
                .summaries
                .iter()
                .map(|g| g.items.len())
                .sum::<usize>();
        enable_virtual_scroll = total_items > 48;

        if !local_matches.is_empty() {
            let count = local_matches.len();
            col = col.push(view_search_items_list_windowed(
                state,
                c,
                "In Your Library",
                local_matches,
                enable_virtual_scroll.then_some(y_cursor),
            ));
            y_cursor += search_section_height("In Your Library", count) + 14.0;
        }

        if summary.online_search_failed {
            col = col.push(
                container(
                    row![
                        text("Online search failed. Showing saved library results if any.")
                            .size(13)
                            .color(c.error),
                        Space::new().width(Length::Fill),
                        button(text("Retry").size(12))
                            .padding([6, 12])
                            .style(tonal_btn(c.clone(), false, 12.0))
                            .on_press(Message::RefreshCurrent),
                    ]
                    .align_y(Alignment::Center),
                )
                .padding(12)
                .style(outlined_card_style(c.surface_container_low, c.error, 12.0)),
            );
            y_cursor += 64.0;
        }

        if summary.summaries.is_empty() {
            col = col.push(
                container(
                    column![
                        text("No online results found").size(16).color(c.on_surface),
                        text("Try another query or check the Songs / Videos filter tabs.")
                            .size(13)
                            .color(c.on_surface_variant),
                    ]
                    .spacing(6),
                )
                .padding(16),
            );
        } else {
            for grp in &summary.summaries {
                col = col.push(view_search_items_list_windowed(
                    state,
                    c,
                    &grp.title,
                    grp.items.clone(),
                    enable_virtual_scroll.then_some(y_cursor),
                ));
                y_cursor += search_section_height(&grp.title, grp.items.len()) + 14.0;
            }
        }
    }

    let mut scroller = scrollable(col)
        .height(Length::Fill)
        .style(thin_scrollable_style(c.clone()));
    if enable_virtual_scroll {
        let scroll_key = "search:main".to_string();
        scroller = scroller.on_scroll(move |vp| Message::ScrollChanged {
            key: scroll_key.clone(),
            offset_y: vp.absolute_offset().y,
            viewport_h: vp.bounds().height,
        });
    }
    scroller.into()
}

const SEARCH_ROW_HEIGHT: f32 = 62.0;
const SEARCH_ROW_GAP: f32 = 8.0;
const SEARCH_ROW_STRIDE: f32 = SEARCH_ROW_HEIGHT + SEARCH_ROW_GAP;
const SEARCH_HEADING_STRIDE: f32 = 30.0;

fn search_section_height(heading: &str, count: usize) -> f32 {
    let head = if heading.is_empty() {
        0.0
    } else {
        SEARCH_HEADING_STRIDE
    };
    let rows = if count == 0 {
        0.0
    } else {
        (count as f32) * SEARCH_ROW_STRIDE - SEARCH_ROW_GAP
    };
    head + rows
}

pub fn view_search_items_list<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    heading: &'a str,
    items: &'a [YTItem],
) -> Element<'a, Message> {
    view_search_items_list_windowed(state, c, heading, items.to_vec(), None)
}

fn view_search_items_list_windowed<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    heading: &str,
    items: Vec<YTItem>,
    section_start_y: Option<f32>,
) -> Element<'a, Message> {
    let total = items.len();
    let head_h = if heading.is_empty() {
        0.0
    } else {
        SEARCH_HEADING_STRIDE
    };

    let (start_idx, end_idx) = if let Some(sec_y) = section_start_y {
        let scroll_y = state.scroll_offset_for("search:main");
        let vp_h = state.main_viewport_height.max(400.0);
        let body_y = sec_y + head_h;
        let rows_h = if total == 0 {
            0.0
        } else {
            (total as f32) * SEARCH_ROW_STRIDE - SEARCH_ROW_GAP
        };
        let body_end = body_y + rows_h;
        if body_end + 320.0 < scroll_y || body_y > scroll_y + vp_h + 320.0 {
            return Space::new()
                .height(Length::Fixed((head_h + rows_h).max(0.0)))
                .into();
        }
        let rel_scroll = (scroll_y - body_y).max(0.0);
        virtual_window_range(total, SEARCH_ROW_STRIDE, rel_scroll, vp_h, 5)
    } else {
        (0, total)
    };

    let mut col = Column::new().spacing(SEARCH_ROW_GAP);
    if !heading.is_empty() {
        col = col.push(
            container(text(heading.to_string()).size(16).color(c.on_surface))
                .height(Length::Fixed(22.0)),
        );
    }

    if start_idx > 0 {
        col = col.push(Space::new().height(Length::Fixed(
            ((start_idx as f32) * SEARCH_ROW_STRIDE - SEARCH_ROW_GAP).max(0.0),
        )));
    }

    let has_visible_song = items
        .iter()
        .take(end_idx)
        .skip(start_idx)
        .any(|it| matches!(it, YTItem::Song(_)));
    let songs: Vec<SongItem> = if has_visible_song {
        let mut collected = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for it in &items {
            if let YTItem::Song(s) = it
                && seen.insert(s.id.clone())
            {
                collected.push(s.clone());
            }
        }
        if let NavDestination::Search(_) = state.destination {
            if let Some(ref summary) = state.search_summary {
                for grp in &summary.summaries {
                    for it in &grp.items {
                        if let YTItem::Song(s) = it
                            && seen.insert(s.id.clone())
                        {
                            collected.push(s.clone());
                        }
                    }
                }
            } else if let Some(ref filtered) = state.search_filtered_page {
                for sec in &filtered.sections {
                    for it in &sec.items {
                        if let YTItem::Song(s) = it
                            && seen.insert(s.id.clone())
                        {
                            collected.push(s.clone());
                        }
                    }
                }
            }
        }
        collected
    } else {
        Vec::new()
    };

    for it in items.into_iter().take(end_idx).skip(start_idx) {
        let thumb = match &it {
            YTItem::Song(s) => state.cover_for_song(s),
            _ => it
                .thumbnail()
                .and_then(|u| state.cover_handles.get(u).cloned()),
        };
        match it {
            YTItem::Song(s) => {
                let s_clone = s.clone();
                let list_clone = songs.clone();
                let idx = list_clone.iter().position(|x| x.id == s.id).unwrap_or(0);
                let is_current = state.current_song().is_some_and(|cur| cur.id == s.id);
                let artists = s
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let dur = s.duration.map(format_duration_secs).unwrap_or_default();
                let mut title_row = Row::new().spacing(8).align_y(Alignment::Center);
                title_row = title_row.push(
                    text(ellipsize(&s.title, 68))
                        .size(14)
                        .wrapping(text::Wrapping::None)
                        .color(c.on_surface),
                );
                if s.is_video_song() {
                    title_row = title_row.push(pill_badge(
                        "VIDEO",
                        c.secondary_container,
                        c.on_secondary_container,
                    ));
                }
                if s.is_explicit {
                    title_row =
                        title_row.push(pill_badge("E", c.surface_container_highest, c.on_surface));
                }

                let mut text_col = Column::new().spacing(2).width(Length::Fill);
                text_col = text_col.push(container(title_row).width(Length::Fill).clip(true));

                let mut sub_row = Row::new().spacing(6).align_y(Alignment::Center);
                if !artists.is_empty() {
                    if let Some(first_art) = s.artists.first().and_then(|a| a.id.clone()) {
                        let first_name = s
                            .artists
                            .first()
                            .map(|a| a.name.clone())
                            .unwrap_or_default();
                        sub_row =
                            sub_row.push(
                                button(
                                    text(artists)
                                        .size(12)
                                        .wrapping(text::Wrapping::None)
                                        .color(c.on_surface_variant),
                                )
                                .padding(0)
                                .style(ghost_btn(c.clone(), 4.0))
                                .on_press(Message::Navigate(NavDestination::Artist {
                                    id: first_art,
                                    name: first_name,
                                })),
                            );
                    } else {
                        sub_row = sub_row.push(
                            text(artists)
                                .size(12)
                                .wrapping(text::Wrapping::None)
                                .color(c.on_surface_variant),
                        );
                    }
                }
                if let Some(ref alb) = s.album
                    && let Some(ref aid) = alb.id
                {
                    sub_row = sub_row.push(text("·").size(12).color(c.on_surface_variant));
                    sub_row = sub_row.push(
                        button(
                            text(alb.name.clone())
                                .size(12)
                                .wrapping(text::Wrapping::None)
                                .color(c.on_surface_variant),
                        )
                        .padding(0)
                        .style(ghost_btn(c.clone(), 4.0))
                        .on_press(Message::Navigate(
                            NavDestination::Album {
                                id: aid.clone(),
                                title: alb.name.clone(),
                            },
                        )),
                    );
                }
                if let Some(ref vc) = s.play_count_text {
                    sub_row = sub_row.push(
                        text(format!("· {vc}"))
                            .size(12)
                            .wrapping(text::Wrapping::None)
                            .color(c.on_surface_variant),
                    );
                }
                text_col = text_col.push(container(sub_row).width(Length::Fill).clip(true));

                let heading_str = heading.to_string();
                let s_next = s_clone.clone();
                let s_end = s_clone.clone();
                let s_dl = s_clone.clone();
                let s_pl = s_clone;
                let row_content = row![
                    cover_art_widget(thumb, 46.0, 8.0, &s.title, c),
                    Space::new().width(Length::Fixed(12.0)),
                    container(text_col).width(Length::Fill).clip(true),
                    text(dur).size(12).color(c.on_surface_variant),
                    button(render_icon(Icon::Queue, 16.0, c.on_surface_variant))
                        .padding(6)
                        .style(ghost_btn(c.clone(), 10.0))
                        .on_press(Message::EnqueueNext(s_next)),
                    button(render_icon(Icon::Add, 16.0, c.on_surface_variant))
                        .padding(6)
                        .style(ghost_btn(c.clone(), 10.0))
                        .on_press(Message::OpenModal(ModalOverlay::AddToPlaylist(Box::new(
                            s_pl
                        )))),
                    button(render_icon(Icon::Downloads, 15.0, c.on_surface_variant))
                        .padding(6)
                        .style(ghost_btn(c.clone(), 10.0))
                        .on_press(Message::DownloadSong(s_dl)),
                    button(render_icon(Icon::MoreVert, 15.0, c.on_surface_variant))
                        .padding(6)
                        .style(ghost_btn(c.clone(), 10.0))
                        .on_press(Message::EnqueueEnd(s_end)),
                ]
                .spacing(4)
                .align_y(Alignment::Center);
                col = col.push(
                    button(row_content)
                        .width(Length::Fill)
                        .height(Length::Fixed(SEARCH_ROW_HEIGHT))
                        .padding([6, 10])
                        .style(list_row_btn(c.clone(), is_current, 10.0))
                        .on_press(Message::PlaySongList {
                            songs: list_clone,
                            start_index: idx,
                            source_title: Some(heading_str),
                            playlist_id: None,
                        }),
                );
            }
            YTItem::Album(a) => {
                let mut sub_parts = vec!["Album".to_string()];
                if !a.artists.is_empty() {
                    sub_parts.push(
                        a.artists
                            .iter()
                            .map(|x| x.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    );
                }
                if let Some(y) = a.year {
                    sub_parts.push(y.to_string());
                }
                let sub = sub_parts.join(" · ");
                let target = NavDestination::Album {
                    id: a.id.clone(),
                    title: a.title.clone(),
                };
                col = col.push(generic_nav_row(c, thumb, &a.title, &sub, target));
            }
            YTItem::Artist(a) => {
                let sub = a.subscribers.as_deref().unwrap_or("Artist");
                let target = NavDestination::Artist {
                    id: a.id.clone(),
                    name: a.title.clone(),
                };
                col = col.push(generic_nav_row(c, thumb, &a.title, sub, target));
            }
            YTItem::Playlist(p) => {
                let sub = p.author.as_deref().unwrap_or("Playlist");
                let target = NavDestination::Playlist {
                    id: p.id.clone(),
                    title: p.title.clone(),
                };
                col = col.push(generic_nav_row(c, thumb, &p.title, sub, target));
            }
            YTItem::Podcast(p) => {
                let sub = p.author.as_deref().unwrap_or("Podcast");
                let target = NavDestination::Podcast {
                    id: p.id.clone(),
                    title: p.title.clone(),
                };
                col = col.push(generic_nav_row(c, thumb, &p.title, sub, target));
            }
            YTItem::Episode(ep) => {
                let s = ep.to_song_item();
                let ep_body = row![
                    cover_art_widget(thumb, 44.0, 8.0, &ep.title, c),
                    Space::new().width(Length::Fixed(12.0)),
                    column![
                        text(ep.title.clone()).size(14).color(c.on_surface),
                        text(
                            ep.publish_date_text
                                .clone()
                                .unwrap_or_else(|| "Episode".to_string())
                        )
                        .size(12)
                        .color(c.on_surface_variant),
                    ]
                    .spacing(2),
                ]
                .align_y(Alignment::Center);
                col = col.push(
                    button(ep_body)
                        .width(Length::Fill)
                        .height(Length::Fixed(SEARCH_ROW_HEIGHT))
                        .padding([8, 10])
                        .style(list_row_btn(c.clone(), false, 10.0))
                        .on_press(Message::PlaySongList {
                            songs: vec![s],
                            start_index: 0,
                            source_title: Some(ep.title),
                            playlist_id: ep.podcast_id,
                        }),
                );
            }
            YTItem::Browse(b) => {
                let target = browse_destination(b.id.clone(), b.title.clone(), b.params.clone());
                col = col.push(generic_nav_row(c, thumb, &b.title, "Browse", target));
            }
        }
    }
    if end_idx < total {
        let rem = total - end_idx;
        col = col.push(Space::new().height(Length::Fixed(
            ((rem as f32) * SEARCH_ROW_STRIDE - SEARCH_ROW_GAP).max(0.0),
        )));
    }
    col.into()
}

fn generic_nav_row<'a>(
    c: &MetroColors,
    thumb: Option<iced::widget::image::Handle>,
    title: &str,
    subtitle: &str,
    target: NavDestination,
) -> Element<'a, Message> {
    let title_owned = title.to_string();
    let sub_owned = subtitle.to_string();
    let radius = if matches!(target, NavDestination::Artist { .. }) {
        22.0
    } else {
        8.0
    };
    let row_body = row![
        cover_art_widget(thumb, 44.0, radius, &title_owned, c),
        Space::new().width(Length::Fixed(12.0)),
        column![
            text(title_owned).size(14).color(c.on_surface),
            text(sub_owned).size(12).color(c.on_surface_variant),
        ]
        .spacing(2),
        Space::new().width(Length::Fill),
        render_icon(Icon::Forward, 16.0, c.on_surface_variant),
    ]
    .align_y(Alignment::Center);
    button(row_body)
        .width(Length::Fill)
        .height(Length::Fixed(SEARCH_ROW_HEIGHT))
        .padding([8, 10])
        .style(list_row_btn(c.clone(), false, 10.0))
        .on_press(Message::Navigate(target))
        .into()
}
