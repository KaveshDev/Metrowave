use iced::widget::{
    Column, Row, Space, button, column, container, image, mouse_area, row, scrollable, text,
};
use iced::{Alignment, Element, Length};
use metrolist_core::DownloadStatus;
use metrolist_db::dao_cache::all_cached_audio_by_kind;
use metrolist_db::dao_playlist::playlist_songs;
use metrolist_db::dao_song::{downloaded_songs, liked_songs};
use metrolist_db::models::KIND_CACHE;
use metrolist_innertube::models::{ArtistTiny, SongItem, YTItem};

use crate::assets;
use crate::icons::{Icon, render_icon};
use crate::state::{
    AutoPlaylistKind, DesktopAppState, LibraryTab, Message, ModalOverlay, NavDestination,
    browse_cache_key,
};
use crate::theme::{
    MetroColors, danger_btn, filled_btn, ghost_btn, list_row_btn, surface_container_style,
    thin_scrollable_style, tonal_btn,
};
use crate::views::home_explore::{view_home_section, view_search_items_list, view_yt_item_card};
use crate::widgets::{
    cover_art_widget, ellipsize, equalizer_bars_widget, format_duration_secs, hover_card,
    loading_indicator_row, loading_spinner, virtual_window_range,
};

pub fn view_library<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let mut col = Column::new().spacing(16).padding([4, 8]);

    let header = row![
        text("Library").size(24).color(c.on_background),
        Space::new().width(Length::Fill),
        button(
            row![
                render_icon(Icon::Folder, 16.0, c.on_secondary_container),
                text("Scan Local Audio").size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .style(tonal_btn(c.clone(), false, 16.0))
        .on_press(Message::ScanLocalAudioFolder),
        button(
            row![
                render_icon(Icon::Add, 16.0, c.on_primary),
                text("New Playlist").size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 14])
        .style(filled_btn(c.clone(), 16.0))
        .on_press(Message::OpenModal(ModalOverlay::CreatePlaylist)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    col = col.push(header);

    // Filter tabs
    let tabs = [
        (LibraryTab::All, "All"),
        (LibraryTab::Songs, "Songs"),
        (LibraryTab::Albums, "Albums"),
        (LibraryTab::Artists, "Artists"),
        (LibraryTab::Playlists, "Playlists"),
        (LibraryTab::Podcasts, "Podcasts"),
        (LibraryTab::Downloads, "Downloads"),
    ];
    let mut tab_row = Row::new().spacing(8).align_y(Alignment::Center);
    for (t, label) in tabs {
        let active = state.library_tab == t;
        tab_row = tab_row.push(
            button(text(label).size(12))
                .padding([6, 14])
                .style(tonal_btn(c.clone(), active, 16.0))
                .on_press(Message::SelectLibraryTab(t)),
        );
    }
    tab_row = tab_row.push(Space::new().width(Length::Fill));
    tab_row = tab_row.push(
        button(text(if state.library_grid { "Grid" } else { "List" }).size(12))
            .padding([6, 12])
            .style(tonal_btn(c.clone(), false, 14.0))
            .on_press(Message::ToggleLibraryGrid),
    );
    col = col.push(tab_row);

    // Auto Playlists Shelf (Liked, Downloaded, Cached, Uploaded, Top 50, Episodes for Later)
    if matches!(state.library_tab, LibraryTab::All | LibraryTab::Playlists) {
        let autos = [
            (
                AutoPlaylistKind::Liked,
                "Liked Songs",
                assets::cover_liked_handle(),
            ),
            (
                AutoPlaylistKind::Downloaded,
                "Downloaded",
                assets::cover_downloaded_handle(),
            ),
            (
                AutoPlaylistKind::Cached,
                "Cached Songs",
                assets::cover_cached_handle(),
            ),
            (
                AutoPlaylistKind::Top50,
                "Most Played",
                assets::cover_top100_handle(),
            ),
            (
                AutoPlaylistKind::Uploaded,
                "Uploaded",
                assets::cover_uploaded_handle(),
            ),
            (
                AutoPlaylistKind::EpisodesForLater,
                "Episodes for Later",
                assets::cover_episodes_handle(),
            ),
        ];
        let mut auto_row = Row::new().spacing(12);
        for (kind, title, h) in autos {
            let hkey = format!("lib:auto:{title}");
            let h_prog = state.hover_progress(&hkey);
            let card_body: Element<'a, Message> = column![
                container(
                    image(h)
                        .width(Length::Fixed(128.0))
                        .height(Length::Fixed(128.0))
                        .content_fit(iced::ContentFit::Cover),
                )
                .width(Length::Fixed(128.0))
                .height(Length::Fixed(128.0))
                .clip(true)
                .style(surface_container_style(c.surface_container_high, 12.0)),
                container(
                    text(title)
                        .size(13)
                        .wrapping(text::Wrapping::None)
                        .color(c.on_surface),
                )
                .width(Length::Fixed(128.0))
                .clip(true),
            ]
            .spacing(6)
            .into();
            auto_row = auto_row.push(hover_card(
                c,
                h_prog,
                hkey,
                14.0,
                8,
                card_body,
                Some(Message::Navigate(NavDestination::AutoPlaylist(kind))),
                true,
            ));
        }
        let pod_key = "lib:auto:podcasts".to_string();
        let pod_prog = state.hover_progress(&pod_key);
        let pod_body: Element<'a, Message> = column![
            container(
                image(assets::cover_podcasts_handle())
                    .width(Length::Fixed(128.0))
                    .height(Length::Fixed(128.0))
                    .content_fit(iced::ContentFit::Cover),
            )
            .width(Length::Fixed(128.0))
            .height(Length::Fixed(128.0))
            .clip(true)
            .style(surface_container_style(c.surface_container_high, 12.0)),
            text("Podcasts").size(13).color(c.on_surface),
        ]
        .spacing(6)
        .into();
        auto_row = auto_row.push(hover_card(
            c,
            pod_prog,
            pod_key,
            14.0,
            8,
            pod_body,
            Some(Message::SelectLibraryTab(LibraryTab::Podcasts)),
            true,
        ));
        col = col.push(text("Smart Collections").size(16).color(c.on_surface));
        col = col.push(
            scrollable(auto_row)
                .direction(scrollable::Direction::Horizontal(Default::default()))
                .style(thin_scrollable_style(c.clone())),
        );
    }

    // Playlists
    if matches!(state.library_tab, LibraryTab::All | LibraryTab::Playlists)
        && !state.lib_playlists.is_empty()
    {
        col = col.push(text("Your Playlists").size(17).color(c.on_surface));
        for pl in &state.lib_playlists {
            let thumb = pl
                .thumbnails
                .first()
                .and_then(|u| state.cover_handles.get(u).cloned());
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
            let id_del = pl.playlist.id.clone();
            let pl_key = format!("lib:pl:{}", pl.playlist.id);
            let pl_row: Element<'a, Message> = row![
                mouse_area(
                    row![
                        cover_art_widget(thumb, 48.0, 10.0, &pl.playlist.name, c),
                        Space::new().width(Length::Fixed(12.0)),
                        column![
                            text(&pl.playlist.name).size(14).color(c.on_surface),
                            text(format!("{} songs", pl.song_count))
                                .size(12)
                                .color(c.on_surface_variant),
                        ]
                        .spacing(2),
                    ]
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::Navigate(target)),
                if pl.playlist.is_editable {
                    Element::from(
                        button(render_icon(Icon::Delete, 16.0, c.on_surface_variant))
                            .padding(6)
                            .style(danger_btn(c.clone(), 8.0))
                            .on_press(Message::DeleteLocalPlaylist(id_del)),
                    )
                } else {
                    Space::new().into()
                },
            ]
            .align_y(Alignment::Center)
            .into();
            col = col.push(hover_card(
                c,
                state.hover_progress(&pl_key),
                pl_key,
                12.0,
                [8, 12],
                pl_row,
                None,
                false,
            ));
        }
    }

    // Albums
    if matches!(state.library_tab, LibraryTab::All | LibraryTab::Albums)
        && !state.lib_albums.is_empty()
    {
        col = col.push(text("Albums").size(17).color(c.on_surface));
        for alb in &state.lib_albums {
            let thumb = alb
                .album
                .thumbnail_url
                .as_deref()
                .and_then(|u| state.cover_handles.get(u).cloned());
            let sub = alb
                .artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            col = col.push(
                button(
                    row![
                        cover_art_widget(thumb, 48.0, 10.0, &alb.album.title, c),
                        Space::new().width(Length::Fixed(12.0)),
                        column![
                            text(&alb.album.title).size(14).color(c.on_surface),
                            text(sub).size(12).color(c.on_surface_variant),
                        ]
                        .spacing(2),
                    ]
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([8, 12])
                .style(tonal_btn(c.clone(), false, 12.0))
                .on_press(Message::Navigate(NavDestination::Album {
                    id: alb.album.id.clone(),
                    title: alb.album.title.clone(),
                })),
            );
        }
    }

    // Artists
    if matches!(state.library_tab, LibraryTab::All | LibraryTab::Artists)
        && !state.lib_artists.is_empty()
    {
        col = col.push(text("Artists").size(17).color(c.on_surface));
        for ar in &state.lib_artists {
            let thumb = ar
                .artist
                .thumbnail_url
                .as_deref()
                .and_then(|u| state.cover_handles.get(u).cloned());
            col = col.push(
                button(
                    row![
                        cover_art_widget(thumb, 46.0, 23.0, &ar.artist.name, c),
                        Space::new().width(Length::Fixed(12.0)),
                        column![
                            text(&ar.artist.name).size(14).color(c.on_surface),
                            text(format!("{} songs", ar.song_count))
                                .size(12)
                                .color(c.on_surface_variant),
                        ]
                        .spacing(2),
                    ]
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([8, 12])
                .style(tonal_btn(c.clone(), false, 12.0))
                .on_press(Message::Navigate(NavDestination::Artist {
                    id: ar.artist.id.clone(),
                    name: ar.artist.name.clone(),
                })),
            );
        }
    }

    // Podcasts
    if matches!(state.library_tab, LibraryTab::All | LibraryTab::Podcasts)
        && !state.lib_podcasts.is_empty()
    {
        col = col.push(text("Podcasts").size(17).color(c.on_surface));
        for pod in &state.lib_podcasts {
            let thumb = pod
                .thumbnail_url
                .as_deref()
                .and_then(|u| state.cover_handles.get(u).cloned());
            col = col.push(
                button(
                    row![
                        cover_art_widget(thumb, 46.0, 10.0, &pod.title, c),
                        Space::new().width(Length::Fixed(12.0)),
                        column![
                            text(&pod.title).size(14).color(c.on_surface),
                            text(pod.author.as_deref().unwrap_or("Podcast"))
                                .size(12)
                                .color(c.on_surface_variant),
                        ]
                        .spacing(2),
                    ]
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([8, 12])
                .style(tonal_btn(c.clone(), false, 12.0))
                .on_press(Message::Navigate(NavDestination::Podcast {
                    id: pod.id.clone(),
                    title: pod.title.clone(),
                })),
            );
        }
    }

    // Songs
    if matches!(
        state.library_tab,
        LibraryTab::All | LibraryTab::Songs | LibraryTab::Downloads
    ) {
        let songs: Vec<SongItem> = if state.library_tab == LibraryTab::Downloads {
            state
                .downloaded_entries
                .iter()
                .map(|d| SongItem {
                    id: d.song_id.clone(),
                    title: d.title.clone(),
                    custom_title: None,
                    custom_artist: None,
                    thumbnail: d.thumbnail_url.clone(),
                    artists: vec![ArtistTiny {
                        id: None,
                        name: d.artist.clone(),
                        thumbnail: None,
                    }],
                    album: d
                        .album
                        .as_ref()
                        .map(|a| metrolist_innertube::models::AlbumTiny {
                            id: None,
                            name: a.clone(),
                        }),
                    duration: None,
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
                })
                .collect()
        } else {
            state
                .lib_songs
                .iter()
                .map(metrolist_core::AppController::song_item_from_db)
                .collect()
        };

        if !songs.is_empty() {
            col = col.push(
                row![
                    text(if state.library_tab == LibraryTab::Downloads {
                        "Downloaded Tracks"
                    } else {
                        "Saved Songs"
                    })
                    .size(17)
                    .color(c.on_surface),
                    Space::new().width(Length::Fill),
                    button(text("Play all").size(12))
                        .padding([5, 12])
                        .style(tonal_btn(c.clone(), false, 14.0))
                        .on_press(Message::PlaySongList {
                            songs: songs.clone(),
                            start_index: 0,
                            source_title: Some("Library Songs".into()),
                            playlist_id: None,
                        }),
                ]
                .align_y(Alignment::Center),
            );
            col = col.push(song_rows_list_virtualized(
                state,
                c,
                songs,
                "Library Songs",
                true,
                "library:main",
                280.0,
            ));
        }
    }

    let scroll_key = "library:main".to_string();
    scrollable(col)
        .height(Length::Fill)
        .on_scroll(move |vp| Message::ScrollChanged {
            key: scroll_key.clone(),
            offset_y: vp.absolute_offset().y,
            viewport_h: vp.bounds().height,
        })
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_album_detail<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    album_id: &'a str,
    title: &'a str,
) -> Element<'a, Message> {
    let mut col = Column::new().spacing(14).padding([4, 8]);
    if let Some((meta, songs)) = state.album_cache.get(album_id) {
        let display_title = meta
            .as_ref()
            .map(|m| m.title.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(title);
        let thumb = meta
            .as_ref()
            .and_then(|m| m.thumbnail.as_deref())
            .and_then(|u| state.cover_handles.get(u).cloned())
            .or_else(|| songs.first().and_then(|s| state.cover_for_song(s)));
        let artist_str = meta
            .as_ref()
            .map(|m| {
                m.artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let mut sub_parts = Vec::new();
        if !artist_str.is_empty() {
            sub_parts.push(artist_str);
        }
        if let Some(y) = meta.as_ref().and_then(|m| m.year) {
            sub_parts.push(y.to_string());
        }
        if !songs.is_empty() {
            sub_parts.push(if songs.len() == 1 {
                "1 track".to_string()
            } else {
                format!("{} tracks", songs.len())
            });
        }
        let subtitle = sub_parts.join(" · ");

        col = col.push(detail_header(
            c,
            thumb,
            display_title,
            &subtitle,
            songs.clone(),
            Some(album_id.to_string()),
        ));
        let scroll_key = format!("album:{album_id}");
        col = col.push(song_rows_list_virtualized(
            state,
            c,
            songs.clone(),
            display_title,
            false,
            &scroll_key,
            180.0,
        ));
    } else {
        col = col.push(loading_indicator_row(
            c,
            &format!("Loading album \"{title}\"..."),
            state.spin_phase,
        ));
    }

    let sk = format!("album:{album_id}");
    scrollable(col)
        .height(Length::Fill)
        .on_scroll(move |vp| Message::ScrollChanged {
            key: sk.clone(),
            offset_y: vp.absolute_offset().y,
            viewport_h: vp.bounds().height,
        })
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_artist_detail<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    artist_id: &'a str,
    name: &'a str,
) -> Element<'a, Message> {
    let mut col = Column::new().spacing(16).padding([4, 8]);

    let mut hdr = Row::new().spacing(12).align_y(Alignment::Center);
    hdr = hdr.push(text(name).size(26).color(c.on_background));
    if let Some((subs, listeners, _)) = state.artist_cache.get(artist_id) {
        if let Some(s) = subs {
            hdr = hdr.push(text(s).size(13).color(c.on_surface_variant));
        }
        if let Some(l) = listeners {
            hdr = hdr.push(text(l).size(13).color(c.on_surface_variant));
        }
    }
    hdr = hdr.push(Space::new().width(Length::Fill));
    hdr = hdr.push(
        button(text("About Artist").size(12))
            .padding([6, 12])
            .style(tonal_btn(c.clone(), false, 14.0))
            .on_press(Message::Navigate(NavDestination::AboutArtist {
                id: artist_id.to_string(),
                name: name.to_string(),
            })),
    );
    hdr = hdr.push(
        button(text("Block Artist").size(12))
            .padding([6, 12])
            .style(danger_btn(c.clone(), 14.0))
            .on_press(Message::BlockArtist(
                artist_id.to_string(),
                name.to_string(),
            )),
    );
    col = col.push(hdr);

    if let Some((_, _, page)) = state.artist_cache.get(artist_id) {
        for sec in &page.sections {
            col = col.push(view_home_section(state, c, sec));
        }
    } else {
        col = col.push(loading_indicator_row(
            c,
            "Loading artist discography...",
            state.spin_phase,
        ));
    }

    scrollable(col)
        .height(Length::Fill)
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_about_artist<'a>(
    _state: &'a DesktopAppState,
    c: &MetroColors,
    artist_id: &'a str,
    name: &'a str,
) -> Element<'a, Message> {
    column![
        text(format!("About {name}"))
            .size(24)
            .color(c.on_background),
        text(format!("Channel / Browse ID: {artist_id}"))
            .size(13)
            .color(c.on_surface_variant),
        Space::new().height(Length::Fixed(8.0)),
        button(text("Back to Artist").size(13))
            .padding([8, 16])
            .style(tonal_btn(c.clone(), false, 14.0))
            .on_press(Message::NavigateBack),
    ]
    .spacing(10)
    .padding(12)
    .into()
}

pub fn view_playlist_detail<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    playlist_id: &'a str,
    title: &'a str,
) -> Element<'a, Message> {
    let mut col = Column::new().spacing(14).padding([4, 8]);
    if let Some((meta, page)) = state.playlist_cache.get(playlist_id) {
        let display_title = meta
            .as_ref()
            .map(|p| p.title.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(title);
        let thumb = meta
            .as_ref()
            .and_then(|p| p.thumbnail.as_deref())
            .and_then(|u| state.cover_handles.get(u).cloned());
        let songs: Vec<SongItem> = page
            .sections
            .iter()
            .flat_map(|s| s.items.iter())
            .filter_map(|it| match it {
                YTItem::Song(s) => Some(s.clone()),
                YTItem::Episode(ep) => Some(ep.to_song_item()),
                _ => None,
            })
            .collect();
        let author = meta
            .as_ref()
            .and_then(|p| p.author.as_deref())
            .unwrap_or("Playlist");
        col = col.push(detail_header(
            c,
            thumb,
            display_title,
            author,
            songs.clone(),
            Some(playlist_id.to_string()),
        ));
        let scroll_key = format!("playlist:{playlist_id}");
        col = col.push(song_rows_list_virtualized(
            state,
            c,
            songs,
            display_title,
            true,
            &scroll_key,
            180.0,
        ));
    } else {
        col = col.push(loading_indicator_row(
            c,
            &format!("Loading playlist \"{title}\"..."),
            state.spin_phase,
        ));
    }

    let sk = format!("playlist:{playlist_id}");
    scrollable(col)
        .height(Length::Fill)
        .on_scroll(move |vp| Message::ScrollChanged {
            key: sk.clone(),
            offset_y: vp.absolute_offset().y,
            viewport_h: vp.bounds().height,
        })
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_podcast_detail<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    podcast_id: &'a str,
    title: &'a str,
) -> Element<'a, Message> {
    view_playlist_detail(state, c, podcast_id, title)
}

pub fn view_browse_detail<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    browse_id: &'a str,
    title: &'a str,
    params: Option<&'a str>,
) -> Element<'a, Message> {
    let cache_key = browse_cache_key(browse_id, params);
    let page = state.browse_cache.get(&cache_key);
    let heading = page
        .and_then(|p| p.title.as_deref())
        .filter(|t| !t.is_empty())
        .unwrap_or(title);
    let mut col = Column::new().spacing(16).padding([4, 8]);
    col = col.push(text(heading).size(24).color(c.on_background));
    if let Some(page) = page {
        if page.sections.is_empty() {
            col = col.push(
                text("No items available in this category.")
                    .size(14)
                    .color(c.on_surface_variant),
            );
        } else {
            let single_section = page.sections.len() == 1;
            for sec in &page.sections {
                if single_section && sec.items.len() > 8 {
                    let all_songs_or_rows = sec
                        .items
                        .iter()
                        .all(|it| matches!(it, YTItem::Song(_) | YTItem::Episode(_)));
                    if all_songs_or_rows {
                        col = col.push(view_search_items_list(state, c, &sec.title, &sec.items));
                    } else {
                        if !sec.title.is_empty() {
                            col = col.push(text(&sec.title).size(18).color(c.on_surface));
                        }
                        let mut grid = Column::new().spacing(12);
                        for (row_idx, chunk) in sec.items.chunks(5).enumerate() {
                            let mut r = Row::new().spacing(12);
                            for (offset, item) in chunk.iter().enumerate() {
                                r = r.push(view_yt_item_card(
                                    state,
                                    c,
                                    item,
                                    sec,
                                    row_idx * 5 + offset,
                                ));
                            }
                            grid = grid.push(r);
                        }
                        col = col.push(grid);
                    }
                } else {
                    col = col.push(view_home_section(state, c, sec));
                }
            }
            if let Some(ref tok) = page.continuation {
                if state.browse_loading_key.as_deref() == Some(&cache_key) {
                    col = col.push(loading_indicator_row(
                        c,
                        "Loading more items...",
                        state.spin_phase,
                    ));
                } else {
                    col = col.push(
                        button(text("Load more").size(13))
                            .padding([8, 18])
                            .style(tonal_btn(c.clone(), false, 16.0))
                            .on_press(Message::LoadMoreBrowse(cache_key, tok.clone())),
                    );
                }
            }
        }
    } else {
        col = col.push(loading_indicator_row(
            c,
            "Loading content...",
            state.spin_phase,
        ));
    }
    scrollable(col)
        .height(Length::Fill)
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_auto_playlist<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    kind: AutoPlaylistKind,
) -> Element<'a, Message> {
    let (title, cover_handle, songs): (&str, image::Handle, Vec<SongItem>) = match kind {
        AutoPlaylistKind::Liked => {
            let list = state
                .ctrl
                .db
                .with_conn(|conn| liked_songs(conn, true))
                .unwrap_or_default()
                .iter()
                .map(metrolist_core::AppController::song_item_from_db)
                .collect();
            ("Liked Songs", assets::cover_liked_handle(), list)
        }
        AutoPlaylistKind::Downloaded => {
            let list = state
                .ctrl
                .db
                .with_conn(|conn| {
                    downloaded_songs(conn, metrolist_settings::SongSortType::CREATE_DATE, true)
                })
                .unwrap_or_default()
                .iter()
                .map(metrolist_core::AppController::song_item_from_db)
                .collect();
            ("Downloaded Songs", assets::cover_downloaded_handle(), list)
        }
        AutoPlaylistKind::Cached => {
            let list = state
                .ctrl
                .db
                .with_conn(|conn| all_cached_audio_by_kind(conn, KIND_CACHE))
                .unwrap_or_default()
                .into_iter()
                .map(|d| SongItem {
                    id: d.song_id,
                    title: d.title,
                    custom_title: None,
                    custom_artist: None,
                    thumbnail: d.thumbnail_url,
                    artists: vec![ArtistTiny {
                        id: None,
                        name: d.artist,
                        thumbnail: None,
                    }],
                    album: None,
                    duration: None,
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
                })
                .collect();
            ("Cached Songs", assets::cover_cached_handle(), list)
        }
        AutoPlaylistKind::Uploaded => {
            let list = state
                .lib_songs
                .iter()
                .filter(|s| s.song.is_uploaded)
                .map(metrolist_core::AppController::song_item_from_db)
                .collect();
            ("Uploaded Music", assets::cover_uploaded_handle(), list)
        }
        AutoPlaylistKind::Top50 => {
            let mut sorted = state.lib_songs.clone();
            sorted.sort_by_key(|a| std::cmp::Reverse(a.song.total_play_time));
            let list = sorted
                .iter()
                .take(50)
                .map(metrolist_core::AppController::song_item_from_db)
                .collect();
            ("Most Played Top 50", assets::cover_top100_handle(), list)
        }
        AutoPlaylistKind::EpisodesForLater => {
            let list = state
                .lib_songs
                .iter()
                .filter(|s| s.song.is_episode)
                .map(metrolist_core::AppController::song_item_from_db)
                .collect();
            ("Episodes for Later", assets::cover_episodes_handle(), list)
        }
    };

    let thumb = Some(cover_handle);
    let sub = format!("{} tracks", songs.len());
    let scroll_key = format!("auto:{kind:?}");
    let mut col = Column::new().spacing(14).padding([4, 8]);
    col = col.push(detail_header(c, thumb, title, &sub, songs.clone(), None));
    col = col.push(song_rows_list_virtualized(
        state,
        c,
        songs,
        title,
        true,
        &scroll_key,
        180.0,
    ));

    scrollable(col)
        .height(Length::Fill)
        .on_scroll(move |vp| Message::ScrollChanged {
            key: scroll_key.clone(),
            offset_y: vp.absolute_offset().y,
            viewport_h: vp.bounds().height,
        })
        .style(thin_scrollable_style(c.clone()))
        .into()
}

