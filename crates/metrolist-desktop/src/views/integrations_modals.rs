use iced::widget::{
    Canvas, Column, Row, Space, button, column, container, mouse_area, row, scrollable, slider,
    text, text_input,
};
use iced::{Alignment, Background, Border, Element, Length};
use metrolist_innertube::models::{ArtistTiny, SongItem};
use metrolist_integrations::cast::CastProtocol;
use metrolist_media::dsp::EqualizerPreset;
use metrolist_settings::keys::{GLOBAL_HOTKEYS_ENABLED, VARISPEED};
use metrolist_win::hotkeys::GlobalHotkeyAction;
use metrolist_win::webview::WebLoginTarget;

use crate::icons::{Icon, render_icon};
use crate::shortcuts::SHORTCUT_CATALOG;
use crate::state::{DesktopAppState, ListenTogetherUiAction, Message, NavDestination};
use crate::theme::{
    MetroColors, danger_btn, dialog_card_style, filled_btn, ghost_btn, outlined_btn,
    outlined_card_style, search_input_style, surface_container_style, thin_scrollable_style,
    tonal_btn,
};
use crate::widgets::{EqCurveCanvas, SpectrumCanvas, cover_art_widget, format_duration_secs};

fn modal_shell<'a>(
    c: &MetroColors,
    title: &'a str,
    width: f32,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    let header = row![
        text(title).size(19).color(c.on_surface),
        Space::new().width(Length::Fill),
        button(render_icon(Icon::Close, 18.0, c.on_surface_variant))
            .padding(6)
            .style(ghost_btn(c.clone(), 16.0))
            .on_press(Message::CloseModal),
    ]
    .align_y(Alignment::Center);

    let mc = c.clone();
    let card = container(column![header, body].spacing(16).padding(20))
        .width(Length::Fixed(width))
        .style(move |_| dialog_card_style(&mc));

    mouse_area(card).on_press(Message::Noop).into()
}

fn format_hz(freq: f64) -> String {
    if freq >= 1000.0 {
        let khz = freq / 1000.0;
        if (khz - khz.round()).abs() < 0.05 {
            format!("{}k", khz.round() as i32)
        } else {
            format!("{khz:.1}k")
        }
    } else {
        format!("{}", freq.round() as i32)
    }
}

