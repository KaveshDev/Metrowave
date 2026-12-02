use crate::error::Result;
use tokio::sync::mpsc;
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

enum SmtcCommand {
    SetMetadata(SmtcMetadataUpdate),
    SetPlayback(SmtcPlaybackUpdate),
    Shutdown,
}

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
                    let _token = smtc.ButtonPressed(&TypedEventHandler::<
                        SystemMediaTransportControls,
                        SystemMediaTransportControlsButtonPressedEventArgs,
                    >::new(
                        move |_, args: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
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