pub fn view_local_playlist<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    playlist_id: &'a str,
) -> Element<'a, Message> {
    let pl_title = state
        .lib_playlists
        .iter()
        .find(|p| p.playlist.id == playlist_id)
        .map(|p| p.playlist.name.as_str())
        .unwrap_or("Local Playlist");
    let songs: Vec<SongItem> = state
        .ctrl
        .db
        .with_conn(|conn| playlist_songs(conn, playlist_id))
        .unwrap_or_default()
        .iter()
        .map(|ps| metrolist_core::AppController::song_item_from_db(&ps.song))
        .collect();

    let sub = format!("{} songs", songs.len());
    let scroll_key = format!("local_pl:{playlist_id}");
    let mut col = Column::new().spacing(14).padding([4, 8]);
    col = col.push(detail_header(
        c,
        None,
        pl_title,
        &sub,
        songs.clone(),
        Some(playlist_id.to_string()),
    ));
    col = col.push(song_rows_list_virtualized(
        state,
        c,
        songs,
        pl_title,
        true,
        &scroll_key,
        180.0,
    ));

    scrollable(col)
        .height(Length::Fill)
        .on_scroll(move |vp| Message::ScrollChanged {
            key: scroll_key.clone(),
            offset_y: vp.absolute_offset().y,
            viewport_h: vp.bounds().height,
        })
        .style(thin_scrollable_style(c.clone()))
        .into()
}

