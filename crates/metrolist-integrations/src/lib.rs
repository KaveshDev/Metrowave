//! Wave 4 integrations and sync protocols for Metrolist:
//! Last.fm & ListenBrainz scrobbling, Discord Rich Presence, ListenTogether protobuf/WS,
//! LAN Cast (Google Cast V2, DLNA SOAP, FCast, HTTP range proxy), P2P DeviceConnect (ECDH + AES-GCM),
//! Playlist importers (Universal/CSV/M3U, Spotify, Tidal, Deezer, Apple Music, Amazon Music),
//! Crash reporting / log redaction, and GitHub release checks.

pub mod cast;
pub mod device_connect;
pub mod discord;
pub mod error;
pub mod listen_together;
pub mod logging;
pub mod playlist_import;
pub mod scrobble;

pub use cast::{
    ByteRange, CastDevice, CastMedia, CastProtocol, CastProxyServer, CastSessionState,
    CastWireMessage, DlnaClient, DlnaDescriptor, FcastClient, GoogleCastClient, ProxySource,
    discover_cast_devices, parse_safe_dlna_xml,
};
pub use device_connect::{
    DEVICE_CONNECT_MDNS_TYPE, DEVICE_CONNECT_PROTOCOL_VERSION, DEVICE_CONNECT_SERVICE_TYPE,
    DEVICE_CONNECT_WS_PATH, DcWire, DeviceConnectDeviceType, DeviceConnectRole, DeviceCrypto,
    DeviceDiscovery, DeviceInfoPayload, DevicePairCache, DiscoveredPeer, EcKeyPair,
    EncryptedPeerSession, HelloCommitPayload, HelloMaterial, HelloPayload, LocalDeviceServer,
    StoredDevicePair, connect_peer_ws, device_connect_aad, device_connect_hello_commitment,
    device_connect_hello_commitment_matches, device_connect_pair_secret, device_connect_proof,
    device_connect_proof_matches, device_connect_sas, device_connect_traffic_key,
    device_connect_transcript_hash,
};
pub use discord::{
    DISCORD_APP_ID, DISCORD_GATEWAY_URL, DISCORD_REDIRECT_URI, DiscordActivity,
    DiscordExternalAssets, DiscordGatewayClient, DiscordGatewayEvent, DiscordIpcClient,
    DiscordPkceChallenge, DiscordTemplateConfig, DiscordTokenResponse, DiscordUser,
    build_discord_activity, build_discord_authorize_url, exchange_discord_code,
    fetch_discord_current_user, generate_discord_pkce, render_discord_template,
};
pub use error::{ImportErrorKey, IntegrationsError, Result, ScrobbleFailureDisposition};
pub use listen_together::{
    DEFAULT_SERVER_URL as LISTEN_TOGETHER_DEFAULT_URL, ListenTogetherClient, ListenTogetherCodec,
    ListenTogetherEvent, ListenTogetherMessage, PlaybackActionPayload, RoomState, TrackInfo,
    UserInfo, room_state_hash,
};
pub use logging::{
    AppLogWriter, CrashReport, FileCrashStore, LATEST_RELEASE_URL, LatestRelease, ReleaseAsset,
    ReleaseVersion, SessionSentinel, UpdateChecker, newer_latest_release, redact_crash_report,
    redact_diagnostic_text, redact_diagnostic_url,
};
pub use playlist_import::{
    AmazonMusicImporter, AppleMusicImporter, DeezerImporter, ImportedPlaylist, ImportedTrack,
    ProviderPlaylistMeta, SpotifyImporter, UniversalPlaylistParser, decode_playlist_text,
    extract_youtube_video_id, generate_spotify_totp, parse_csv_rows, parse_csv_tracks,
    parse_tidal_html, resolve_tracks_to_youtube,
};
pub use scrobble::{
    DrainSummary, LASTFM_PLACEHOLDER_AVATAR_HASH, LastFmClient, LastFmSession, LastFmUserInfo,
    ListenBrainzClient, ScrobbleTrackParams, flush_pending_scrobbles, generate_lastfm_signature,
    is_placeholder_avatar, to_full_resolution_avatar_url,
};
