# Architecture Decision Records (ADRs)

## ADR-001: Native Windows GUI Framework (`iced`)
Status: accepted (2026-12-01)
Context: Metrolist Desktop (`metrolist-ref/desktopApp`) uses Compose Multiplatform + Skiko + JVM, which brings JVM/Skia heap overhead. The user requested a 1:1 Windows copy in Rust specifically to achieve low CPU and RAM usage.
Decision: Use `iced` with `wgpu` (DX12/Vulkan) and `tiny-skia` fallback for the UI layer (`metrolist-desktop`), supporting native multi-window (main window + floating miniplayer), custom WGSL/canvas shaders (`LIQUID`, `ANIMATED_GRADIENT`, blurred artwork, EQ curve), and event-driven rendering without a Chromium WebView UI renderer.
Consequences: Zero Chromium UI memory overhead, low idle CPU, native Windows theme/font rendering, and full control over Material 3 Expressive components.

## ADR-002: Porting Methodology & Workspace Layout (`rust-anything` discipline)
Status: accepted (2026-12-01)
Context: `rust-anything` CLI and JDK 25/`kotlinc` are not installed on the host machine, and Compose Multiplatform desktop UI is classified as `keep` by `rust-anything` because UI cannot bridge across JNI.
Decision: Install MSVC C++ Build Tools (`x86_64-pc-windows-msvc`), organize the project as a pure-Rust Cargo workspace alongside `rust/MAP.md`, `rust/DECISIONS.md`, `rust/GLOSSARY.md`, `rust/RULES.md`, and `rust/research/`, and verify every unit against recorded test fixtures from `metrolist-ref` and `InnerTubeX` plus Rust unit/integration suites.
Consequences: Clean multi-crate Rust architecture with zero JVM runtime dependency and verifiable functional parity.

## ADR-003: Pure-Rust Audio Pipeline + Lazy FFmpeg Video/Transcode
Status: accepted (2026-12-01)
Context: Metrolist Desktop decodes audio/video via JavaCPP + FFmpeg (`desktopApp` + `shared`) and outputs via Java Sound. Always loading full FFmpeg + video pipelines increases memory footprint even when playing audio-only streams.
Decision: Build `metrolist-media` with a pure-Rust audio pipeline (`symphonia`, `rubato`, RBJ `biquad` parametric EQ, crossfade/gapless/silence skip, `cpal`/`wasapi`) always ready, and lazily initialize FFmpeg (shared library or subprocess decoder) only when Music Video playback, Animated Covers (Canvas), or download transcoding is triggered.
Consequences: Minimal idle and audio-only memory/CPU footprint while preserving 1:1 audio DSP, Music Video, and Animated Cover capabilities.

## ADR-004: 1:1 Data Compatibility with Isolated Dev Profile
Status: accepted (2026-12-01)
Context: Metrolist Windows stores public settings in `settings.properties`, DPAPI-encrypted secrets in `secrets.properties`, and media library state in SQLite (`DATABASE_VERSION = 68`).
Decision: Implement exact 1:1 file formats, DPAPI encryption (`MetrolistDesktopSecretsV1` entropy), and SQLite v68 schema/migrations, defaulting during development to an isolated dev profile (`METROLIST_PROFILE_DIR` / `Metrolist-Rust-Dev`) with a configurable cutover flag for standard Metrolist Windows paths.
Consequences: Protects any existing Metrolist Desktop user profile during development and testing while allowing seamless drop-in compatibility at cutover.

## ADR-005: Read-Only External Reference Repositories (`InnerTubeX`, `metroproto`)
Status: accepted (2026-12-01)
Context: `InnerTubeX` and `metroproto` are external to `metrolist-ref`.
Decision: Clone `MetrolistGroup/innertubex` and `MetrolistGroup/metroproto` under `rust/research/refs/` as read-only references so Listen Together protobuf schemas (`listentogether.proto`), YouTube client manifests, cipher/n-sig solving, PO token attestation, and SABR streaming match upstream 1:1.
Consequences: Authentic protocol behavior without guesswork.
