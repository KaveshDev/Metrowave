# Behavioral Invariant Rules

Extracted from `metrolist-ref/AGENTS.md` and `metrolist-ref/docs/` so every Rust unit preserves 1:1 semantics.

## Locale, Strings & Region
- Never hardcode `"en"` or `"US"` fallbacks. When `appLanguage`, `contentLanguage`, or `contentCountry` is `SYSTEM`, derive from the OS locale dynamically.
- Load localized strings and plurals from `metrolist-ref/shared/src/commonMain/composeResources/values*/strings.xml` with base `values/strings.xml` fallback when a translation key is absent.

## Desktop Home & Library Filtering
- Desktop Home must exclude library/local-only sections and `FEmusic_library*` browse IDs. Personalized API recommendations, Speed Dial, Quick picks, and Forgotten favorites are allowed.
- Respect `HideFromHome` items across Home shelves and Speed Dial suggestions while keeping explicit Speed Dial pins visible.
- Account Library sync only removes remote membership after complete scans confirm absence (two complete scans for tracked rows); partial scans preserve cached items and leave the refresh timestamp unchanged.

## Queue & Playback Semantics
- **Legacy Shuffle (default on)**: moves the current occurrence first and randomizes all other explicit occurrences (including played ones), keeping generated recommendations and auto-mix entries afterward in order.
- **Modern Shuffle (Legacy off)**: preserves the current occurrence and played history, randomizing only upcoming explicit entries.
- **Same-album gapless**: when `preserveSameAlbumGapless` is enabled and outgoing/incoming tracks share an album, crossfade duration resolves to `0ms`.
- **Keep paused when changing songs (default off)**: local skips/selections keep an existing pause (a first song still plays); EOF transitions, Cast, and remote commands are unaffected.
- **Seek target hold**: UI progress bars hold a released seek target until sampled playback catches up or 5 seconds elapse.
- **Lyrics offset & selection**: per-song `offsetMs` and `userLyrics` persist in `lyrics` table; `GlobalLyricsOffsetMs` applies additively during display.

## Credentials, Database & Storage
- Never log cookies, visitorData, auth tokens, or credential values.
- Windows secrets use `CryptProtectData` with entropy `"MetrolistDesktopSecretsV1"`.
- SQLite `DATABASE_VERSION` is `68`; refusing to open newer database schemas prevents silent data loss (`DatabaseDowngradeException`).
- Atomic file writes (write temp + flush + replace) apply to `settings.properties`, `secrets.properties`, settings blobs, and backup exports.

## UI & Desktop Behavior
- Support `SOLID`, `GRADIENT`, `ANIMATED_GRADIENT`, `BLURRED_ARTWORK`, and `LIQUID` player backgrounds.
- Support Standard (`420x160`, or `420x240` with lyrics) and Focus Mode (`300x300`) always-on-top miniplayer windows.
- `Escape` closes modals, dialogs, overlays, or exits fullscreen cleanly; `F` / `F11` toggles native fullscreen without exiting the expanded player unless exit expanded is pressed.
- Maintain WCAG AA contrast across Light, Dark, Pure Black, Dynamic Artwork Seed, and Matugen themes, full keyboard navigation, and empty/loading/error states on every view.
