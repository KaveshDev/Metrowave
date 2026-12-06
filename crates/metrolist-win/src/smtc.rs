use crate::error::Result;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtcButtonEvent {
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Rewind,
    FastForward,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SmtcMetadataUpdate {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmtcPlaybackUpdate {
    pub has_track: bool,
    pub is_playing: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
}

#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
enum SmtcCommand {
    SetMetadata(SmtcMetadataUpdate),
    SetPlayback(SmtcPlaybackUpdate),
    Shutdown,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
    use windows::Media::Playback::MediaPlayer;
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
        SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties,
    };
    use windows::Storage::Streams::RandomAccessStreamReference;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    use windows::core::{HSTRING, Ref};

    /// Manages Windows System Media Transport Controls (SMTC) on a dedicated WinRT MTA worker thread.
    pub struct WindowsSmtcController {
        tx: std::sync::mpsc::Sender<SmtcCommand>,
    }

    impl WindowsSmtcController {
        pub fn start(event_tx: mpsc::UnboundedSender<SmtcButtonEvent>) -> Result<Self> {
            let (tx, rx) = std::sync::mpsc::channel::<SmtcCommand>();
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<()>>();

            std::thread::Builder::new()
                .name("WindowsSMTC-MTA".into())
                .spawn(move || {
                    let init = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
                    if let Err(e) = init {
                        let _ = ready_tx.send(Err(e.into()));
                        return;
                    }

                    let result = (|| -> Result<MediaPlayer> {
                        let player = MediaPlayer::new()?;
                        let cmd_mgr = player.CommandManager()?;
                        cmd_mgr.SetIsEnabled(false)?;

                        let smtc = player.SystemMediaTransportControls()?;
                        smtc.SetIsEnabled(true)?;
                        smtc.SetIsPlayEnabled(true)?;
                        smtc.SetIsPauseEnabled(true)?;
                        smtc.SetIsStopEnabled(true)?;
                        smtc.SetIsNextEnabled(true)?;
                        smtc.SetIsPreviousEnabled(true)?;
                        smtc.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;

                        let handler_tx = event_tx.clone();
                        let _token =
                            smtc.ButtonPressed(&TypedEventHandler::<
                                SystemMediaTransportControls,
                                SystemMediaTransportControlsButtonPressedEventArgs,
                            >::new(
                                move |_,
                                      args: Ref<
                                    SystemMediaTransportControlsButtonPressedEventArgs,
                                >| {
                                    if let Ok(a) = args.ok()
                                        && let Ok(btn) = a.Button()
                                    {
                                        let ev = match btn {
                                            SystemMediaTransportControlsButton::Play => {
                                                Some(SmtcButtonEvent::Play)
                                            }
                                            SystemMediaTransportControlsButton::Pause => {
                                                Some(SmtcButtonEvent::Pause)
                                            }
                                            SystemMediaTransportControlsButton::Stop => {
                                                Some(SmtcButtonEvent::Stop)
                                            }
                                            SystemMediaTransportControlsButton::Next => {
                                                Some(SmtcButtonEvent::Next)
                                            }
                                            SystemMediaTransportControlsButton::Previous => {
                                                Some(SmtcButtonEvent::Previous)
                                            }
                                            SystemMediaTransportControlsButton::Rewind => {
                                                Some(SmtcButtonEvent::Rewind)
                                            }
                                            SystemMediaTransportControlsButton::FastForward => {
                                                Some(SmtcButtonEvent::FastForward)
                                            }
                                            _ => None,
                                        };
                                        if let Some(e) = ev {
                                            let _ = handler_tx.send(e);
                                        }
                                    }
                                    Ok(())
                                },
                            ))?;

                        Ok(player)
                    })();

                    let player = match result {
                        Ok(p) => {
                            let _ = ready_tx.send(Ok(()));
                            p
                        }
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            unsafe { RoUninitialize() };
                            return;
                        }
                    };

                    let Ok(smtc) = player.SystemMediaTransportControls() else {
                        unsafe { RoUninitialize() };
                        return;
                    };

                    while let Ok(cmd) = rx.recv() {
                        match cmd {
                            SmtcCommand::SetMetadata(meta) => {
                                if let Ok(updater) = smtc.DisplayUpdater() {
                                    let _ = updater.ClearAll();
                                    let _ = updater.SetType(MediaPlaybackType::Music);
                                    if let Ok(music) = updater.MusicProperties() {
                                        let _ = music.SetTitle(&HSTRING::from(&meta.title));
                                        let _ = music.SetArtist(&HSTRING::from(&meta.artist));
                                        let _ = music.SetAlbumTitle(&HSTRING::from(&meta.album));
                                    }
                                    if let Some(url) = meta.artwork_url.as_deref().filter(|u| {
                                        u.starts_with("https://")
                                            || u.starts_with("http://")
                                            || u.starts_with("file://")
                                    }) && let Ok(uri) = Uri::CreateUri(&HSTRING::from(url))
                                        && let Ok(stream_ref) =
                                            RandomAccessStreamReference::CreateFromUri(&uri)
                                    {
                                        let _ = updater.SetThumbnail(&stream_ref);
                                    }
                                    let _ = updater.Update();
                                }
                            }
                            SmtcCommand::SetPlayback(pb) => {
                                let status = if !pb.has_track {
                                    MediaPlaybackStatus::Stopped
                                } else if pb.is_playing {
                                    MediaPlaybackStatus::Playing
                                } else {
                                    MediaPlaybackStatus::Paused
                                };
                                let _ = smtc.SetPlaybackStatus(status);
                                let _ = smtc.SetIsNextEnabled(pb.can_next);
                                let _ = smtc.SetIsPreviousEnabled(pb.can_previous);

                                if let Ok(timeline) =
                                    SystemMediaTransportControlsTimelineProperties::new()
                                {
                                    let ticks = |ms: i64| TimeSpan {
                                        duration: ms.max(0).saturating_mul(10_000),
                                    };
                                    let _ = timeline.SetStartTime(ticks(0));
                                    let _ = timeline.SetMinSeekTime(ticks(0));
                                    let dur = pb.duration_ms.max(0);
                                    let _ = timeline.SetEndTime(ticks(dur));
                                    let _ = timeline.SetMaxSeekTime(ticks(dur));
                                    let _ = timeline.SetPosition(ticks(pb.position_ms.min(dur)));
                                    let _ = smtc.UpdateTimelineProperties(&timeline);
                                }
                            }
                            SmtcCommand::Shutdown => break,
                        }
                    }

                    let _ = smtc.SetIsEnabled(false);
                    drop(smtc);
                    drop(player);
                    unsafe { RoUninitialize() };
                })?;

            ready_rx
                .recv()
                .map_err(|_| crate::error::WinError::Tray("SMTC thread aborted".into()))??;
            Ok(Self { tx })
        }

        pub fn update_metadata(&self, meta: SmtcMetadataUpdate) {
            let _ = self.tx.send(SmtcCommand::SetMetadata(meta));
        }

        pub fn update_playback(&self, pb: SmtcPlaybackUpdate) {
            let _ = self.tx.send(SmtcCommand::SetPlayback(pb));
        }
    }

    impl Drop for WindowsSmtcController {
        fn drop(&mut self) {
            let _ = self.tx.send(SmtcCommand::Shutdown);
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use crate::error::WinError;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use zbus::interface;
    use zbus::zvariant::{ObjectPath, OwnedValue, Value};

    #[derive(Clone, Default)]
    struct MprisState {
        metadata: SmtcMetadataUpdate,
        has_track: bool,
        is_playing: bool,
        can_next: bool,
        can_previous: bool,
        position_ms: i64,
        duration_ms: i64,
    }

    struct MprisRoot;

    #[interface(name = "org.mpris.MediaPlayer2")]
    impl MprisRoot {
        fn raise(&self) {}
        fn quit(&self) {}

        #[zbus(property)]
        fn can_quit(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn can_raise(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn has_track_list(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn identity(&self) -> &'static str {
            "Metrowave"
        }

        #[zbus(property)]
        fn desktop_entry(&self) -> &'static str {
            "com.kavesh.metrowave"
        }

        #[zbus(property)]
        fn supported_uri_schemes(&self) -> Vec<&'static str> {
            vec!["metrolist", "metrolist-auth"]
        }

        #[zbus(property)]
        fn supported_mime_types(&self) -> Vec<&'static str> {
            vec![
                "audio/mpeg",
                "audio/mp4",
                "audio/ogg",
                "audio/flac",
                "audio/webm",
            ]
        }
    }

    struct MprisPlayer {
        state: Arc<Mutex<MprisState>>,
        event_tx: mpsc::UnboundedSender<SmtcButtonEvent>,
    }

    #[interface(name = "org.mpris.MediaPlayer2.Player")]
    impl MprisPlayer {
        fn next(&self) {
            let _ = self.event_tx.send(SmtcButtonEvent::Next);
        }

        fn previous(&self) {
            let _ = self.event_tx.send(SmtcButtonEvent::Previous);
        }

        fn pause(&self) {
            let _ = self.event_tx.send(SmtcButtonEvent::Pause);
        }

        fn play_pause(&self) {
            let playing = self.state.lock().map(|s| s.is_playing).unwrap_or(false);
            let _ = self.event_tx.send(if playing {
                SmtcButtonEvent::Pause
            } else {
                SmtcButtonEvent::Play
            });
        }

        fn stop(&self) {
            let _ = self.event_tx.send(SmtcButtonEvent::Stop);
        }

        fn play(&self) {
            let _ = self.event_tx.send(SmtcButtonEvent::Play);
        }

        fn seek(&self, offset: i64) {
            let _ = self.event_tx.send(if offset >= 0 {
                SmtcButtonEvent::FastForward
            } else {
                SmtcButtonEvent::Rewind
            });
        }

        #[zbus(property)]
        fn playback_status(&self) -> &'static str {
            let guard = self.state.lock();
            match guard {
                Ok(st) if !st.has_track => "Stopped",
                Ok(st) if st.is_playing => "Playing",
                Ok(_) => "Paused",
                Err(_) => "Stopped",
            }
        }

        #[zbus(property)]
        fn loop_status(&self) -> &'static str {
            "None"
        }

        #[zbus(property)]
        fn rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn minimum_rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn maximum_rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn shuffle(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn volume(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn position(&self) -> i64 {
            self.state
                .lock()
                .map(|s| s.position_ms.max(0).saturating_mul(1000))
                .unwrap_or(0)
        }

        #[zbus(property)]
        fn can_go_next(&self) -> bool {
            self.state.lock().map(|s| s.can_next).unwrap_or(false)
        }

        #[zbus(property)]
        fn can_go_previous(&self) -> bool {
            self.state.lock().map(|s| s.can_previous).unwrap_or(false)
        }

        #[zbus(property)]
        fn can_play(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn can_pause(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn can_seek(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn can_control(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, OwnedValue> {
            let mut map = HashMap::new();
            let st = self.state.lock().map(|g| g.clone()).unwrap_or_default();
            if let Ok(path) = ObjectPath::try_from("/org/mpris/MediaPlayer2/Track/current")
                && let Ok(val) = Value::from(path).try_to_owned()
            {
                map.insert("mpris:trackid".to_string(), val);
            }
            if st.duration_ms > 0
                && let Ok(val) = Value::from(st.duration_ms.saturating_mul(1000)).try_to_owned()
            {
                map.insert("mpris:length".to_string(), val);
            }
            if !st.metadata.title.is_empty()
                && let Ok(val) = Value::from(st.metadata.title.clone()).try_to_owned()
            {
                map.insert("xesam:title".to_string(), val);
            }
            if !st.metadata.artist.is_empty()
                && let Ok(val) = Value::from(vec![st.metadata.artist.clone()]).try_to_owned()
            {
                map.insert("xesam:artist".to_string(), val);
            }
            if !st.metadata.album.is_empty()
                && let Ok(val) = Value::from(st.metadata.album.clone()).try_to_owned()
            {
                map.insert("xesam:album".to_string(), val);
            }
            if let Some(url) = st.metadata.artwork_url.filter(|u| {
                u.starts_with("https://") || u.starts_with("http://") || u.starts_with("file://")
            }) && let Ok(val) = Value::from(url).try_to_owned()
            {
                map.insert("mpris:artUrl".to_string(), val);
            }
            map
        }
    }

    /// Manages Linux MPRIS2 D-Bus media controls (`org.mpris.MediaPlayer2.metrowave`).
    pub struct WindowsSmtcController {
        tx: tokio::sync::mpsc::UnboundedSender<SmtcCommand>,
    }

    impl WindowsSmtcController {
        pub fn start(event_tx: mpsc::UnboundedSender<SmtcButtonEvent>) -> Result<Self> {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<SmtcCommand>();
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<()>>();

            std::thread::Builder::new()
                .name("LinuxMPRIS2-DBus".into())
                .spawn(move || {
                    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                    else {
                        let _ = ready_tx.send(Err(WinError::Platform(
                            "Failed to build MPRIS2 tokio runtime".into(),
                        )));
                        return;
                    };

                    rt.block_on(async move {
                        let shared = Arc::new(Mutex::new(MprisState::default()));
                        let player_iface = MprisPlayer {
                            state: Arc::clone(&shared),
                            event_tx,
                        };
                        let service_name = "org.mpris.MediaPlayer2.metrowave";
                        let conn_res = zbus::connection::Builder::session()
                            .and_then(|b| b.name(service_name))
                            .and_then(|b| b.serve_at("/org/mpris/MediaPlayer2", MprisRoot))
                            .and_then(|b| b.serve_at("/org/mpris/MediaPlayer2", player_iface));

                        let conn = match conn_res {
                            Ok(b) => match b.build().await {
                                Ok(c) => {
                                    let _ = ready_tx.send(Ok(()));
                                    c
                                }
                                Err(e) => {
                                    let _ = ready_tx
                                        .send(Err(WinError::Platform(format!("MPRIS2 D-Bus: {e}"))));
                                    return;
                                }
                            },
                            Err(e) => {
                                let _ = ready_tx
                                    .send(Err(WinError::Platform(format!("MPRIS2 D-Bus: {e}"))));
                                return;
                            }
                        };

                        let iface_ref = conn
                            .object_server()
                            .interface::<_, MprisPlayer>("/org/mpris/MediaPlayer2")
                            .await
                            .ok();

                        while let Some(cmd) = rx.recv().await {
                            match cmd {
                                SmtcCommand::SetMetadata(meta) => {
                                    if let Ok(mut st) = shared.lock() {
                                        st.metadata = meta;
                                    }
                                    if let Some(ref ir) = iface_ref {
                                        let iface = ir.get().await;
                                        let _ = iface.metadata_changed(ir.signal_emitter()).await;
                                    }
                                }
                                SmtcCommand::SetPlayback(pb) => {
                                    let (status_changed, next_changed, prev_changed, dur_changed) = {
                                        if let Ok(mut st) = shared.lock() {
                                            let sc = st.has_track != pb.has_track
                                                || st.is_playing != pb.is_playing;
                                            let nc = st.can_next != pb.can_next;
                                            let pc = st.can_previous != pb.can_previous;
                                            let dc = st.duration_ms != pb.duration_ms;
                                            st.has_track = pb.has_track;
                                            st.is_playing = pb.is_playing;
                                            st.can_next = pb.can_next;
                                            st.can_previous = pb.can_previous;
                                            st.position_ms = pb.position_ms;
                                            st.duration_ms = pb.duration_ms;
                                            (sc, nc, pc, dc)
                                        } else {
                                            (false, false, false, false)
                                        }
                                    };
                                    if let Some(ref ir) = iface_ref {
                                        let iface = ir.get().await;
                                        let sig = ir.signal_emitter();
                                        if status_changed {
                                            let _ = iface.playback_status_changed(sig).await;
                                        }
                                        if next_changed {
                                            let _ = iface.can_go_next_changed(sig).await;
                                        }
                                        if prev_changed {
                                            let _ = iface.can_go_previous_changed(sig).await;
                                        }
                                        if dur_changed {
                                            let _ = iface.metadata_changed(sig).await;
                                        }
                                    }
                                }
                                SmtcCommand::Shutdown => break,
                            }
                        }
                    });
                })?;

            ready_rx
                .recv()
                .map_err(|_| WinError::Tray("MPRIS2 thread aborted".into()))??;
            Ok(Self { tx })
        }

        pub fn update_metadata(&self, meta: SmtcMetadataUpdate) {
            let _ = self.tx.send(SmtcCommand::SetMetadata(meta));
        }

        pub fn update_playback(&self, pb: SmtcPlaybackUpdate) {
            let _ = self.tx.send(SmtcCommand::SetPlayback(pb));
        }
    }

    impl Drop for WindowsSmtcController {
        fn drop(&mut self) {
            let _ = self.tx.send(SmtcCommand::Shutdown);
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use crate::error::WinError;
    use souvlaki::{
        MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition,
        PlatformConfig, SeekDirection,
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// Manages macOS `MPNowPlayingInfoCenter` and `MPRemoteCommandCenter` via `souvlaki`.
    pub struct WindowsSmtcController {
        tx: std::sync::mpsc::Sender<SmtcCommand>,
    }

    impl WindowsSmtcController {
        pub fn start(event_tx: mpsc::UnboundedSender<SmtcButtonEvent>) -> Result<Self> {
            let (tx, rx) = std::sync::mpsc::channel::<SmtcCommand>();
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<()>>();

            std::thread::Builder::new()
                .name("MacOS-NowPlaying".into())
                .spawn(move || {
                    let config = PlatformConfig {
                        display_name: "Metrowave",
                        dbus_name: "com.kavesh.metrowave",
                        hwnd: None,
                    };
                    let mut controls = match MediaControls::new(config) {
                        Ok(c) => c,
                        Err(e) => {
                            let _ = ready_tx
                                .send(Err(WinError::Platform(format!("MediaControls init: {e}"))));
                            return;
                        }
                    };

                    let is_playing_flag = Arc::new(AtomicBool::new(false));
                    let flag_cb = Arc::clone(&is_playing_flag);
                    let tx_cb = event_tx.clone();
                    if let Err(e) = controls.attach(move |ev: MediaControlEvent| {
                        let mapped = match ev {
                            MediaControlEvent::Play => Some(SmtcButtonEvent::Play),
                            MediaControlEvent::Pause => Some(SmtcButtonEvent::Pause),
                            MediaControlEvent::Toggle => Some(if flag_cb.load(Ordering::Relaxed) {
                                SmtcButtonEvent::Pause
                            } else {
                                SmtcButtonEvent::Play
                            }),
                            MediaControlEvent::Stop => Some(SmtcButtonEvent::Stop),
                            MediaControlEvent::Next => Some(SmtcButtonEvent::Next),
                            MediaControlEvent::Previous => Some(SmtcButtonEvent::Previous),
                            MediaControlEvent::Seek(SeekDirection::Forward)
                            | MediaControlEvent::SeekBy(SeekDirection::Forward, _) => {
                                Some(SmtcButtonEvent::FastForward)
                            }
                            MediaControlEvent::Seek(SeekDirection::Backward)
                            | MediaControlEvent::SeekBy(SeekDirection::Backward, _) => {
                                Some(SmtcButtonEvent::Rewind)
                            }
                            _ => None,
                        };
                        if let Some(btn) = mapped {
                            let _ = tx_cb.send(btn);
                        }
                    }) {
                        let _ = ready_tx.send(Err(WinError::Platform(format!(
                            "MediaControls attach: {e}"
                        ))));
                        return;
                    }

                    let _ = ready_tx.send(Ok(()));

                    let cached_meta = Arc::new(Mutex::new(SmtcMetadataUpdate::default()));
                    let mut last_duration_ms: i64 = 0;

                    while let Ok(cmd) = rx.recv() {
                        match cmd {
                            SmtcCommand::SetMetadata(meta) => {
                                if let Ok(mut guard) = cached_meta.lock() {
                                    *guard = meta.clone();
                                }
                                let dur = (last_duration_ms > 0)
                                    .then(|| Duration::from_millis(last_duration_ms as u64));
                                let _ = controls.set_metadata(MediaMetadata {
                                    title: (!meta.title.is_empty()).then_some(meta.title.as_str()),
                                    artist: (!meta.artist.is_empty())
                                        .then_some(meta.artist.as_str()),
                                    album: (!meta.album.is_empty()).then_some(meta.album.as_str()),
                                    cover_url: meta.artwork_url.as_deref(),
                                    duration: dur,
                                });
                            }
                            SmtcCommand::SetPlayback(pb) => {
                                is_playing_flag.store(pb.is_playing, Ordering::Relaxed);
                                if pb.duration_ms != last_duration_ms {
                                    last_duration_ms = pb.duration_ms;
                                    if let Ok(guard) = cached_meta.lock() {
                                        let dur = (pb.duration_ms > 0)
                                            .then(|| Duration::from_millis(pb.duration_ms as u64));
                                        let _ = controls.set_metadata(MediaMetadata {
                                            title: (!guard.title.is_empty())
                                                .then_some(guard.title.as_str()),
                                            artist: (!guard.artist.is_empty())
                                                .then_some(guard.artist.as_str()),
                                            album: (!guard.album.is_empty())
                                                .then_some(guard.album.as_str()),
                                            cover_url: guard.artwork_url.as_deref(),
                                            duration: dur,
                                        });
                                    }
                                }
                                let progress = (pb.position_ms >= 0).then(|| {
                                    MediaPosition(Duration::from_millis(pb.position_ms as u64))
                                });
                                let state = if !pb.has_track {
                                    MediaPlayback::Stopped
                                } else if pb.is_playing {
                                    MediaPlayback::Playing { progress }
                                } else {
                                    MediaPlayback::Paused { progress }
                                };
                                let _ = controls.set_playback(state);
                            }
                            SmtcCommand::Shutdown => break,
                        }
                    }
                })?;

            ready_rx
                .recv()
                .map_err(|_| WinError::Tray("macOS NowPlaying thread aborted".into()))??;
            Ok(Self { tx })
        }

        pub fn update_metadata(&self, meta: SmtcMetadataUpdate) {
            let _ = self.tx.send(SmtcCommand::SetMetadata(meta));
        }

        pub fn update_playback(&self, pb: SmtcPlaybackUpdate) {
            let _ = self.tx.send(SmtcCommand::SetPlayback(pb));
        }
    }

    impl Drop for WindowsSmtcController {
        fn drop(&mut self) {
            let _ = self.tx.send(SmtcCommand::Shutdown);
        }
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;

    pub struct WindowsSmtcController;

    impl WindowsSmtcController {
        pub fn start(_event_tx: mpsc::UnboundedSender<SmtcButtonEvent>) -> Result<Self> {
            Ok(Self)
        }

        pub fn update_metadata(&self, _meta: SmtcMetadataUpdate) {}

        pub fn update_playback(&self, _pb: SmtcPlaybackUpdate) {}
    }
}

pub use imp::WindowsSmtcController;
