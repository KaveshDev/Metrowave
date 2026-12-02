# Metrolist Windows Rust Port Map

Goal: 1:1 pure-Rust Windows port of `metrolist-ref` (`desktopApp` + `shared` + `InnerTubeX` + `metroproto`) engineered for minimal CPU and RAM overhead.

## Governance Index
- Decisions: [DECISIONS.md](DECISIONS.md)
- Domain Glossary: [GLOSSARY.md](GLOSSARY.md)
- Invariant Rules: [RULES.md](RULES.md)
- External Read-Only Refs: `rust/research/refs/innertubex`, `rust/research/refs/metroproto`

## Port Waves & Units

| Wave | Crate / Unit | Reference Scope | State | Verification |
| --- | --- | --- | --- | --- |
| 0 | Workspace + Toolchain + Refs | `Cargo.toml`, `.cargo/config.toml`, `innertubex`, `metroproto` | done | `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings` |
| 1 | `metrolist-settings` | `PreferenceKeys.kt`, `Settings.kt`, `PlatformSettings.desktop.kt`, DPAPI, `values*/strings.xml` | done | 11 passed (8 unit + 3 `settings_tests`) |
| 1 | `metrolist-db` | `MusicDatabase.kt` (v68), entities, DAOs, migrations, backup/restore, SQL import | done | 8 passed (`db_tests`: v1..68, `android-v1.sql`, `prism.sql`) |
| 2 | `metrolist-innertube` | `YouTubeRepository.kt`, parsers, `InnerTubeX`, cipher/n-sig JS, SABR, PO token, cache/downloads | done | 11 passed (`innertube_tests`: Boa cipher/n-sig, SABR, lenient `PlayerResponse`, `itemSectionRenderer` search/browse, video type extraction, album propagation, 27-locale fixtures) + 4 live probes passed |
| 2 | `metrolist-lyrics` | LRC/TTML/MLX parsers, 8 lyric providers, `glyphmind` romanizer, AI translation | done | 3 passed (`lyrics_tests`: LRC, TTML, MLX, romanization, XXE guard) |
| 3 | `metrolist-media` | `symphonia` decoder, `SabrMediaSource`, `ParametricEqualizer`, `Crossfade`, `PcmSilenceSkipper`, `AudioTempoProcessor`, `cpal` WASAPI, SponsorBlock, Shazam, lazy video | done | 6 passed (`media_tests`: `opus-251.webm`, `aac-140.m4a`, `hls.m3u8`, EQ, Shazam) + 1 full-track live decode & seek passed (`175,995ms`) |
| 4 | `metrolist-integrations` | Discord RPC + PKCE, Last.fm, ListenBrainz, Listen Together (`listentogether.proto`), Cast/DLNA/DeviceConnect, 6 playlist importers, crash/update | done | 7 passed (`integrations_tests`: protobuf, DLNA XXE, RFC 5869, `tidal/*.html`) |
| 5 | `metrolist-win` | Windows borderless frame, `ITaskbarList3`, SMTC, Tray, physical key hook, single instance, `metrolist-auth://`, WebView2 login modal + hidden BotGuard JS host | done | 5 passed (`win_tests`: accent/theme, Matugen, ICO validation, cookies, single instance) |
| 5 | `metrolist-core` + `metrolist-desktop` | State coordinators, Material 3 Expressive `iced` UI, 60fps animations, all screens/dialogs/settings, shaders, miniplayer window | done | `metrolist-core` 4 offline + 1 live BotGuard full-track decode passed (`core_tests`), `metrolist-desktop` 2 unit tests passed; `cargo build --release -p metrolist-desktop` + isolated release smoke test |

## Rejected Features (Out of Scope per `metrolist-ref/AGENTS.md`)
- Liquid Glass UI
- Non-YouTube Music streaming playback backends (imports/scrobbling/Canvas/lyrics providers are retained as in `metrolist-ref`)
- Comment sections, YouTube Shorts, music alarms, new-music notifications, multiple queues, Tizen TV, web/browser client, audio visualizers, custom app icons