pub fn view_equalizer_modal<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let eq_toggle: Element<'a, Message> = if state.eq_enabled {
        button(text("EQ Enabled").size(12))
            .padding([7, 14])
            .style(filled_btn(c.clone(), 16.0))
            .on_press(Message::ToggleEqualizer(false))
            .into()
    } else {
        button(text("EQ Bypassed").size(12))
            .padding([7, 14])
            .style(outlined_btn(c.clone(), false, 16.0))
            .on_press(Message::ToggleEqualizer(true))
            .into()
    };
    let toggle_row = row![
        eq_toggle,
        button(text("Import .txt").size(12))
            .padding([7, 12])
            .style(tonal_btn(c.clone(), false, 16.0))
            .on_press(Message::ImportEqualizerTxt),
        Space::new().width(Length::Fill),
        text(format!(
            "Profile: {}  |  Preamp: {:+.1} dB",
            state.eq_profile.name, state.eq_preamp_db
        ))
        .size(12)
        .color(c.on_surface_variant),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut presets_row = Row::new().spacing(6);
    for preset in EqualizerPreset::ALL {
        let label = preset.name_str();
        let active = state.eq_profile.name.eq_ignore_ascii_case(label);
        presets_row = presets_row.push(
            button(text(label).size(11))
                .padding([5, 10])
                .style(tonal_btn(c.clone(), active, 14.0))
                .on_press(Message::SelectEqPreset(*preset)),
        );
    }

    let curve = container(
        Canvas::new(EqCurveCanvas {
            profile: state.eq_profile.clone(),
            line_color: c.primary,
            grid_color: c.outline,
            fill_color: c.primary,
        })
        .width(Length::Fill)
        .height(Length::Fixed(110.0)),
    )
    .padding(8)
    .style(outlined_card_style(
        c.surface_container_low,
        c.outline_variant,
        12.0,
    ));

    let spectrum = container(
        Canvas::new(SpectrumCanvas {
            levels: state.telemetry.spectrum_levels,
            bar_color: c.tertiary,
            cap_color: c.primary,
        })
        .width(Length::Fill)
        .height(Length::Fixed(52.0)),
    )
    .padding(8)
    .style(surface_container_style(c.surface_container_low, 10.0));

    let preamp_row = row![
        text("Preamp")
            .size(12)
            .color(c.on_surface)
            .width(Length::Fixed(70.0)),
        slider(-12.0f32..=12.0f32, state.eq_preamp_db, Message::SetEqPreamp)
            .step(0.5f32)
            .width(Length::Fill),
        text(format!("{:+.1} dB", state.eq_preamp_db))
            .size(12)
            .color(c.on_surface_variant)
            .width(Length::Fixed(64.0)),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let mut bands_col = Column::new().spacing(6);
    for (idx, band) in state.eq_profile.bands.iter().take(12).enumerate() {
        let gain_f64 = band.gain;
        bands_col = bands_col.push(
            row![
                text(format!("{} Hz", format_hz(band.frequency)))
                    .size(12)
                    .color(c.on_surface)
                    .width(Length::Fixed(72.0)),
                slider(-15.0f64..=15.0f64, gain_f64, move |v| {
                    Message::SetEqBandGain(idx, v)
                })
                .step(0.5)
                .width(Length::Fill),
                text(format!("{gain_f64:+.1} dB"))
                    .size(12)
                    .color(c.on_surface_variant)
                    .width(Length::Fixed(64.0)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }

    let autoeq_bar = row![
        text_input("Search AutoEq headphones or IEMs...", &state.autoeq_query)
            .on_input(Message::AutoEqSearchChanged)
            .on_submit(Message::SearchAutoEq)
            .style(search_input_style(c.clone()))
            .padding([8, 12])
            .width(Length::Fill),
        button(text("Fetch Index").size(12))
            .padding([8, 14])
            .style(tonal_btn(c.clone(), false, 16.0))
            .on_press(Message::SearchAutoEq),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let q_lower = state.autoeq_query.trim().to_ascii_lowercase();
    let mut autoeq_list = Column::new().spacing(4);
    let mut shown = 0usize;
    for entry in &state.autoeq_results {
        if !q_lower.is_empty() && !entry.name.to_ascii_lowercase().contains(&q_lower) {
            continue;
        }
        shown += 1;
        if shown > 35 {
            break;
        }
        let cloned = entry.clone();
        autoeq_list = autoeq_list.push(
            container(
                row![
                    column![
                        text(&entry.name).size(13).color(c.on_surface),
                        text(format!("{} / {}", entry.source, entry.rig))
                            .size(11)
                            .color(c.on_surface_variant),
                    ]
                    .width(Length::Fill),
                    button(text("Apply").size(11))
                        .padding([5, 12])
                        .style(tonal_btn(c.clone(), false, 12.0))
                        .on_press(Message::ApplyAutoEqProfile(cloned)),
                ]
                .align_y(Alignment::Center)
                .padding([6, 10]),
            )
            .style(surface_container_style(c.surface_container_low, 10.0)),
        );
    }
    if shown == 0 {
        autoeq_list = autoeq_list.push(
            text(if state.autoeq_results.is_empty() {
                "Click 'Fetch Index' to load AutoEq profiles from GitHub."
            } else {
                "No AutoEq profiles matched your query."
            })
            .size(12)
            .color(c.on_surface_variant),
        );
    }

    let body = scrollable(
        column![
            toggle_row,
            scrollable(presets_row)
                .direction(scrollable::Direction::Horizontal(Default::default()))
                .style(thin_scrollable_style(c.clone())),
            curve,
            spectrum,
            preamp_row,
            bands_col,
            text("AutoEq Profiles").size(14).color(c.on_surface),
            autoeq_bar,
            container(
                scrollable(autoeq_list)
                    .height(Length::Fixed(160.0))
                    .style(thin_scrollable_style(c.clone())),
            )
            .padding(4)
            .style(surface_container_style(c.surface_container, 12.0)),
        ]
        .spacing(12),
    )
    .height(Length::Fixed(560.0))
    .style(thin_scrollable_style(c.clone()));

    modal_shell(c, "Parametric Equalizer & AutoEq", 660.0, body.into())
}

pub fn view_sleep_timer_modal<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let status_text = {
        let timer = state.ctrl.sleep_timer.lock().expect("sleep timer lock");
        if timer.stop_on_song_end() {
            "Active: Pausing when the current song finishes".to_string()
        } else if let Some(rem) = timer.remaining() {
            format!(
                "Active: {} remaining",
                format_duration_secs(rem.as_secs() as i64)
            )
        } else {
            "Sleep timer is off".to_string()
        }
    };

    let presets = [10u64, 15, 30, 45, 60];
    let mut grid = Row::new().spacing(8);
    for mins in presets {
        grid = grid.push(
            button(text(format!("{mins} min")).size(13))
                .padding([10, 14])
                .style(tonal_btn(c.clone(), false, 14.0))
                .on_press(Message::SetSleepTimerMinutes(mins)),
        );
    }

    let actions = row![
        button(text("End of Current Song").size(13))
            .padding([10, 14])
            .style(tonal_btn(c.clone(), false, 14.0))
            .on_press(Message::SetSleepTimerEndOfSong),
        Space::new().width(Length::Fill),
        button(text("Cancel Timer").size(13))
            .padding([10, 14])
            .style(danger_btn(c.clone(), 14.0))
            .on_press(Message::CancelSleepTimer),
    ]
    .align_y(Alignment::Center);

    let body = column![
        container(text(status_text).size(14).color(c.on_secondary_container))
            .padding(12)
            .width(Length::Fill)
            .style(surface_container_style(c.secondary_container, 12.0)),
        grid,
        actions,
    ]
    .spacing(14);

    modal_shell(c, "Sleep Timer", 440.0, body.into())
}

pub fn view_tempo_pitch_modal<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let varispeed = state.ctrl.settings.varispeed();
    let body = column![
        row![
            text("Playback Speed")
                .size(13)
                .color(c.on_surface)
                .width(Length::Fixed(120.0)),
            slider(
                0.5f32..=2.0f32,
                state.playback_speed,
                Message::SetPlaybackSpeed
            )
            .step(0.05f32)
            .width(Length::Fill),
            text(format!("{:.2}x", state.playback_speed))
                .size(13)
                .color(c.primary)
                .width(Length::Fixed(52.0)),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        row![
            text("Pitch Shift")
                .size(13)
                .color(c.on_surface)
                .width(Length::Fixed(120.0)),
            slider(
                0.5f32..=2.0f32,
                state.playback_pitch,
                Message::SetPlaybackPitch
            )
            .step(0.05f32)
            .width(Length::Fill),
            text(format!("{:.2}x", state.playback_pitch))
                .size(13)
                .color(c.primary)
                .width(Length::Fixed(52.0)),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        row![
            button(
                text(if varispeed {
                    "Varispeed: On"
                } else {
                    "Varispeed: Off"
                })
                .size(12)
            )
            .padding([7, 12])
            .style(tonal_btn(c.clone(), varispeed, 14.0))
            .on_press(Message::SetBoolSetting(VARISPEED, !varispeed)),
            Space::new().width(Length::Fill),
            button(text("Reset (1.00x)").size(12))
                .padding([7, 14])
                .style(outlined_btn(c.clone(), false, 14.0))
                .on_press(Message::ResetTempoPitch),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(16);

    modal_shell(c, "Tempo & Pitch", 450.0, body.into())
}

pub fn view_recognition_modal<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let mic_btn = button(
        row![
            render_icon(Icon::Mic, 18.0, c.on_primary),
            text(if state.recognizing_mic {
                "Listening (microphone capture)..."
            } else {
                "Identify Music from Microphone"
            })
            .size(13),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([10, 16])
    .style(filled_btn(c.clone(), 16.0))
    .on_press_maybe((!state.recognizing_mic).then_some(Message::StartMicRecognition));

    let mut hist_col = Column::new().spacing(8);
    if state.recognition_history.is_empty() {
        hist_col = hist_col.push(
            text("No recognized songs saved yet.")
                .size(13)
                .color(c.on_surface_variant),
        );
    } else {
        for rec in state.recognition_history.iter().take(25) {
            let thumb = rec
                .cover_art_url
                .as_deref()
                .and_then(|u| state.cover_handles.get(u).cloned());
            let song_opt = rec.youtube_video_id.clone().map(|vid| SongItem {
                id: vid,
                title: rec.title.clone(),
                custom_title: None,
                custom_artist: None,
                thumbnail: rec.cover_art_url.clone(),
                artists: vec![ArtistTiny {
                    id: None,
                    name: rec.artist.clone(),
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
            });
            let action_btn = if let Some(song) = song_opt {
                button(render_icon(Icon::Play, 16.0, c.on_secondary_container))
                    .padding(8)
                    .style(tonal_btn(c.clone(), false, 14.0))
                    .on_press(Message::PlaySongList {
                        songs: vec![song],
                        start_index: 0,
                        source_title: Some("Song Recognition".into()),
                        playlist_id: None,
                    })
            } else {
                button(render_icon(Icon::Search, 16.0, c.on_secondary_container))
                    .padding(8)
                    .style(tonal_btn(c.clone(), false, 14.0))
                    .on_press(Message::Navigate(NavDestination::Search(format!(
                        "{} {}",
                        rec.artist, rec.title
                    ))))
            };

            hist_col = hist_col.push(
                container(
                    row![
                        cover_art_widget(thumb, 44.0, 8.0, &rec.title, c),
                        column![
                            text(&rec.title).size(13).color(c.on_surface),
                            text(&rec.artist).size(12).color(c.on_surface_variant),
                        ]
                        .width(Length::Fill),
                        action_btn,
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .padding(8),
                )
                .style(surface_container_style(c.surface_container_low, 12.0)),
            );
        }
    }

    let body = column![
        mic_btn,
        text("Recognition History").size(14).color(c.on_surface),
        scrollable(hist_col)
            .height(Length::Fixed(300.0))
            .style(thin_scrollable_style(c.clone())),
    ]
    .spacing(12);

    modal_shell(c, "Music Recognition", 520.0, body.into())
}

pub fn view_device_connect_modal<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let top = row![
        button(
            row![
                render_icon(Icon::Refresh, 16.0, c.on_primary),
                text("Scan LAN Peers").size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 14])
        .style(filled_btn(c.clone(), 16.0))
        .on_press(Message::DiscoverDeviceConnectPeers),
        Space::new().width(Length::Fill),
        text(&state.dc_status).size(12).color(c.on_surface_variant),
    ]
    .align_y(Alignment::Center);

    let mut list = Column::new().spacing(8);
    if state.dc_peers.is_empty() {
        list = list.push(
            text("No Metrowave Device Connect peers discovered on local network yet.")
                .size(13)
                .color(c.on_surface_variant),
        );
    } else {
        for peer in &state.dc_peers {
            let cloned = peer.clone();
            list = list.push(
                container(
                    row![
                        render_icon(Icon::Devices, 20.0, c.primary),
                        column![
                            text(&peer.device_name).size(14).color(c.on_surface),
                            text(format!(
                                "{} ({}:{})",
                                peer.device_type.wire_name(),
                                peer.host,
                                peer.port
                            ))
                            .size(11)
                            .color(c.on_surface_variant),
                        ]
                        .width(Length::Fill),
                        button(text("Connect").size(12))
                            .padding([6, 14])
                            .style(tonal_btn(c.clone(), false, 14.0))
                            .on_press(Message::ConnectDevicePeer(cloned)),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .padding(10),
                )
                .style(surface_container_style(c.surface_container_low, 12.0)),
            );
        }
    }

    let body = column![
        top,
        scrollable(list)
            .height(Length::Fixed(240.0))
            .style(thin_scrollable_style(c.clone())),
    ]
    .spacing(12);

    modal_shell(c, "Device Connect (LAN Handoff)", 480.0, body.into())
}

pub fn view_cast_picker_modal<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let mut controls = Row::new().spacing(8).align_y(Alignment::Center);
    controls = controls.push(
        button(
            row![
                render_icon(Icon::Cast, 16.0, c.on_primary),
                text("Scan Cast / DLNA / FCast").size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 14])
        .style(filled_btn(c.clone(), 16.0))
        .on_press(Message::ScanCastDevices),
    );
    controls = controls.push(Space::new().width(Length::Fill));
    if let Some(ref active) = state.active_cast_device {
        controls = controls.push(text(format!("Casting: {active}")).size(12).color(c.primary));
        controls = controls.push(
            button(text("Disconnect").size(12))
                .padding([6, 12])
                .style(danger_btn(c.clone(), 14.0))
                .on_press(Message::StopCasting),
        );
    }

    let mut list = Column::new().spacing(8);
    if state.cast_devices.is_empty() {
        list = list.push(
            text("Click Scan to find Google Cast, DLNA, and FCast receivers on your network.")
                .size(13)
                .color(c.on_surface_variant),
        );
    } else {
        for dev in &state.cast_devices {
            let proto = match dev.protocol {
                CastProtocol::GoogleCast => "Google Cast",
                CastProtocol::Dlna => "DLNA",
                CastProtocol::Fcast => "FCast",
            };
            let cloned = dev.clone();
            list = list.push(
                container(
                    row![
                        render_icon(Icon::Cast, 18.0, c.primary),
                        column![
                            text(&dev.name).size(14).color(c.on_surface),
                            text(format!("{proto} | {}:{}", dev.host, dev.port))
                                .size(11)
                                .color(c.on_surface_variant),
                        ]
                        .width(Length::Fill),
                        button(text("Cast").size(12))
                            .padding([6, 14])
                            .style(tonal_btn(c.clone(), false, 14.0))
                            .on_press(Message::CastToDevice(cloned)),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .padding(10),
                )
                .style(surface_container_style(c.surface_container_low, 12.0)),
            );
        }
    }

    let body = column![
        controls,
        scrollable(list)
            .height(Length::Fixed(250.0))
            .style(thin_scrollable_style(c.clone())),
    ]
    .spacing(12);

    modal_shell(c, "Cast to Device", 500.0, body.into())
}

pub fn view_shortcuts_modal<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let mut rows = Column::new().spacing(8);

    let gh_enabled = state.ctrl.settings.get_bool(GLOBAL_HOTKEYS_ENABLED, true);
    rows = rows.push(
        row![
            text("Global Windows Hotkeys").size(14).color(c.primary),
            Space::new().width(Length::Fill),
            button(text(if gh_enabled { "Enabled" } else { "Disabled" }).size(11))
                .padding([4, 10])
                .style(tonal_btn(c.clone(), gh_enabled, 10.0))
                .on_press(Message::SetBoolSetting(GLOBAL_HOTKEYS_ENABLED, !gh_enabled)),
            button(text("Reset Defaults").size(11))
                .padding([4, 10])
                .style(outlined_btn(c.clone(), false, 10.0))
                .on_press(Message::ResetDefaultHotkeys),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );
    if !state.hotkey_conflicts.is_empty() {
        rows = rows.push(
            text(format!(
                "Hotkey conflict(s) in OS: {}",
                state.hotkey_conflicts.join(", ")
            ))
            .size(11)
            .color(c.error),
        );
    }

    for &action in GlobalHotkeyAction::ALL {
        let recording = state.recording_hotkey_for == Some(action);
        let binding = state
            .global_hotkeys
            .get(&action)
            .map(String::as_str)
            .unwrap_or(action.default_shortcut());
        rows = rows.push(
            row![
                text("Global")
                    .size(11)
                    .color(c.primary)
                    .width(Length::Fixed(72.0)),
                text(action.label())
                    .size(13)
                    .color(c.on_surface)
                    .width(Length::Fill),
                button(
                    text(if recording {
                        "Press combo (Esc cancels)..."
                    } else {
                        binding
                    })
                    .size(11)
                )
                .padding([4, 10])
                .style(tonal_btn(c.clone(), recording, 8.0))
                .on_press(if recording {
                    Message::CancelRecordHotkey
                } else {
                    Message::BeginRecordHotkey(action)
                }),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }

    rows = rows.push(Space::new().height(Length::Fixed(8.0)));
    rows = rows.push(text("In-App Keyboard Shortcuts").size(14).color(c.primary));

    for entry in SHORTCUT_CATALOG {
        let mc = c.clone();
        rows = rows.push(
            row![
                text(entry.category)
                    .size(11)
                    .color(c.primary)
                    .width(Length::Fixed(72.0)),
                text(entry.label)
                    .size(13)
                    .color(c.on_surface)
                    .width(Length::Fill),
                container(text(entry.keys).size(11).color(c.on_surface))
                    .padding([3, 8])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(mc.surface_container_highest)),
                        border: Border {
                            color: mc.outline_variant,
                            width: 1.0,
                            radius: 6.0.into(),
                        },
                        ..Default::default()
                    }),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }

    let body = scrollable(rows)
        .height(Length::Fixed(460.0))
        .style(thin_scrollable_style(c.clone()));
    modal_shell(c, "Shortcuts & Global Hotkeys", 580.0, body.into())
}

pub fn view_logs_modal<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let top = row![
        button(
            row![
                render_icon(Icon::Refresh, 15.0, c.on_secondary_container),
                text("Reload Logs").size(12),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(tonal_btn(c.clone(), false, 14.0))
        .on_press(Message::ReloadLogs),
        button(text("Clear Crash Reports").size(12))
            .padding([6, 12])
            .style(danger_btn(c.clone(), 14.0))
            .on_press(Message::ClearCrashReports),
        Space::new().width(Length::Fill),
        text(format!("{} crash report(s)", state.crash_reports.len()))
            .size(12)
            .color(c.on_surface_variant),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let log_text = if state.app_log_tail.trim().is_empty() {
        "Application log is empty."
    } else {
        state.app_log_tail.as_str()
    };

    let body = column![
        top,
        container(
            scrollable(text(log_text).size(11).color(c.on_surface))
                .height(Length::Fixed(380.0))
                .style(thin_scrollable_style(c.clone())),
        )
        .padding(12)
        .width(Length::Fill)
        .style(surface_container_style(c.surface_container_lowest, 12.0)),
    ]
    .spacing(12);

    modal_shell(c, "Diagnostics & Logs", 680.0, body.into())
}

pub fn view_crash_modal<'a>(state: &'a DesktopAppState, c: &MetroColors) -> Element<'a, Message> {
    let mut reports_col = Column::new().spacing(10);
    if let Some(latest) = state.crash_reports.first() {
        reports_col = reports_col.push(
            text(format!(
                "An unexpected shutdown was detected on the previous session (v{}, {}).",
                latest.version, latest.platform
            ))
            .size(13)
            .color(c.on_surface),
        );
        reports_col = reports_col.push(
            container(
                scrollable(text(&latest.stack_trace).size(11).color(c.error))
                    .height(Length::Fixed(180.0))
                    .style(thin_scrollable_style(c.clone())),
            )
            .padding(10)
            .width(Length::Fill)
            .style(surface_container_style(c.surface_container_lowest, 10.0)),
        );
    } else {
        reports_col = reports_col.push(
            text("Previous session ended unexpectedly; local queue state has been recovered.")
                .size(13)
                .color(c.on_surface),
        );
    }

    let actions = row![
        button(text("Clear Reports").size(12))
            .padding([8, 14])
            .style(danger_btn(c.clone(), 14.0))
            .on_press(Message::ClearCrashReports),
        Space::new().width(Length::Fill),
        button(text("Dismiss").size(12))
            .padding([8, 16])
            .style(filled_btn(c.clone(), 14.0))
            .on_press(Message::DismissCrashReport),
    ]
    .align_y(Alignment::Center);

    let body = column![reports_col, actions].spacing(14);
    modal_shell(c, "Session Recovery", 560.0, body.into())
}

pub fn view_onboarding_modal<'a>(
    _state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let body = column![
        text(if cfg!(target_os = "macos") {
            "Welcome to Metrowave for macOS"
        } else if cfg!(target_os = "linux") {
            "Welcome to Metrowave for Linux"
        } else {
            "Welcome to Metrowave for Windows"
        })
            .size(16)
            .color(c.on_surface),
        text("Stream music from YouTube Music, organize local audio folders, customize dynamic Material You themes, and tune playback with the 12-band parametric equalizer.")
            .size(13)
            .color(c.on_surface_variant),
        row![
            button(text("Sign in with YouTube Music").size(13))
                .padding([9, 16])
                .style(tonal_btn(c.clone(), false, 16.0))
                .on_press(Message::OpenWebLogin(WebLoginTarget::YouTubeMusic)),
            Space::new().width(Length::Fill),
            button(text("Start Listening").size(13))
                .padding([9, 18])
                .style(filled_btn(c.clone(), 16.0))
                .on_press(Message::FinishOnboarding),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(16);

    modal_shell(c, "Metrowave", 480.0, body.into())
}

pub fn view_metadata_editor_modal<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    original_title: &'a str,
    original_artist: &'a str,
) -> Element<'a, Message> {
    let body = column![
        text(format!("Original: {original_title} by {original_artist}"))
            .size(12)
            .color(c.on_surface_variant),
        text("Custom Title").size(12).color(c.on_surface),
        text_input(
            "Leave empty to keep original title",
            &state.metadata_title_input
        )
        .on_input(Message::MetadataTitleChanged)
        .style(search_input_style(c.clone()))
        .padding([8, 12]),
        text("Custom Artist").size(12).color(c.on_surface),
        text_input(
            "Leave empty to keep original artist",
            &state.metadata_artist_input
        )
        .on_input(Message::MetadataArtistChanged)
        .style(search_input_style(c.clone()))
        .padding([8, 12]),
        row![
            Space::new().width(Length::Fill),
            button(text("Cancel").size(12))
                .padding([8, 14])
                .style(ghost_btn(c.clone(), 14.0))
                .on_press(Message::CloseModal),
            button(text("Save Metadata").size(12))
                .padding([8, 16])
                .style(filled_btn(c.clone(), 14.0))
                .on_press(Message::SaveSongMetadata),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(10);

    modal_shell(c, "Edit Song Metadata", 440.0, body.into())
}

pub fn view_add_to_playlist_modal<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
    song: &'a SongItem,
) -> Element<'a, Message> {
    let mut list = Column::new().spacing(8);
    if state.lib_playlists.is_empty() {
        list = list.push(
            text("No local playlists yet. Create one below.")
                .size(13)
                .color(c.on_surface_variant),
        );
    } else {
        for pl in &state.lib_playlists {
            let pl_id = pl.playlist.id.clone();
            let cloned_song = song.clone();
            list = list.push(
                button(
                    row![
                        render_icon(Icon::Queue, 18.0, c.primary),
                        column![
                            text(&pl.playlist.name).size(14).color(c.on_surface),
                            text(format!("{} songs", pl.song_count))
                                .size(11)
                                .color(c.on_surface_variant),
                        ]
                        .width(Length::Fill),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .padding(6),
                )
                .width(Length::Fill)
                .style(tonal_btn(c.clone(), false, 12.0))
                .on_press(Message::AddSongToLocalPlaylist {
                    playlist_id: pl_id,
                    song: cloned_song,
                }),
            );
        }
    }

    let body = column![
        text(format!("Add '{}' to playlist", song.title))
            .size(13)
            .color(c.on_surface_variant),
        scrollable(list)
            .height(Length::Fixed(220.0))
            .style(thin_scrollable_style(c.clone())),
        row![
            button(
                row![
                    render_icon(Icon::Add, 16.0, c.on_secondary_container),
                    text("New Playlist").size(12),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([8, 12])
            .style(tonal_btn(c.clone(), false, 14.0))
            .on_press(Message::OpenModal(
                crate::state::ModalOverlay::CreatePlaylist
            )),
            Space::new().width(Length::Fill),
            button(text("Done").size(12))
                .padding([8, 16])
                .style(ghost_btn(c.clone(), 14.0))
                .on_press(Message::CloseModal),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(12);

    modal_shell(c, "Add to Playlist", 420.0, body.into())
}

pub fn view_create_playlist_modal<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let can_create = !state.create_playlist_name.trim().is_empty();
    let body = column![
        text("Playlist Name").size(12).color(c.on_surface_variant),
        text_input("Enter playlist title...", &state.create_playlist_name)
            .on_input(Message::CreatePlaylistNameChanged)
            .on_submit(Message::ConfirmCreatePlaylist)
            .style(search_input_style(c.clone()))
            .padding([8, 12]),
        row![
            Space::new().width(Length::Fill),
            button(text("Cancel").size(12))
                .padding([8, 14])
                .style(ghost_btn(c.clone(), 14.0))
                .on_press(Message::CloseModal),
            button(text("Create").size(12))
                .padding([8, 16])
                .style(filled_btn(c.clone(), 14.0))
                .on_press_maybe(can_create.then_some(Message::ConfirmCreatePlaylist)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12);

    modal_shell(c, "Create Playlist", 400.0, body.into())
}

pub fn view_listen_together_screen<'a>(
    state: &'a DesktopAppState,
    c: &MetroColors,
) -> Element<'a, Message> {
    let mut col = Column::new().spacing(16).padding([4, 8]);
    let server_url = state.ctrl.settings.listen_together_server_url();

    col = col.push(
        row![
            text("Listen Together").size(24).color(c.on_background),
            Space::new().width(Length::Fill),
            text(format!("Server: {server_url}"))
                .size(12)
                .color(c.on_surface_variant),
        ]
        .align_y(Alignment::Center),
    );

    let room_controls = container(
        row![
            button(
                row![
                    render_icon(Icon::ListenTogether, 16.0, c.on_primary),
                    text("Create Room").size(13),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([9, 16])
            .style(filled_btn(c.clone(), 16.0))
            .on_press(Message::ListenTogetherAction(
                ListenTogetherUiAction::Create
            )),
            text_input("Room code (e.g. ABCD-1234)", &state.lt_room_code_input)
                .on_input(Message::ListenTogetherRoomCodeInput)
                .style(search_input_style(c.clone()))
                .padding([8, 12])
                .width(Length::Fixed(220.0)),
            button(text("Join Room").size(13))
                .padding([9, 16])
                .style(tonal_btn(c.clone(), false, 16.0))
                .on_press(Message::ListenTogetherAction(ListenTogetherUiAction::Join)),
            Space::new().width(Length::Fill),
            button(text("Leave").size(13))
                .padding([9, 14])
                .style(danger_btn(c.clone(), 16.0))
                .on_press_maybe(
                    state
                        .lt_room_state
                        .as_ref()
                        .map(|_| Message::ListenTogetherAction(ListenTogetherUiAction::Leave)),
                ),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding(14)
    .style(surface_container_style(c.surface_container_low, 16.0));
    col = col.push(room_controls);

    if !state.lt_status.is_empty() {
        col = col.push(
            container(
                text(&state.lt_status)
                    .size(13)
                    .color(c.on_secondary_container),
            )
            .padding([10, 14])
            .width(Length::Fill)
            .style(surface_container_style(c.secondary_container, 12.0)),
        );
    }

    if let Some(ref room) = state.lt_room_state {
        let mut participants = Column::new().spacing(6);
        for user in &room.users {
            let role = if user.is_host { "Host" } else { "Listener" };
            let status = if user.is_connected { "Online" } else { "Away" };
            participants = participants.push(
                container(
                    row![
                        text(&user.username)
                            .size(13)
                            .color(c.on_surface)
                            .width(Length::Fill),
                        text(format!("{role} | {status}"))
                            .size(11)
                            .color(c.on_surface_variant),
                    ]
                    .padding([8, 10]),
                )
                .style(surface_container_style(c.surface_container, 10.0)),
            );
        }

        let mut shared_q = Column::new().spacing(6);
        if room.queue.is_empty() {
            shared_q = shared_q.push(
                text("Shared room queue is empty.")
                    .size(13)
                    .color(c.on_surface_variant),
            );
        } else {
            for tr in &room.queue {
                shared_q = shared_q.push(
                    container(
                        row![
                            column![
                                text(&tr.title).size(13).color(c.on_surface),
                                text(&tr.artist).size(11).color(c.on_surface_variant),
                            ]
                            .width(Length::Fill),
                        ]
                        .padding([8, 10]),
                    )
                    .style(surface_container_style(c.surface_container, 10.0)),
                );
            }
        }

        col = col.push(
            row![
                container(
                    column![
                        text(format!("Room {}", room.room_code))
                            .size(16)
                            .color(c.on_surface),
                        text(if room.is_playing { "Playing" } else { "Paused" })
                            .size(12)
                            .color(c.primary),
                        participants,
                    ]
                    .spacing(10),
                )
                .padding(14)
                .width(Length::FillPortion(1))
                .style(outlined_card_style(
                    c.surface_container_low,
                    c.outline_variant,
                    16.0,
                )),
                container(
                    column![
                        text(format!("Shared Queue ({})", room.queue.len()))
                            .size(16)
                            .color(c.on_surface),
                        shared_q,
                    ]
                    .spacing(10),
                )
                .padding(14)
                .width(Length::FillPortion(2))
                .style(outlined_card_style(
                    c.surface_container_low,
                    c.outline_variant,
                    16.0,
                )),
            ]
            .spacing(14),
        );
    }

    scrollable(col)
        .height(Length::Fill)
        .style(thin_scrollable_style(c.clone()))
        .into()
}
