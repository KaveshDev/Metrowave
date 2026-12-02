# Metrolist Domain Glossary (Kotlin -> Rust)

| Metrolist Kotlin Symbol / Module | Meaning | Rust Crate & Symbol |
| --- | --- | --- |
| `Settings.shared` / `PlatformSettings.desktop.kt` | Atomic `settings.properties` + DPAPI `secrets.properties` + blob persistence | `metrolist_settings::SettingsStore` |
| `MusicDatabase` (`DATABASE_VERSION = 68`) | SQLite library, history, lyrics, formats, podcasts, speed dial, scrobbles | `metrolist_db::Database` |
| `YouTubeRepository` + `InnerTube` | YouTube Music Browse, Search, Home, Player, Next/Radio, Library, Account APIs | `metrolist_innertube::YouTubeClient` / `YouTubeRepository` |
| `StreamResolver` / `DefaultStreamResolver` | Multi-client stream extraction, health cooldowns, cipher solving, PO tokens | `metrolist_innertube::StreamResolver` |
| `SabrInputStream` / `WebmOpusDemuxer` | YouTube SABR chunk streaming and WebM/Opus remuxing | `metrolist_innertube::sabr` |
| `DesktopPageBoundPoTokenMinter` / `bgutil` | PO token minting via sidecar HTTP or hidden WebView2 attestation | `metrolist_innertube::PoTokenProvider` |
| `MusicPlayer` / `AudioPlayer` / `AudioRenderer` | Dual-deck playback, gapless preload, crossfade, WASAPI PCM output | `metrolist_media::AudioEngine` |
| `ParametricEqualizer` / `EqualizerProfile` | RBJ biquad filter chain + limiter + AutoEq catalog | `metrolist_media::ParametricEqualizer` |
| `MusicQueue` | Occurrence-keyed queue supporting Legacy and Modern shuffle + auto-mix | `metrolist_core::MusicQueue` |
| `DesktopPlaybackController` / `PlayerState` | Queue transitions, repeat, radio continuation, seek hold, sleep timer, history | `metrolist_core::PlaybackController` |
| `ListenTogetherManager` / `listentogether.proto` | Real-time WebSocket protobuf sync rooms (host/guest) | `metrolist_integrations::ListenTogetherClient` |
| `JvmCastManager` / `DesktopDeviceConnect` | mDNS discovery, Google Cast, F-Cast, DLNA, LAN Device Connect | `metrolist_integrations::cast` / `device_connect` |
| `DiscordRpcManager` / `ScrobbleManager` | Discord Rich Presence IPC/Gateway + Last.fm / ListenBrainz scrobblers | `metrolist_integrations::discord` / `scrobble` |
| `ShazamRecognitionClient` | Audio fingerprint generator and Shazam identification | `metrolist_media::recognition` |
| `WindowsWindowFrame` / `WindowsTaskbarController` | Borderless caption hit-testing, DWM frame, `ITaskbarList3` thumbnail buttons | `metrolist_win::frame` / `taskbar` |
| `SystemMediaManager` / `ComposeTrayManager` | Windows SMTC transport integration and Shell_NotifyIcon tray | `metrolist_win::smtc` / `tray` |
| `WindowsLoginHelper` (`metro-wv2-helper`) | Ephemeral private WebView2 login & cookie extraction | `metrolist_win::webview_auth` |
| `AppLayouts` / `FullscreenPlayerView` / `MiniplayerWindow` | Material 3 Expressive desktop UI, shaders, overlays, miniplayer | `metrolist_desktop::ui` |
