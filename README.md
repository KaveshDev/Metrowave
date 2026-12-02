<div align="center">

![Metrowave](assets/metrowave-banner.svg)

# Metrowave

A native Windows YouTube Music client written in Rust, inspired by [Metrolist](https://github.com/metrolistgroup/metrolist) and built for low CPU and RAM usage.

</div>

---

## ✨ Features

- 🎵 **YouTube Music Streaming** - Play songs and music videos with fast startup and low memory footprint
- 🔍 **Full Search & Browse** - Search across songs, videos, albums, artists, playlists, and podcasts, plus Explore, Charts, and Moods & Genres
- 🪟 **Native Windows Integration** - Borderless DWM window, Windows accent color & Matugen theming, SMTC media keys, `ITaskbarList3` controls, and system tray minimize
- 📝 **Synchronized Lyrics** - LRC, TTML, and MLX lyrics with word-by-word sync, romanization, and translation
- 🎛️ **Audio Engine** - Pure-Rust `symphonia` + `cpal` WASAPI pipeline with a 12-band parametric EQ, AutoEq presets, crossfade, silence skipping, and audio normalization
- ⏭️ **SponsorBlock** - Automatic skipping of non-music segments
- 💾 **Library & Offline** - Local SQLite library, custom playlists, listening history, stats, and offline downloads
- 🔗 **Accounts & Scrobbling** - YouTube Music login via WebView2, Last.fm, ListenBrainz, Discord Rich Presence, and Listen Together
- 📡 **Casting** - Google Cast, DLNA, and FCast support

## 📥 Download

Grab the latest Windows build from the [Releases](https://github.com/kaveshplyer123-source/Metrowave/releases) page.

## 🛠️ Building from Source

Requires the Rust MSVC toolchain on Windows and Microsoft Edge WebView2 Runtime (pre-installed on Windows 10/11).

```powershell
cargo build --release -p metrolist-desktop
```

## ❤️ Credits & Special Thanks

- **Special thanks to [Kavesh](https://github.com/kaveshplyer123-source)** - solo developer behind Metrowave
- **[Metrolist](https://github.com/metrolistgroup/metrolist)** - for the original app, features, and Material 3 design inspiration
