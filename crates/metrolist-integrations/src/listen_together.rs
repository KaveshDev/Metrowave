use crate::error::{IntegrationsError, Result};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use futures_util::{SinkExt, StreamExt};
use prost::Message as ProstMessage;
use std::io::{Read, Write};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::{connect_async, tungstenite::Message};

pub const DEFAULT_SERVER_URL: &str = "wss://metroserverx.meowery.eu/ws";
pub const MAX_ENVELOPE_BYTES: usize = 256 * 1024;
pub const MAX_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;
pub const COMPRESSION_THRESHOLD_BYTES: usize = 100;

pub mod message_types {
    pub const CREATE_ROOM: &str = "create_room";
    pub const JOIN_ROOM: &str = "join_room";
    pub const LEAVE_ROOM: &str = "leave_room";
    pub const APPROVE_JOIN: &str = "approve_join";
    pub const REJECT_JOIN: &str = "reject_join";
    pub const PLAYBACK_ACTION: &str = "playback_action";
    pub const BUFFER_READY: &str = "buffer_ready";
    pub const KICK_USER: &str = "kick_user";
    pub const TRANSFER_HOST: &str = "transfer_host";
    pub const PING: &str = "ping";
    pub const REQUEST_SYNC: &str = "request_sync";
    pub const RECONNECT: &str = "reconnect";
    pub const SUGGEST_TRACK: &str = "suggest_track";
    pub const APPROVE_SUGGESTION: &str = "approve_suggestion";
    pub const REJECT_SUGGESTION: &str = "reject_suggestion";
    pub const CLIENT_CAPABILITIES: &str = "client_capabilities";

    pub const ROOM_CREATED: &str = "room_created";
    pub const JOIN_REQUEST: &str = "join_request";
    pub const JOIN_APPROVED: &str = "join_approved";
    pub const JOIN_REJECTED: &str = "join_rejected";
    pub const USER_JOINED: &str = "user_joined";
    pub const USER_LEFT: &str = "user_left";
    pub const SYNC_PLAYBACK: &str = "sync_playback";
    pub const BUFFER_WAIT: &str = "buffer_wait";
    pub const BUFFER_COMPLETE: &str = "buffer_complete";
    pub const ERROR: &str = "error";
    pub const PONG: &str = "pong";
    pub const HOST_CHANGED: &str = "host_changed";
    pub const KICKED: &str = "kicked";
    pub const SYNC_STATE: &str = "sync_state";
    pub const RECONNECTED: &str = "reconnected";
    pub const USER_RECONNECTED: &str = "user_reconnected";
    pub const USER_DISCONNECTED: &str = "user_disconnected";
    pub const SUGGESTION_RECEIVED: &str = "suggestion_received";
    pub const SUGGESTION_APPROVED: &str = "suggestion_approved";
    pub const SUGGESTION_REJECTED: &str = "suggestion_rejected";
    pub const SERVER_CAPABILITIES: &str = "server_capabilities";
    pub const ACK: &str = "ack";
    pub const SERVER_RESTARTING: &str = "server_restarting";
    pub const SUGGESTION_SUBMITTED: &str = "suggestion_submitted";

    pub const KNOWN: &[&str] = &[
        CREATE_ROOM,
        JOIN_ROOM,
        LEAVE_ROOM,
        APPROVE_JOIN,
        REJECT_JOIN,
        PLAYBACK_ACTION,
        BUFFER_READY,
        KICK_USER,
        TRANSFER_HOST,
        PING,
        REQUEST_SYNC,
        RECONNECT,
        SUGGEST_TRACK,
        APPROVE_SUGGESTION,
        REJECT_SUGGESTION,
        CLIENT_CAPABILITIES,
        ROOM_CREATED,
        JOIN_REQUEST,
        JOIN_APPROVED,
        JOIN_REJECTED,
        USER_JOINED,
        USER_LEFT,
        SYNC_PLAYBACK,
        BUFFER_WAIT,
        BUFFER_COMPLETE,
        ERROR,
        PONG,
        HOST_CHANGED,
        KICKED,
        SYNC_STATE,
        RECONNECTED,
        USER_RECONNECTED,
        USER_DISCONNECTED,
        SUGGESTION_RECEIVED,
        SUGGESTION_APPROVED,
        SUGGESTION_REJECTED,
        SERVER_CAPABILITIES,
        ACK,
        SERVER_RESTARTING,
        SUGGESTION_SUBMITTED,
    ];
}