fn detail_header<'a>(
    c: &MetroColors,
    thumb: Option<image::Handle>,
    title: &'a str,
    subtitle: &str,
    songs: Vec<SongItem>,
    playlist_id: Option<String>,
) -> Element<'a, Message> {
    let can_play = !songs.is_empty();
    let title_owned = title.to_string();
    container(
        row![
            cover_art_widget(thumb, 132.0, 16.0, title, c),
            Space::new().width(Length::Fixed(16.0)),
            column![
                text(title).size(26).color(c.on_surface),
                text(subtitle.to_string())
                    .size(14)
                    .color(c.on_surface_variant),
                Space::new().height(Length::Fixed(10.0)),
                row![
                    button(
                        row![
                            render_icon(Icon::Play, 18.0, c.on_primary),
                            text("Play").size(13),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 18])
                    .style(filled_btn(c.clone(), 18.0))
                    .on_press_maybe(can_play.then(|| Message::PlaySongList {
                        songs: songs.clone(),
                        start_index: 0,
                        source_title: Some(title_owned.clone()),
                        playlist_id: playlist_id.clone(),
                    })),
                    button(
                        row![
                            render_icon(Icon::Queue, 16.0, c.on_secondary_container),
                            text("Enqueue All").size(13),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 14])
                    .style(tonal_btn(c.clone(), false, 18.0))
                    .on_press_maybe(songs.first().cloned().map(Message::EnqueueNext)),
                ]
                .spacing(10),
            ]
            .spacing(4),
        ]
        .align_y(Alignment::Center)
        .padding(16),
    )
    .width(Length::Fill)
    .style(surface_container_style(c.surface_container_low, 18.0))
    .into()
}

