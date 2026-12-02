# Metrowave

A native Windows desktop port of [Metrolist](https://github.com/metrolistgroup/metrolist) written in Rust. Built to keep CPU and RAM usage low (~170 MB working set) while keeping the full YouTube Music feature set, Material 3 Expressive UI, and 60fps animations.

## Why Rust?

The original desktop app runs on Compose/JVM. Metrowave replaces the runtime with a native Rust workspace (`iced` + `wgpu` for rendering, `symphonia` + `cpal` WASAPI for audio, `rusqlite` for local storage, and Win32/WinRT bindings for Windows integration).

## What's Inside

- **Playback & Audio**: Pure-Rust decoding (`Opus`, `AAC`, `MP4`, `HLS`, `SABR/UMP`) via `symphonia` and `cpal`, with a 12-band parametric equalizer (plus AutoEq), silence skipping, normalization, crossfade, and SponsorBlock auto-skip.
- **YouTube Music Integration**: Full InnerTube API client with Boa JS cipher/n-sig solving, hidden WebView2 BotGuard WebPO token minting, search across Songs/Videos/Albums/Artists/Playlists/Podcasts, and account login via Edge WebView2.
- **Lyrics**: LRC, TTML, and MLX parsing across multiple providers, plus CJK/Korean/Cyrillic romanization and translation.
- **Windows Native**: Borderless DWM frame, Windows accent/dark mode and Matugen palette support, `ITaskbarList3` thumbnail controls, SMTC media keys, system tray minimize, and DPAPI-encrypted secret storage.
- **Casting & Social**: Google Cast, DLNA, FCast, Discord RPC, Last.fm, ListenBrainz, and Listen Together.

## Project Structure

- `crates/metrolist-desktop` - `iced` multi-window UI (main window, miniplayer, WGSL shader backgrounds)
- `crates/metrolist-core` - App controller, queue, cache, downloads, dynamic Material 3 palettes
- `crates/metrolist-innertube` - InnerTube client, parsers, SABR/UMP, cipher solver, WebPO minter
- `crates/metrolist-media` - Audio decoder, DSP/EQ, WASAPI output, SponsorBlock, Shazam, video pipe
- `crates/metrolist-lyrics` - Lyrics providers, parsers, romanizer, translator
- `crates/metrolist-db` - SQLite schema (v68), DAOs, migrations, backup/restore
- `crates/metrolist-win` - Win32/WinRT integrations and WebView2 hosts
- `crates/metrolist-integrations` - Cast/DLNA, Discord, scrobblers, playlist importers
- `crates/metrolist-settings` - Settings store, DPAPI secrets, localization

## Building

Requires Rust (stable MSVC toolchain on Windows) and Edge WebView2 Runtime (pre-installed on Windows 10/11).

```powershell
cargo build --release -p metrolist-desktop
```

Run the compiled binary:

```powershell
.\target\release\metrolist-desktop.exe
```

## Running Tests

```powershell
cargo test --workspace
```