pub const SUPPORTED_FEATURES: &[&str] = &[
    "request_id",
    "origin_tag",
    "drift_report",
    "desync_canary",
    "server_restarting",
    "suggestion_ack",
    "replace_queue",
    "host_sequence",
    "track_revision",
];

#[derive(Clone, PartialEq, prost::Message)]
pub struct Envelope {
    #[prost(string, tag = "1")]
    pub msg_type: String,
    #[prost(bytes = "vec", tag = "2")]
    pub payload: Vec<u8>,
    #[prost(bool, tag = "3")]
    pub compressed: bool,
    #[prost(int64, tag = "4")]
    pub request_id: i64,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct UserInfo {
    #[prost(string, tag = "1")]
    pub user_id: String,
    #[prost(string, tag = "2")]
    pub username: String,
    #[prost(bool, tag = "3")]
    pub is_host: bool,
    #[prost(bool, tag = "4")]
    pub is_connected: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct TrackInfo {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub title: String,
    #[prost(string, tag = "3")]
    pub artist: String,
    #[prost(string, tag = "4")]
    pub album: String,
    #[prost(int64, tag = "5")]
    pub duration: i64,
    #[prost(string, tag = "6")]
    pub thumbnail: String,
    #[prost(string, tag = "7")]
    pub suggested_by: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct RoomState {
    #[prost(string, tag = "1")]
    pub room_code: String,
    #[prost(string, tag = "2")]
    pub host_id: String,
    #[prost(message, repeated, tag = "3")]
    pub users: Vec<UserInfo>,
    #[prost(message, optional, tag = "4")]
    pub current_track: Option<TrackInfo>,
    #[prost(bool, tag = "5")]
    pub is_playing: bool,
    #[prost(int64, tag = "6")]
    pub position: i64,
    #[prost(int64, tag = "7")]
    pub last_update: i64,
    #[prost(float, tag = "8")]
    pub volume: f32,
    #[prost(message, repeated, tag = "9")]
    pub queue: Vec<TrackInfo>,
    #[prost(int64, tag = "10")]
    pub revision: i64,
    #[prost(string, tag = "11")]
    pub queue_title: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct CreateRoomPayload {
    #[prost(string, tag = "1")]
    pub username: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct JoinRoomPayload {
    #[prost(string, tag = "1")]
    pub room_code: String,
    #[prost(string, tag = "2")]
    pub username: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ApproveJoinPayload {
    #[prost(string, tag = "1")]
    pub user_id: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct RejectJoinPayload {
    #[prost(string, tag = "1")]
    pub user_id: String,
    #[prost(string, tag = "2")]
    pub reason: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct PlaybackActionPayload {
    #[prost(string, tag = "1")]
    pub action: String,
    #[prost(string, tag = "2")]
    pub track_id: String,
    #[prost(int64, tag = "3")]
    pub position: i64,
    #[prost(message, optional, tag = "4")]
    pub track_info: Option<TrackInfo>,
    #[prost(bool, tag = "5")]
    pub insert_next: bool,
    #[prost(message, repeated, tag = "6")]
    pub queue: Vec<TrackInfo>,
    #[prost(string, tag = "7")]
    pub queue_title: String,
    #[prost(float, tag = "8")]
    pub volume: f32,
    #[prost(int64, tag = "9")]
    pub server_time: i64,
    #[prost(int64, tag = "10")]
    pub revision: i64,
    #[prost(int64, tag = "11")]
    pub captured_at_server_time: i64,
    #[prost(bool, tag = "12")]
    pub replace_queue: bool,
    #[prost(string, tag = "13")]
    pub origin_user_id: String,
    #[prost(int64, tag = "14")]
    pub host_sequence: i64,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct PingPayload {
    #[prost(int64, tag = "1")]
    pub client_time: i64,
    #[prost(int64, tag = "2")]
    pub sequence: i64,
    #[prost(bool, tag = "3")]
    pub has_position: bool,
    #[prost(string, tag = "4")]
    pub track_id: String,
    #[prost(int64, tag = "5")]
    pub position: i64,
    #[prost(int64, tag = "6")]
    pub position_captured_at_server_time: i64,
    #[prost(bool, tag = "7")]
    pub has_state_hash: bool,
    #[prost(int64, tag = "8")]
    pub state_hash: i64,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct PongPayload {
    #[prost(int64, tag = "1")]
    pub client_time: i64,
    #[prost(int64, tag = "2")]
    pub server_receive_time: i64,
    #[prost(int64, tag = "3")]
    pub server_send_time: i64,
    #[prost(int64, tag = "4")]
    pub sequence: i64,
    #[prost(bool, tag = "5")]
    pub drift_valid: bool,
    #[prost(int64, tag = "6")]
    pub drift_ms: i64,
    #[prost(bool, tag = "7")]
    pub state_mismatch: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct BufferReadyPayload {
    #[prost(string, tag = "1")]
    pub track_id: String,
    #[prost(int64, tag = "2")]
    pub track_revision: i64,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct KickUserPayload {
    #[prost(string, tag = "1")]
    pub user_id: String,
    #[prost(string, tag = "2")]
    pub reason: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct TransferHostPayload {
    #[prost(string, tag = "1")]
    pub new_host_id: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ReconnectPayload {
    #[prost(string, tag = "1")]
    pub session_token: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SuggestTrackPayload {
    #[prost(message, optional, tag = "1")]
    pub track_info: Option<TrackInfo>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ApproveSuggestionPayload {
    #[prost(string, tag = "1")]
    pub suggestion_id: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct RejectSuggestionPayload {
    #[prost(string, tag = "1")]
    pub suggestion_id: String,
    #[prost(string, tag = "2")]
    pub reason: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ClientCapabilities {
    #[prost(bool, tag = "1")]
    pub supports_protobuf: bool,
    #[prost(bool, tag = "2")]
    pub supports_compression: bool,
    #[prost(string, tag = "3")]
    pub client_version: String,
    #[prost(string, repeated, tag = "4")]
    pub features: Vec<String>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ServerCapabilities {
    #[prost(bool, tag = "1")]
    pub supports_protobuf: bool,
    #[prost(bool, tag = "2")]
    pub supports_compression: bool,
    #[prost(string, tag = "3")]
    pub server_version: String,
    #[prost(string, repeated, tag = "4")]
    pub features: Vec<String>,
    #[prost(bool, tag = "5")]
    pub can_host: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct RoomCreatedPayload {
    #[prost(string, tag = "1")]
    pub room_code: String,
    #[prost(string, tag = "2")]
    pub user_id: String,
    #[prost(string, tag = "3")]
    pub session_token: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct JoinRequestPayload {
    #[prost(string, tag = "1")]
    pub user_id: String,
    #[prost(string, tag = "2")]
    pub username: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct JoinApprovedPayload {
    #[prost(string, tag = "1")]
    pub room_code: String,
    #[prost(string, tag = "2")]
    pub user_id: String,
    #[prost(string, tag = "3")]
    pub session_token: String,
    #[prost(message, optional, tag = "4")]
    pub state: Option<RoomState>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct JoinRejectedPayload {
    #[prost(string, tag = "1")]
    pub reason: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct UserEventPayload {
    #[prost(string, tag = "1")]
    pub user_id: String,
    #[prost(string, tag = "2")]
    pub username: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct BufferWaitPayload {
    #[prost(string, tag = "1")]
    pub track_id: String,
    #[prost(string, repeated, tag = "2")]
    pub waiting_for: Vec<String>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct BufferCompletePayload {
    #[prost(string, tag = "1")]
    pub track_id: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ErrorPayload {
    #[prost(string, tag = "1")]
    pub code: String,
    #[prost(string, tag = "2")]
    pub message: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct HostChangedPayload {
    #[prost(string, tag = "1")]
    pub new_host_id: String,
    #[prost(string, tag = "2")]
    pub new_host_name: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct KickedPayload {
    #[prost(string, tag = "1")]
    pub reason: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SyncStatePayload {
    #[prost(message, optional, tag = "1")]
    pub current_track: Option<TrackInfo>,
    #[prost(bool, tag = "2")]
    pub is_playing: bool,
    #[prost(int64, tag = "3")]
    pub position: i64,
    #[prost(int64, tag = "4")]
    pub last_update: i64,
    #[prost(message, repeated, tag = "5")]
    pub queue: Vec<TrackInfo>,
    #[prost(float, tag = "6")]
    pub volume: f32,
    #[prost(int64, tag = "7")]
    pub revision: i64,
    #[prost(string, tag = "8")]
    pub queue_title: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ReconnectedPayload {
    #[prost(string, tag = "1")]
    pub room_code: String,
    #[prost(string, tag = "2")]
    pub user_id: String,
    #[prost(message, optional, tag = "3")]
    pub state: Option<RoomState>,
    #[prost(bool, tag = "4")]
    pub is_host: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SuggestionReceivedPayload {
    #[prost(string, tag = "1")]
    pub suggestion_id: String,
    #[prost(string, tag = "2")]
    pub from_user_id: String,
    #[prost(string, tag = "3")]
    pub from_username: String,
    #[prost(message, optional, tag = "4")]
    pub track_info: Option<TrackInfo>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SuggestionApprovedPayload {
    #[prost(string, tag = "1")]
    pub suggestion_id: String,
    #[prost(message, optional, tag = "2")]
    pub track_info: Option<TrackInfo>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SuggestionRejectedPayload {
    #[prost(string, tag = "1")]
    pub suggestion_id: String,
    #[prost(string, tag = "2")]
    pub reason: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ServerRestartingPayload {
    #[prost(int64, tag = "1")]
    pub eta_ms: i64,
    #[prost(string, tag = "2")]
    pub reason: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SuggestionSubmittedPayload {
    #[prost(string, tag = "1")]
    pub suggestion_id: String,
    #[prost(message, optional, tag = "2")]
    pub track_info: Option<TrackInfo>,
}

/// Decoded high-level ListenTogether protocol message.
#[derive(Debug, Clone, PartialEq)]
pub enum ListenTogetherMessage {
    CreateRoom(CreateRoomPayload),
    JoinRoom(JoinRoomPayload),
    LeaveRoom,
    ApproveJoin(ApproveJoinPayload),
    RejectJoin(RejectJoinPayload),
    PlaybackAction(PlaybackActionPayload),
    SyncPlayback(PlaybackActionPayload),
    BufferReady(BufferReadyPayload),
    KickUser(KickUserPayload),
    TransferHost(TransferHostPayload),
    Ping(PingPayload),
    Pong(PongPayload),
    RequestSync,
    Reconnect(ReconnectPayload),
    SuggestTrack(SuggestTrackPayload),
    ApproveSuggestion(ApproveSuggestionPayload),
    RejectSuggestion(RejectSuggestionPayload),
    ClientCapabilities(ClientCapabilities),
    ServerCapabilities(ServerCapabilities),
    RoomCreated(RoomCreatedPayload),
    JoinRequest(JoinRequestPayload),
    JoinApproved(JoinApprovedPayload),
    JoinRejected(JoinRejectedPayload),
    UserJoined(UserEventPayload),
    UserLeft(UserEventPayload),
    UserReconnected(UserEventPayload),
    UserDisconnected(UserEventPayload),
    BufferWait(BufferWaitPayload),
    BufferComplete(BufferCompletePayload),
    Error(ErrorPayload),
    HostChanged(HostChangedPayload),
    Kicked(KickedPayload),
    SyncState(SyncStatePayload),
    Reconnected(ReconnectedPayload),
    SuggestionReceived(SuggestionReceivedPayload),
    SuggestionApproved(SuggestionApprovedPayload),
    SuggestionRejected(SuggestionRejectedPayload),
    SuggestionSubmitted(SuggestionSubmittedPayload),
    ServerRestarting(ServerRestartingPayload),
    Ack,
}

/// Server-compatible CRC-32 IEEE hash over `[current_track_id, '\n', queue_ids...]`.
pub fn room_state_hash(current_track_id: Option<&str>, queue: &[TrackInfo]) -> u32 {
    let mut hasher = crc32fast::Hasher::new();
    if let Some(id) = current_track_id {
        hasher.update(id.as_bytes());
    }
    hasher.update(b"\n");
    for track in queue {
        hasher.update(track.id.as_bytes());
        hasher.update(b"\n");
    }
    hasher.finalize()
}

pub fn is_allowed_server_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("wss://")
        || lower.starts_with("ws://127.0.0.1")
        || lower.starts_with("ws://localhost")
}

#[derive(Debug, Clone, Default)]
pub struct ListenTogetherCodec {
    pub compression_enabled: bool,
}

impl ListenTogetherCodec {
    pub fn new(compression_enabled: bool) -> Self {
        Self {
            compression_enabled,
        }
    }

    pub fn encode(&self, msg: &ListenTogetherMessage, request_id: i64) -> Result<Vec<u8>> {
        let (msg_type, raw_payload) = match msg {
            ListenTogetherMessage::CreateRoom(p) => (message_types::CREATE_ROOM, p.encode_to_vec()),
            ListenTogetherMessage::JoinRoom(p) => (message_types::JOIN_ROOM, p.encode_to_vec()),
            ListenTogetherMessage::LeaveRoom => (message_types::LEAVE_ROOM, Vec::new()),
            ListenTogetherMessage::ApproveJoin(p) => {
                (message_types::APPROVE_JOIN, p.encode_to_vec())
            }
            ListenTogetherMessage::RejectJoin(p) => (message_types::REJECT_JOIN, p.encode_to_vec()),
            ListenTogetherMessage::PlaybackAction(p) => {
                (message_types::PLAYBACK_ACTION, p.encode_to_vec())
            }
            ListenTogetherMessage::SyncPlayback(p) => {
                (message_types::SYNC_PLAYBACK, p.encode_to_vec())
            }
            ListenTogetherMessage::BufferReady(p) => {
                (message_types::BUFFER_READY, p.encode_to_vec())
            }
            ListenTogetherMessage::KickUser(p) => (message_types::KICK_USER, p.encode_to_vec()),
            ListenTogetherMessage::TransferHost(p) => {
                (message_types::TRANSFER_HOST, p.encode_to_vec())
            }
            ListenTogetherMessage::Ping(p) => (message_types::PING, p.encode_to_vec()),
            ListenTogetherMessage::Pong(p) => (message_types::PONG, p.encode_to_vec()),
            ListenTogetherMessage::RequestSync => (message_types::REQUEST_SYNC, Vec::new()),
            ListenTogetherMessage::Reconnect(p) => (message_types::RECONNECT, p.encode_to_vec()),
            ListenTogetherMessage::SuggestTrack(p) => {
                (message_types::SUGGEST_TRACK, p.encode_to_vec())
            }
            ListenTogetherMessage::ApproveSuggestion(p) => {
                (message_types::APPROVE_SUGGESTION, p.encode_to_vec())
            }
            ListenTogetherMessage::RejectSuggestion(p) => {
                (message_types::REJECT_SUGGESTION, p.encode_to_vec())
            }
            ListenTogetherMessage::ClientCapabilities(p) => {
                (message_types::CLIENT_CAPABILITIES, p.encode_to_vec())
            }
            ListenTogetherMessage::ServerCapabilities(p) => {
                (message_types::SERVER_CAPABILITIES, p.encode_to_vec())
            }
            ListenTogetherMessage::RoomCreated(p) => {
                (message_types::ROOM_CREATED, p.encode_to_vec())
            }
            ListenTogetherMessage::JoinRequest(p) => {
                (message_types::JOIN_REQUEST, p.encode_to_vec())
            }
            ListenTogetherMessage::JoinApproved(p) => {
                (message_types::JOIN_APPROVED, p.encode_to_vec())
            }
            ListenTogetherMessage::JoinRejected(p) => {
                (message_types::JOIN_REJECTED, p.encode_to_vec())
            }
            ListenTogetherMessage::UserJoined(p) => (message_types::USER_JOINED, p.encode_to_vec()),
            ListenTogetherMessage::UserLeft(p) => (message_types::USER_LEFT, p.encode_to_vec()),
            ListenTogetherMessage::UserReconnected(p) => {
                (message_types::USER_RECONNECTED, p.encode_to_vec())
            }
            ListenTogetherMessage::UserDisconnected(p) => {
                (message_types::USER_DISCONNECTED, p.encode_to_vec())
            }
            ListenTogetherMessage::BufferWait(p) => (message_types::BUFFER_WAIT, p.encode_to_vec()),
            ListenTogetherMessage::BufferComplete(p) => {
                (message_types::BUFFER_COMPLETE, p.encode_to_vec())
            }
            ListenTogetherMessage::Error(p) => (message_types::ERROR, p.encode_to_vec()),
            ListenTogetherMessage::HostChanged(p) => {
                (message_types::HOST_CHANGED, p.encode_to_vec())
            }
            ListenTogetherMessage::Kicked(p) => (message_types::KICKED, p.encode_to_vec()),
            ListenTogetherMessage::SyncState(p) => (message_types::SYNC_STATE, p.encode_to_vec()),
            ListenTogetherMessage::Reconnected(p) => {
                (message_types::RECONNECTED, p.encode_to_vec())
            }
            ListenTogetherMessage::SuggestionReceived(p) => {
                (message_types::SUGGESTION_RECEIVED, p.encode_to_vec())
            }
            ListenTogetherMessage::SuggestionApproved(p) => {
                (message_types::SUGGESTION_APPROVED, p.encode_to_vec())
            }
            ListenTogetherMessage::SuggestionRejected(p) => {
                (message_types::SUGGESTION_REJECTED, p.encode_to_vec())
            }
            ListenTogetherMessage::SuggestionSubmitted(p) => {
                (message_types::SUGGESTION_SUBMITTED, p.encode_to_vec())
            }
            ListenTogetherMessage::ServerRestarting(p) => {
                (message_types::SERVER_RESTARTING, p.encode_to_vec())
            }
            ListenTogetherMessage::Ack => (message_types::ACK, Vec::new()),
        };

        if raw_payload.len() > MAX_PAYLOAD_BYTES {
            return Err(IntegrationsError::Protobuf(
                "Listen Together payload exceeds size limit".into(),
            ));
        }

        let mut payload = raw_payload;
        let mut compressed = false;
        if self.compression_enabled && payload.len() > COMPRESSION_THRESHOLD_BYTES {
            let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(&payload)?;
            let gz = encoder.finish()?;
            if gz.len() < payload.len() {
                payload = gz;
                compressed = true;
            }
        }

        let env = Envelope {
            msg_type: msg_type.to_string(),
            payload,
            compressed,
            request_id,
        };
        let encoded = env.encode_to_vec();
        if encoded.len() > MAX_ENVELOPE_BYTES {
            return Err(IntegrationsError::Protobuf(
                "Listen Together envelope exceeds size limit".into(),
            ));
        }
        Ok(encoded)
    }

    pub fn decode(&self, data: &[u8]) -> Result<(ListenTogetherMessage, i64)> {
        if data.len() > MAX_ENVELOPE_BYTES {
            return Err(IntegrationsError::Protobuf(
                "Listen Together envelope exceeds size limit".into(),
            ));
        }
        let env = Envelope::decode(data)
            .map_err(|e| IntegrationsError::Protobuf(format!("Invalid envelope: {e}")))?;
        if !message_types::KNOWN.contains(&env.msg_type.as_str()) {
            return Err(IntegrationsError::Protobuf(format!(
                "Unsupported Listen Together message type: {}",
                env.msg_type
            )));
        }

        let payload = if env.compressed {
            decompress_limited(&env.payload, MAX_PAYLOAD_BYTES)?
        } else {
            if env.payload.len() > MAX_PAYLOAD_BYTES {
                return Err(IntegrationsError::Protobuf(
                    "Listen Together payload exceeds size limit".into(),
                ));
            }
            env.payload
        };

        let bytes = payload.as_slice();
        let decode_err = |e: prost::DecodeError| IntegrationsError::Protobuf(e.to_string());
        let parsed = match env.msg_type.as_str() {
            message_types::CREATE_ROOM => ListenTogetherMessage::CreateRoom(
                CreateRoomPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::JOIN_ROOM => {
                ListenTogetherMessage::JoinRoom(JoinRoomPayload::decode(bytes).map_err(decode_err)?)
            }
            message_types::LEAVE_ROOM => ListenTogetherMessage::LeaveRoom,
            message_types::APPROVE_JOIN => ListenTogetherMessage::ApproveJoin(
                ApproveJoinPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::REJECT_JOIN => ListenTogetherMessage::RejectJoin(
                RejectJoinPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::PLAYBACK_ACTION => ListenTogetherMessage::PlaybackAction(
                PlaybackActionPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::SYNC_PLAYBACK => ListenTogetherMessage::SyncPlayback(
                PlaybackActionPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::BUFFER_READY => ListenTogetherMessage::BufferReady(
                BufferReadyPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::KICK_USER => {
                ListenTogetherMessage::KickUser(KickUserPayload::decode(bytes).map_err(decode_err)?)
            }
            message_types::TRANSFER_HOST => ListenTogetherMessage::TransferHost(
                TransferHostPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::PING => {
                ListenTogetherMessage::Ping(PingPayload::decode(bytes).map_err(decode_err)?)
            }
            message_types::PONG => {
                ListenTogetherMessage::Pong(PongPayload::decode(bytes).map_err(decode_err)?)
            }
            message_types::REQUEST_SYNC => ListenTogetherMessage::RequestSync,
            message_types::RECONNECT => ListenTogetherMessage::Reconnect(
                ReconnectPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::SUGGEST_TRACK => ListenTogetherMessage::SuggestTrack(
                SuggestTrackPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::APPROVE_SUGGESTION => ListenTogetherMessage::ApproveSuggestion(
                ApproveSuggestionPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::REJECT_SUGGESTION => ListenTogetherMessage::RejectSuggestion(
                RejectSuggestionPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::CLIENT_CAPABILITIES => ListenTogetherMessage::ClientCapabilities(
                ClientCapabilities::decode(bytes).map_err(decode_err)?,
            ),
            message_types::SERVER_CAPABILITIES => ListenTogetherMessage::ServerCapabilities(
                ServerCapabilities::decode(bytes).map_err(decode_err)?,
            ),
            message_types::ROOM_CREATED => ListenTogetherMessage::RoomCreated(
                RoomCreatedPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::JOIN_REQUEST => ListenTogetherMessage::JoinRequest(
                JoinRequestPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::JOIN_APPROVED => ListenTogetherMessage::JoinApproved(
                JoinApprovedPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::JOIN_REJECTED => ListenTogetherMessage::JoinRejected(
                JoinRejectedPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::USER_JOINED => ListenTogetherMessage::UserJoined(
                UserEventPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::USER_LEFT => ListenTogetherMessage::UserLeft(
                UserEventPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::USER_RECONNECTED => ListenTogetherMessage::UserReconnected(
                UserEventPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::USER_DISCONNECTED => ListenTogetherMessage::UserDisconnected(
                UserEventPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::BUFFER_WAIT => ListenTogetherMessage::BufferWait(
                BufferWaitPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::BUFFER_COMPLETE => ListenTogetherMessage::BufferComplete(
                BufferCompletePayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::ERROR => {
                ListenTogetherMessage::Error(ErrorPayload::decode(bytes).map_err(decode_err)?)
            }
            message_types::HOST_CHANGED => ListenTogetherMessage::HostChanged(
                HostChangedPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::KICKED => {
                ListenTogetherMessage::Kicked(KickedPayload::decode(bytes).map_err(decode_err)?)
            }
            message_types::SYNC_STATE => ListenTogetherMessage::SyncState(
                SyncStatePayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::RECONNECTED => ListenTogetherMessage::Reconnected(
                ReconnectedPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::SUGGESTION_RECEIVED => ListenTogetherMessage::SuggestionReceived(
                SuggestionReceivedPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::SUGGESTION_APPROVED => ListenTogetherMessage::SuggestionApproved(
                SuggestionApprovedPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::SUGGESTION_REJECTED => ListenTogetherMessage::SuggestionRejected(
                SuggestionRejectedPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::SUGGESTION_SUBMITTED => ListenTogetherMessage::SuggestionSubmitted(
                SuggestionSubmittedPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::SERVER_RESTARTING => ListenTogetherMessage::ServerRestarting(
                ServerRestartingPayload::decode(bytes).map_err(decode_err)?,
            ),
            message_types::ACK => ListenTogetherMessage::Ack,
            other => {
                return Err(IntegrationsError::Protobuf(format!(
                    "Unsupported Listen Together message type: {other}"
                )));
            }
        };
        Ok((parsed, env.request_id))
    }
}

fn decompress_limited(data: &[u8], max_bytes: usize) -> Result<Vec<u8>> {
    let mut decoder = GzDecoder::new(data);
    let mut out = Vec::with_capacity((data.len().saturating_mul(4)).min(max_bytes));
    let mut chunk = [0u8; 8192];
    loop {
        let n = decoder.read(&mut chunk).map_err(|e| {
            IntegrationsError::Protobuf(format!("Invalid compressed Listen Together payload: {e}"))
        })?;
        if n == 0 {
            break;
        }
        if out.len() + n > max_bytes {
            return Err(IntegrationsError::Protobuf(
                "Compressed Listen Together payload exceeds size limit".into(),
            ));
        }
        out.extend_from_slice(&chunk[..n]);
    }
    Ok(out)
}

#[derive(Debug, Clone)]
pub enum ListenTogetherEvent {
    Connected,
    Message {
        message: Box<ListenTogetherMessage>,
        request_id: i64,
    },
    Disconnected(String),
}

pub struct ListenTogetherClient {
    outbound_tx: mpsc::Sender<Vec<u8>>,
    shutdown_tx: watch::Sender<bool>,
    codec: ListenTogetherCodec,
}

impl ListenTogetherClient {
    pub async fn connect(
        server_url: &str,
        client_version: &str,
        event_tx: mpsc::UnboundedSender<ListenTogetherEvent>,
    ) -> Result<Self> {
        if !is_allowed_server_url(server_url) {
            return Err(IntegrationsError::Protocol(format!(
                "Disallowed Listen Together server URL: {server_url}"
            )));
        }
        let (ws, _) = connect_async(server_url)
            .await
            .map_err(|e| IntegrationsError::WebSocket(e.to_string()))?;
        let (mut sink, mut stream) = ws.split();
        let (outbound_tx, mut outbound_rx) = mpsc::channel::<Vec<u8>>(64);
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        let codec = ListenTogetherCodec::new(false);
        let hello = codec.encode(
            &ListenTogetherMessage::ClientCapabilities(ClientCapabilities {
                supports_protobuf: true,
                supports_compression: true,
                client_version: client_version.to_string(),
                features: SUPPORTED_FEATURES
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            }),
            0,
        )?;
        let _ = outbound_tx.send(hello).await;

        let codec_clone = ListenTogetherCodec::new(true);
        tokio::spawn(async move {
            let _ = event_tx.send(ListenTogetherEvent::Connected);
            loop {
                tokio::select! {
                    _ = shutdown_rx.changed() => {
                        let _ = sink.close().await;
                        break;
                    }
                    Some(bytes) = outbound_rx.recv() => {
                        if sink.send(Message::Binary(bytes.into())).await.is_err() {
                            let _ = event_tx.send(ListenTogetherEvent::Disconnected("write error".into()));
                            break;
                        }
                    }
                    incoming = stream.next() => {
                        match incoming {
                            Some(Ok(Message::Binary(bytes))) => {
                                match codec_clone.decode(&bytes) {
                                    Ok((message, request_id)) => {
                                        let _ = event_tx.send(ListenTogetherEvent::Message {
                                            message: Box::new(message),
                                            request_id,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = event_tx.send(ListenTogetherEvent::Disconnected(e.to_string()));
                                        break;
                                    }
                                }
                            }
                            Some(Ok(Message::Close(frame))) => {
                                let reason = frame.map(|f| f.reason.to_string()).unwrap_or_default();
                                let _ = event_tx.send(ListenTogetherEvent::Disconnected(reason));
                                break;
                            }
                            Some(Err(e)) => {
                                let _ = event_tx.send(ListenTogetherEvent::Disconnected(e.to_string()));
                                break;
                            }
                            None => {
                                let _ = event_tx.send(ListenTogetherEvent::Disconnected("eof".into()));
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }
        });

        Ok(Self {
            outbound_tx,
            shutdown_tx,
            codec: ListenTogetherCodec::new(true),
        })
    }

    pub async fn send(&self, msg: &ListenTogetherMessage, request_id: i64) -> Result<()> {
        let bytes = self.codec.encode(msg, request_id)?;
        self.outbound_tx
            .send(bytes)
            .await
            .map_err(|_| IntegrationsError::WebSocket("Listen Together socket closed".into()))
    }

    pub fn close(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}
