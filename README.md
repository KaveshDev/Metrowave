<div align="center">

![Metrowave](assets/metrowave-banner.svg)

# Metrowave

**A Material Design YouTube Music client for Windows, written in Rust.**

[![Release](https://img.shields.io/github/v/release/kaveshplyer123-source/Metrowave?style=for-the-badge&color=0284c7)](https://github.com/kaveshplyer123-source/Metrowave/releases)
[![License](https://img.shields.io/badge/LICENSE-GPL--3.0-ea580c?style=for-the-badge)](https://github.com/kaveshplyer123-source/Metrowave)
[![Platform](https://img.shields.io/badge/PLATFORM-WINDOWS-4f46e5?style=for-the-badge)](https://github.com/kaveshplyer123-source/Metrowave/releases)
[![Rust](https://img.shields.io/badge/BUILT%20WITH-RUST-16a34a?style=for-the-badge)](https://www.rust-lang.org/)

</div>

> [!WARNING]
> The use of Metrowave to access YouTube Music may violate YouTube's Terms of Service.
> You use Metrowave at your own risk. You are solely responsible for any consequences. Metrowave's contributors are not liable for damages, claims, or actions against your account.
>
> YouTube Music is region-restricted. If the service is unavailable in your region, you may need a VPN or proxy in a supported region to use the app.

<h2 align="center">Features</h2>

- YouTube Music playback with or without signing in
- Native Windows desktop client built in Rust for low CPU and RAM usage
- Search songs, videos, albums, artists, playlists, and podcasts
- Background playback, system tray minimize, and Windows SMTC media controls
- Synchronized lyrics (LRC, TTML, MLX) with romanization and translation
- 12-band parametric equalizer, AutoEq presets, crossfade, silence skipping, and audio normalization
- SponsorBlock auto-skip
- Material 3 dynamic theming with Windows accent color and Matugen support
- Library management, local playlists, listening history, and offline downloads
- YouTube Music account login, Last.fm / ListenBrainz scrobbling, Discord Rich Presence, and Listen Together
- Google Cast, DLNA, and FCast support

<h2 align="center">Download</h2>

Grab the latest Windows build from the [Releases](https://github.com/kaveshplyer123-source/Metrowave/releases) page.

<h2 align="center">Building from Source</h2>

Requires the Rust MSVC toolchain on Windows and Microsoft Edge WebView2 Runtime (pre-installed on Windows 10/11).

```powershell
cargo build --release -p metrolist-desktop
```

<h2 align="center">Credits</h2>

- Created and maintained solo by [Kavesh](https://github.com/kaveshplyer123-source)
- [Metrolist](https://github.com/metrolistgroup/metrolist) for the original app, features, and Material 3 design
