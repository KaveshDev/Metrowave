<div align="center">

# Metrowave

A native Windows YouTube Music client written in Rust, based on [Metrolist](https://github.com/metrolistgroup/metrolist).

</div>

---

## Features

- Play music from YouTube Music with low CPU and RAM usage
- Search songs, videos, albums, artists, playlists, and podcasts
- Background playback, system tray minimize, and Windows SMTC media controls
- Synchronized lyrics (LRC, TTML, MLX) with romanization and translation
- 12-band parametric equalizer, AutoEq presets, crossfade, silence skipping, and audio normalization
- SponsorBlock auto-skip
- Material 3 dynamic theming with Windows accent color and Matugen support
- Library management, local playlists, history, and offline downloads
- YouTube Music account login, Last.fm / ListenBrainz scrobbling, Discord RPC, and Listen Together
- Google Cast, DLNA, and FCast support

## Download

Grab the latest Windows release from the [Releases](https://github.com/kaveshplyer123-source/Metrowave/releases) page.

## Building from Source

Requires the Rust MSVC toolchain on Windows and Microsoft Edge WebView2 Runtime (pre-installed on Windows 10/11).

```powershell
cargo build --release -p metrolist-desktop
```

## Credits

- [Metrolist](https://github.com/metrolistgroup/metrolist) for the original app and design