pub fn song_rows_list_virtualized<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    songs: Vec<SongItem>,
    source_title: &str,
    show_cover: bool,
    scroll_key: &str,
    header_offset_px: f32,
) -> Element<'a, Message> {
    const ROW_HEIGHT: f32 = 54.0;
    const ROW_GAP: f32 = 6.0;
    const ROW_STRIDE: f32 = ROW_HEIGHT + ROW_GAP;
    let total = songs.len();
    let rel_scroll = (state.scroll_offset_for(scroll_key) - header_offset_px).max(0.0);
    let (start_idx, end_idx) =
        virtual_window_range(total, ROW_STRIDE, rel_scroll, state.main_viewport_height, 6);

    let mut list = Column::new().spacing(ROW_GAP);
    if start_idx > 0 {
        list = list
            .push(Space::new().height(Length::Fixed((start_idx as f32) * ROW_STRIDE - ROW_GAP)));
    }

    for (idx, s) in songs.iter().enumerate().take(end_idx).skip(start_idx) {
        let thumb = state.cover_for_song(s);
        let artists = s
            .custom_artist
            .as_deref()
            .filter(|a| !a.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                s.artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            });
        let display_title = s
            .custom_title
            .as_deref()
            .filter(|t| !t.is_empty())
            .unwrap_or(&s.title)
            .to_string();
        let dur = s.duration.map(format_duration_secs).unwrap_or_default();
        let is_current = state.current_song().is_some_and(|cur| cur.id == s.id);
        let in_lib = state.lib_songs.iter().any(|db_s| db_s.song.id == s.id);
        let dl_status = state.ctrl.downloads.status(&s.id);
        let songs_clone = songs.clone();
        let src_owned = source_title.to_string();
        let s_clone = s.clone();

        let lead_indicator: Element<'a, Message> = if is_current && state.stream_loading {
            container(loading_spinner(16.0, c.primary, state.spin_phase))
                .width(Length::Fixed(28.0))
                .align_x(Alignment::Center)
                .into()
        } else if is_current && (state.telemetry.is_playing || state.wave_amplitude_anim > 0.05) {
            container(equalizer_bars_widget(
                16.0,
                c.primary,
                state.spin_phase,
                state.telemetry.is_playing,
            ))
            .width(Length::Fixed(28.0))
            .align_x(Alignment::Center)
            .into()
        } else {
            container(
                text(format!("{:02}", idx + 1))
                    .size(13)
                    .color(if is_current {
                        c.primary
                    } else {
                        c.on_surface_variant
                    }),
            )
            .width(Length::Fixed(28.0))
            .align_x(Alignment::Center)
            .into()
        };

        let mut text_col = Column::new().spacing(2).width(Length::Fill);
        text_col = text_col.push(
            text(ellipsize(&display_title, 72))
                .size(14)
                .wrapping(text::Wrapping::None)
                .color(if is_current { c.primary } else { c.on_surface }),
        );
        if !artists.is_empty() {
            text_col = text_col.push(
                text(ellipsize(&artists, 72))
                    .size(12)
                    .wrapping(text::Wrapping::None)
                    .color(c.on_surface_variant),
            );
        }

        let mut play_row = Row::new()
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::Fill);
        if show_cover {
            play_row = play_row.push(cover_art_widget(thumb, 42.0, 8.0, &display_title, c));
        }
        play_row = play_row.push(container(text_col).width(Length::Fill).clip(true));
        if !dur.is_empty() {
            play_row = play_row.push(text(dur).size(12).color(c.on_surface_variant));
        }

        list = list.push(
            button(
                row![
                    lead_indicator,
                    container(play_row).width(Length::Fill).padding([6, 8]),
                    button(render_icon(Icon::Queue, 16.0, c.on_surface_variant))
                        .padding(6)
                        .style(ghost_btn(c.clone(), 8.0))
                        .on_press(Message::EnqueueNext(s_clone.clone())),
                    button(render_icon(
                        Icon::Library,
                        16.0,
                        if in_lib {
                            c.primary
                        } else {
                            c.on_surface_variant
                        },
                    ))
                    .padding(6)
                    .style(ghost_btn(c.clone(), 8.0))
                    .on_press(Message::ToggleSongInLibrary(s_clone.clone())),
                    button(render_icon(Icon::Add, 16.0, c.on_surface_variant))
                        .padding(6)
                        .style(ghost_btn(c.clone(), 8.0))
                        .on_press(Message::OpenModal(ModalOverlay::AddToPlaylist(Box::new(
                            s_clone.clone(),
                        )))),
                    button(render_icon(
                        match dl_status {
                            DownloadStatus::Downloaded => Icon::Check,
                            _ => Icon::CloudDownload,
                        },
                        16.0,
                        match dl_status {
                            DownloadStatus::Downloaded => c.primary,
                            _ => c.on_surface_variant,
                        },
                    ))
                    .padding(6)
                    .style(ghost_btn(c.clone(), 8.0))
                    .on_press(match dl_status {
                        DownloadStatus::Downloaded => Message::RemoveDownload(s_clone.id.clone()),
                        _ => Message::DownloadSong(s_clone.clone()),
                    }),
                    button(render_icon(Icon::Tune, 16.0, c.on_surface_variant))
                        .padding(6)
                        .style(ghost_btn(c.clone(), 8.0))
                        .on_press(Message::OpenMetadataEditor(s_clone)),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fixed(54.0))
            .padding([4, 10])
            .style(list_row_btn(c.clone(), is_current, 12.0))
            .on_press(Message::PlaySongList {
                songs: songs_clone,
                start_index: idx,
                source_title: Some(src_owned),
                playlist_id: None,
            }),
        );
    }

    if end_idx < total {
        let rem = total - end_idx;
        list = list.push(Space::new().height(Length::Fixed(
            ((rem as f32) * ROW_STRIDE - ROW_GAP).max(0.0),
        )));
    }
    list.into()
}
