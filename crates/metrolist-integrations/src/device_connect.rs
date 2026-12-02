use crate::error::{IntegrationsError, Result};
use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit as HmacKeyInit, Mac};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use p256::elliptic_curve::Generate;
use p256::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use p256::{PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::time::Duration;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::{accept_hdr_async, connect_async};

pub const DEVICE_CONNECT_SERVICE_TYPE: &str = "_metrolist-connect._tcp.";
pub const DEVICE_CONNECT_MDNS_TYPE: &str = "_metrolist-connect._tcp.local.";
pub const DEVICE_CONNECT_PROTOCOL_VERSION: u32 = 2;
pub const DEVICE_CONNECT_MAX_FRAME_BYTES: usize = 64 * 1024;
pub const DEVICE_CONNECT_WS_PATH: &str = "/connect";

pub const TRANSCRIPT_LABEL: &str = "metrolist-device-connect-v2";
pub const HELLO_COMMITMENT_LABEL: &str = "metrolist-device-connect-v2/hello-commit";
pub const HELLO_NONCE_BYTES: usize = 16;
pub const HELLO_COMMITMENT_BYTES: usize = 32;
pub const MAX_HELLO_PUBLIC_KEY_BYTES: usize = 512;
pub const PAIR_SECRET_BYTES: usize = 32;
const GCM_IV_LEN: usize = 12;
const SAS_MODULUS: u64 = 1_000_000;

pub mod dc_message_types {
    pub const HELLO_COMMIT: &str = "hello_commit";
    pub const HELLO: &str = "hello";
    pub const IDENTITY: &str = "identity";
    pub const PAIR_PROOF: &str = "pair_proof";
    pub const PAIR_REQUEST: &str = "pair_request";
    pub const PAIR_APPROVE: &str = "pair_approve";
    pub const PAIR_COMMIT: &str = "pair_commit";
    pub const AUTH_RESULT: &str = "auth_result";
    pub const DEVICE_INFO: &str = "device_info";
    pub const PLAYBACK: &str = "playback";
    pub const PING: &str = "ping";
    pub const PONG: &str = "pong";
    pub const BYE: &str = "bye";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceConnectRole {
    Initiator,
    Responder,
}

impl DeviceConnectRole {
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::Initiator => "initiator",
            Self::Responder => "responder",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceConnectDeviceType {
    Unknown,
    Phone,
    Desktop,
    Tablet,
    Tv,
}

impl DeviceConnectDeviceType {
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Phone => "phone",
            Self::Desktop => "desktop",
            Self::Tablet => "tablet",
            Self::Tv => "tv",
        }
    }

    pub fn from_wire_name(s: Option<&str>) -> Self {
        match s.unwrap_or("").to_ascii_lowercase().as_str() {
            "phone" | "mobile" | "android" | "ios" => Self::Phone,
            "desktop" | "windows" | "macos" | "linux" => Self::Desktop,
            "tablet" => Self::Tablet,
            "tv" => Self::Tv,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EcKeyPair {
    pub public_key_spki: Vec<u8>,
    pub private_key_pkcs8: Vec<u8>,
}

/// Cryptographic primitives matching Metrolist `DeviceCrypto.jvm.kt` verbatim.
pub struct DeviceCrypto;

impl DeviceCrypto {
    pub fn generate_ec_key_pair() -> Result<EcKeyPair> {
        let secret = SecretKey::generate();
        let pkcs8 = secret
            .to_pkcs8_der()
            .map_err(|e| IntegrationsError::Crypto(format!("PKCS#8 encode failed: {e}")))?;
        let spki = secret
            .public_key()
            .to_public_key_der()
            .map_err(|e| IntegrationsError::Crypto(format!("SPKI encode failed: {e}")))?;
        Ok(EcKeyPair {
            public_key_spki: spki.as_bytes().to_vec(),
            private_key_pkcs8: pkcs8.as_bytes().to_vec(),
        })
    }

    pub fn derive_shared_secret(private_key_pkcs8: &[u8], peer_public: &[u8]) -> Result<Vec<u8>> {
        let secret = SecretKey::from_pkcs8_der(private_key_pkcs8)
            .map_err(|e| IntegrationsError::Crypto(format!("Invalid PKCS#8 key: {e}")))?;
        let peer_pub = PublicKey::from_public_key_der(peer_public)
            .or_else(|_| PublicKey::from_sec1_bytes(peer_public))
            .map_err(|e| IntegrationsError::Crypto(format!("Invalid peer public key: {e}")))?;
        let shared = p256::ecdh::diffie_hellman(secret.to_nonzero_scalar(), peer_pub.as_affine());
        Ok(shared.raw_secret_bytes().to_vec())
    }

    pub fn hkdf_sha256(ikm: &[u8], salt: Option<&[u8]>, info: &[u8]) -> Result<Vec<u8>> {
        let hk = Hkdf::<Sha256>::new(salt, ikm);
        let mut out = vec![0u8; 32];
        hk.expand(info, &mut out)
            .map_err(|e| IntegrationsError::Crypto(format!("HKDF expand failed: {e}")))?;
        Ok(out)
    }

    pub fn hmac_sha256(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
        let mut mac = <Hmac<Sha256> as HmacKeyInit>::new_from_slice(key)
            .map_err(|e| IntegrationsError::Crypto(format!("HMAC init failed: {e}")))?;
        mac.update(data);
        Ok(mac.finalize().into_bytes().to_vec())
    }

    pub fn sha256(data: &[u8]) -> Vec<u8> {
        Sha256::digest(data).to_vec()
    }

    pub fn aes_gcm_encrypt(key: &[u8], plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
        let cipher = Aes256Gcm::new_from_slice(key)
            .map_err(|e| IntegrationsError::Crypto(format!("AES-256-GCM key error: {e}")))?;
        let mut iv = [0u8; GCM_IV_LEN];
        getrandom::fill(&mut iv)
            .map_err(|e| IntegrationsError::Crypto(format!("AES-GCM IV rng error: {e}")))?;
        let nonce = Nonce::try_from(iv.as_slice())
            .map_err(|e| IntegrationsError::Crypto(format!("AES-GCM nonce error: {e}")))?;
        let mut buf = Vec::with_capacity(plaintext.len() + 16);
        buf.extend_from_slice(plaintext);
        cipher
            .encrypt_in_place(&nonce, aad, &mut buf)
            .map_err(|e| IntegrationsError::Crypto(format!("AES-GCM encrypt error: {e}")))?;
        let mut out = Vec::with_capacity(GCM_IV_LEN + buf.len());
        out.extend_from_slice(&iv);
        out.extend_from_slice(&buf);
        Ok(out)
    }

    pub fn aes_gcm_decrypt(key: &[u8], data: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
        if data.len() <= GCM_IV_LEN + 16 {
            return Err(IntegrationsError::Crypto(
                "AES-GCM ciphertext too short".into(),
            ));
        }
        let cipher = Aes256Gcm::new_from_slice(key)
            .map_err(|e| IntegrationsError::Crypto(format!("AES-256-GCM key error: {e}")))?;
        let (iv, ct) = data.split_at(GCM_IV_LEN);
        let nonce = Nonce::try_from(iv)
            .map_err(|e| IntegrationsError::Crypto(format!("AES-GCM nonce error: {e}")))?;
        let mut buf = ct.to_vec();
        cipher
            .decrypt_in_place(&nonce, aad, &mut buf)
            .map_err(|_| IntegrationsError::Crypto("AES-GCM authentication failed".into()))?;
        Ok(buf)
    }

    pub fn secure_random_bytes(len: usize) -> Result<Vec<u8>> {
        let mut out = vec![0u8; len];
        getrandom::fill(&mut out)
            .map_err(|e| IntegrationsError::Crypto(format!("Random error: {e}")))?;
        Ok(out)
    }
}

pub fn to_base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub fn from_canonical_base64(s: &str) -> Result<Vec<u8>> {
    let decoded = STANDARD
        .decode(s)
        .map_err(|e| IntegrationsError::Protocol(format!("Invalid base64: {e}")))?;
    if STANDARD.encode(&decoded) != s {
        return Err(IntegrationsError::Protocol(
            "Non-canonical base64 encoding".into(),
        ));
    }
    Ok(decoded)
}

pub fn constant_time_equals(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn is_valid_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub fn sanitize_device_name(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(64).collect()
}

pub fn device_connect_aad(msg_type: &str, seq: i64) -> Vec<u8> {
    format!("{TRANSCRIPT_LABEL}:{msg_type}:{seq}").into_bytes()
}

fn length_prefixed(parts: &[&[u8]]) -> Vec<u8> {
    let cap = parts.iter().map(|p| 4 + p.len()).sum();
    let mut out = Vec::with_capacity(cap);
    for p in parts {
        out.extend_from_slice(&(p.len() as u32).to_be_bytes());
        out.extend_from_slice(p);
    }
    out
}

#[derive(Debug, Clone)]
pub struct HelloMaterial {
    pub role: DeviceConnectRole,
    pub device_id: String,
    pub nonce: Vec<u8>,
    pub public_key: Vec<u8>,
}

impl HelloMaterial {
    pub fn validate(&self) -> Result<()> {
        if !is_valid_device_id(&self.device_id) {
            return Err(IntegrationsError::Protocol(
                "Invalid hello device id".into(),
            ));
        }
        if self.nonce.len() != HELLO_NONCE_BYTES {
            return Err(IntegrationsError::Protocol(
                "Invalid hello nonce length".into(),
            ));
        }
        if self.public_key.is_empty() || self.public_key.len() > MAX_HELLO_PUBLIC_KEY_BYTES {
            return Err(IntegrationsError::Protocol(
                "Invalid hello public key length".into(),
            ));
        }
        Ok(())
    }
}

pub fn device_connect_hello_commitment(material: &HelloMaterial) -> Result<Vec<u8>> {
    material.validate()?;
    let ver = DEVICE_CONNECT_PROTOCOL_VERSION.to_be_bytes();
    let data = length_prefixed(&[
        HELLO_COMMITMENT_LABEL.as_bytes(),
        &ver,
        material.role.wire_name().as_bytes(),
        material.device_id.as_bytes(),
        &material.nonce,
        &material.public_key,
    ]);
    Ok(DeviceCrypto::sha256(&data))
}

pub fn device_connect_hello_commitment_matches(
    material: &HelloMaterial,
    encoded_commitment: &str,
) -> bool {
    let Ok(expected) = device_connect_hello_commitment(material) else {
        return false;
    };
    let Ok(actual) = from_canonical_base64(encoded_commitment) else {
        return false;
    };
    actual.len() == HELLO_COMMITMENT_BYTES && constant_time_equals(&expected, &actual)
}

pub fn device_connect_transcript_hash(
    local: &HelloMaterial,
    peer: &HelloMaterial,
) -> Result<Vec<u8>> {
    let (initiator, responder) = match local.role {
        DeviceConnectRole::Initiator => (local, peer),
        DeviceConnectRole::Responder => (peer, local),
    };
    initiator.validate()?;
    responder.validate()?;
    let init_commit = device_connect_hello_commitment(initiator)?;
    let resp_commit = device_connect_hello_commitment(responder)?;
    let ver = DEVICE_CONNECT_PROTOCOL_VERSION.to_be_bytes();
    let data = length_prefixed(&[
        TRANSCRIPT_LABEL.as_bytes(),
        &ver,
        &init_commit,
        &resp_commit,
        initiator.role.wire_name().as_bytes(),
        initiator.device_id.as_bytes(),
        &initiator.nonce,
        &initiator.public_key,
        responder.role.wire_name().as_bytes(),
        responder.device_id.as_bytes(),
        &responder.nonce,
        &responder.public_key,
    ]);
    Ok(DeviceCrypto::sha256(&data))
}

pub fn device_connect_traffic_key(
    shared_secret: &[u8],
    transcript_hash: &[u8],
    sender_role: DeviceConnectRole,
) -> Result<Vec<u8>> {
    let info = format!("{TRANSCRIPT_LABEL}/{}", sender_role.wire_name());
    DeviceCrypto::hkdf_sha256(shared_secret, Some(transcript_hash), info.as_bytes())
}

pub fn device_connect_pair_secret(shared_secret: &[u8], transcript_hash: &[u8]) -> Result<Vec<u8>> {
    let info = format!("{TRANSCRIPT_LABEL}/pair-secret");
    DeviceCrypto::hkdf_sha256(shared_secret, Some(transcript_hash), info.as_bytes())
}

pub fn device_connect_sas(pair_secret: &[u8]) -> Result<String> {
    let info = format!("{TRANSCRIPT_LABEL}/sas");
    let bytes = DeviceCrypto::hmac_sha256(pair_secret, info.as_bytes())?;
    let val = ((u64::from(bytes[0]) & 0xff) << 24)
        | ((u64::from(bytes[1]) & 0xff) << 16)
        | ((u64::from(bytes[2]) & 0xff) << 8)
        | (u64::from(bytes[3]) & 0xff);
    Ok(format!("{:06}", val % SAS_MODULUS))
}

pub fn device_connect_proof(
    secret: &[u8],
    phase: &str,
    sender_role: DeviceConnectRole,
    sender_device_id: &str,
    receiver_device_id: &str,
    transcript_hash: &[u8],
) -> Result<String> {
    let input = length_prefixed(&[
        TRANSCRIPT_LABEL.as_bytes(),
        phase.as_bytes(),
        sender_role.wire_name().as_bytes(),
        sender_device_id.as_bytes(),
        receiver_device_id.as_bytes(),
        transcript_hash,
    ]);
    let mac = DeviceCrypto::hmac_sha256(secret, &input)?;
    Ok(to_base64(&mac))
}

pub fn device_connect_proof_matches(
    secret: &[u8],
    proof: &str,
    phase: &str,
    sender_role: DeviceConnectRole,
    sender_device_id: &str,
    receiver_device_id: &str,
    transcript_hash: &[u8],
) -> bool {
    let Ok(expected_b64) = device_connect_proof(
        secret,
        phase,
        sender_role,
        sender_device_id,
        receiver_device_id,
        transcript_hash,
    ) else {
        return false;
    };
    let Ok(expected) = from_canonical_base64(&expected_b64) else {
        return false;
    };
    let Ok(actual) = from_canonical_base64(proof) else {
        return false;
    };
    constant_time_equals(&expected, &actual)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DcWire {
    #[serde(rename = "v")]
    pub version: u32,
    #[serde(rename = "type")]
    pub msg_type: String,
    #[serde(default)]
    pub seq: i64,
    pub payload: String,
}

impl DcWire {
    pub fn cleartext(msg_type: &str, payload_json: &str) -> Self {
        Self {
            version: DEVICE_CONNECT_PROTOCOL_VERSION,
            msg_type: msg_type.to_string(),
            seq: 0,
            payload: payload_json.to_string(),
        }
    }

    pub fn encrypted(key: &[u8], msg_type: &str, seq: i64, plaintext_json: &str) -> Result<Self> {
        if seq <= 0 {
            return Err(IntegrationsError::Protocol(
                "Encrypted frame sequence must be positive".into(),
            ));
        }
        let aad = device_connect_aad(msg_type, seq);
        let cipher = DeviceCrypto::aes_gcm_encrypt(key, plaintext_json.as_bytes(), &aad)?;
        Ok(Self {
            version: DEVICE_CONNECT_PROTOCOL_VERSION,
            msg_type: msg_type.to_string(),
            seq,
            payload: to_base64(&cipher),
        })
    }

    pub fn decrypt_payload(&self, key: &[u8], prev_seq: i64) -> Result<String> {
        if self.version != DEVICE_CONNECT_PROTOCOL_VERSION {
            return Err(IntegrationsError::Protocol(
                "Unsupported DeviceConnect protocol version".into(),
            ));
        }
        if self.seq <= 0 || self.seq <= prev_seq {
            return Err(IntegrationsError::Protocol(format!(
                "Non-monotonic sequence {} (prev {prev_seq})",
                self.seq
            )));
        }
        let cipher = from_canonical_base64(&self.payload)?;
        let aad = device_connect_aad(&self.msg_type, self.seq);
        let plain = DeviceCrypto::aes_gcm_decrypt(key, &cipher, &aad)?;
        String::from_utf8(plain)
            .map_err(|_| IntegrationsError::Protocol("Non-UTF8 decrypted payload".into()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloCommitPayload {
    pub version: u32,
    pub role: String,
    pub device_id: String,
    pub commitment: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloPayload {
    pub version: u32,
    pub role: String,
    pub device_id: String,
    pub nonce: String,
    pub public_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfoPayload {
    pub device_id: String,
    pub device_name: String,
    pub model: String,
    #[serde(default)]
    pub playback_version: u32,
    #[serde(default)]
    pub supports_playback_clock: bool,
    #[serde(default)]
    pub supports_playback_pitch: bool,
    #[serde(default)]
    pub device_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredDevicePair {
    pub peer_device_id: String,
    pub peer_device_name: String,
    pub peer_model: String,
    pub account_fingerprint: String,
    pub anonymous: bool,
    pub secret_base64: String,
    pub peer_device_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredPeer {
    pub service_name: String,
    pub device_id: String,
    pub device_name: String,
    pub device_type: DeviceConnectDeviceType,
    pub host: String,
    pub port: u16,
}

pub fn build_txt_records(
    device_id: &str,
    device_name: &str,
    device_type: DeviceConnectDeviceType,
) -> Vec<(String, String)> {
    let safe_name: String = sanitize_device_name(device_name).chars().take(48).collect();
    vec![
        ("deviceId".to_string(), device_id.to_string()),
        ("deviceName".to_string(), safe_name),
        (
            "deviceType".to_string(),
            device_type.wire_name().to_string(),
        ),
    ]
}

/// Manages DeviceConnect mDNS advertisement, peer discovery, and local WebSocket `/connect` server.
pub struct LocalDeviceServer {
    port: u16,
    shutdown_tx: watch::Sender<bool>,
}

impl LocalDeviceServer {
    pub async fn start(
        bind_addr: IpAddr,
        port: u16,
        on_connection: mpsc::UnboundedSender<(
            SocketAddr,
            tokio_tungstenite::WebSocketStream<TcpStream>,
        )>,
    ) -> Result<Self> {
        let listener = TcpListener::bind(SocketAddr::new(bind_addr, port)).await?;
        let actual_port = listener.local_addr()?.port();
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_rx.changed() => break,
                    accepted = listener.accept() => {
                        let Ok((stream, addr)) = accepted else { break; };
                        let tx = on_connection.clone();
                        tokio::spawn(async move {
                            #[allow(clippy::result_large_err)]
                            let ws = accept_hdr_async(stream, |req: &Request, resp: Response| {
                                if req.uri().path() != DEVICE_CONNECT_WS_PATH {
                                    let err = ErrorResponse::new(Some("Not Found".to_string()));
                                    return Err(err);
                                }
                                Ok(resp)
                            })
                            .await;
                            if let Ok(socket) = ws {
                                let _ = tx.send((addr, socket));
                            }
                        });
                    }
                }
            }
        });

        Ok(Self {
            port: actual_port,
            shutdown_tx,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn stop(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

pub struct DeviceDiscovery {
    daemon: ServiceDaemon,
}

impl DeviceDiscovery {
    pub fn new() -> Result<Self> {
        let daemon = ServiceDaemon::new()
            .map_err(|e| IntegrationsError::Protocol(format!("mDNS daemon error: {e}")))?;
        Ok(Self { daemon })
    }

    pub fn register(
        &self,
        device_id: &str,
        device_name: &str,
        port: u16,
        device_type: DeviceConnectDeviceType,
        local_ip: Ipv4Addr,
    ) -> Result<()> {
        let instance = format!("metrolist-{device_id}");
        let host = format!("{local_ip}.local.");
        let props = build_txt_records(device_id, device_name, device_type);
        let prop_refs: Vec<(&str, &str)> = props
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let info = ServiceInfo::new(
            DEVICE_CONNECT_MDNS_TYPE,
            &instance,
            &host,
            IpAddr::V4(local_ip),
            port,
            &prop_refs[..],
        )
        .map_err(|e| IntegrationsError::Protocol(format!("mDNS register info: {e}")))?;
        self.daemon
            .register(info)
            .map_err(|e| IntegrationsError::Protocol(format!("mDNS register error: {e}")))
    }

    pub async fn discover_once(
        &self,
        duration: Duration,
        exclude_device_id: Option<&str>,
    ) -> Result<Vec<DiscoveredPeer>> {
        let rx = self
            .daemon
            .browse(DEVICE_CONNECT_MDNS_TYPE)
            .map_err(|e| IntegrationsError::Protocol(format!("mDNS browse: {e}")))?;
        let mut peers: HashMap<String, DiscoveredPeer> = HashMap::new();
        let deadline = tokio::time::Instant::now() + duration;
        while tokio::time::Instant::now() < deadline {
            while let Ok(ev) = rx.try_recv() {
                if let ServiceEvent::ServiceResolved(info) = ev {
                    let dev_id = info
                        .get_property_val_str("deviceId")
                        .unwrap_or_default()
                        .to_string();
                    if dev_id.is_empty() || exclude_device_id == Some(dev_id.as_str()) {
                        continue;
                    }
                    if let Some(ip) = info.get_addresses_v4().into_iter().next() {
                        let dev_name = sanitize_device_name(
                            info.get_property_val_str("deviceName").unwrap_or(&dev_id),
                        );
                        let dev_type = DeviceConnectDeviceType::from_wire_name(
                            info.get_property_val_str("deviceType"),
                        );
                        peers.insert(
                            dev_id.clone(),
                            DiscoveredPeer {
                                service_name: info.get_fullname().to_string(),
                                device_id: dev_id,
                                device_name: dev_name,
                                device_type: dev_type,
                                host: ip.to_string(),
                                port: info.get_port(),
                            },
                        );
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        let _ = self.daemon.stop_browse(DEVICE_CONNECT_MDNS_TYPE);
        Ok(peers.into_values().collect())
    }
}

impl Drop for DeviceDiscovery {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

pub async fn connect_peer_ws(
    host: &str,
    port: u16,
) -> Result<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>> {
    let url = format!("ws://{host}:{port}{DEVICE_CONNECT_WS_PATH}");
    let (ws, _) = connect_async(&url)
        .await
        .map_err(|e| IntegrationsError::WebSocket(format!("DeviceConnect connect error: {e}")))?;
    Ok(ws)
}

pub struct EncryptedPeerSession {
    pub outbound_key: Vec<u8>,
    pub inbound_key: Vec<u8>,
    pub pair_secret: Vec<u8>,
    pub sas: String,
    pub next_tx_seq: i64,
    pub prev_rx_seq: i64,
}

impl EncryptedPeerSession {
    pub fn from_hello_secrets(
        local: &HelloMaterial,
        peer: &HelloMaterial,
        local_private_pkcs8: &[u8],
    ) -> Result<Self> {
        let shared = DeviceCrypto::derive_shared_secret(local_private_pkcs8, &peer.public_key)?;
        let transcript = device_connect_transcript_hash(local, peer)?;
        let outbound_key = device_connect_traffic_key(&shared, &transcript, local.role)?;
        let peer_role = match local.role {
            DeviceConnectRole::Initiator => DeviceConnectRole::Responder,
            DeviceConnectRole::Responder => DeviceConnectRole::Initiator,
        };
        let inbound_key = device_connect_traffic_key(&shared, &transcript, peer_role)?;
        let pair_secret = device_connect_pair_secret(&shared, &transcript)?;
        let sas = device_connect_sas(&pair_secret)?;
        Ok(Self {
            outbound_key,
            inbound_key,
            pair_secret,
            sas,
            next_tx_seq: 1,
            prev_rx_seq: 0,
        })
    }

    pub fn encrypt_frame(&mut self, msg_type: &str, plaintext_json: &str) -> Result<String> {
        let seq = self.next_tx_seq;
        self.next_tx_seq += 1;
        let wire = DcWire::encrypted(&self.outbound_key, msg_type, seq, plaintext_json)?;
        Ok(serde_json::to_string(&wire)?)
    }

    pub fn decrypt_frame(&mut self, raw_json: &str) -> Result<(String, String)> {
        let wire: DcWire = serde_json::from_str(raw_json)?;
        let plain = wire.decrypt_payload(&self.inbound_key, self.prev_rx_seq)?;
        self.prev_rx_seq = wire.seq;
        Ok((wire.msg_type, plain))
    }
}

pub async fn send_wire_text<S>(sink: &mut S, text: String) -> Result<()>
where
    S: SinkExt<Message> + Unpin,
    S::Error: std::fmt::Display,
{
    sink.send(Message::Text(text.into()))
        .await
        .map_err(|e| IntegrationsError::WebSocket(e.to_string()))
}

pub async fn recv_wire_text<S>(stream: &mut S) -> Option<String>
where
    S: StreamExt<Item = std::result::Result<Message, tokio_tungstenite::tungstenite::Error>>
        + Unpin,
{
    while let Some(item) = stream.next().await {
        match item {
            Ok(Message::Text(t)) => return Some(t.to_string()),
            Ok(Message::Close(_)) | Err(_) => return None,
            _ => continue,
        }
    }
    None
}

pub struct DevicePairCache {
    pairs: Arc<Mutex<Vec<StoredDevicePair>>>,
}

impl DevicePairCache {
    pub fn from_json(json_str: Option<&str>) -> Self {
        let loaded = json_str
            .and_then(|s| serde_json::from_str::<Vec<StoredDevicePair>>(s).ok())
            .unwrap_or_default();
        Self {
            pairs: Arc::new(Mutex::new(loaded)),
        }
    }

    pub fn upsert(&self, pair: StoredDevicePair) {
        let mut guard = self.pairs.lock().expect("pair cache lock");
        guard.retain(|p| {
            !(p.peer_device_id == pair.peer_device_id
                && p.account_fingerprint == pair.account_fingerprint
                && p.anonymous == pair.anonymous)
        });
        guard.push(pair);
    }

    pub fn find(
        &self,
        peer_device_id: &str,
        account_fingerprint: &str,
        anonymous: bool,
    ) -> Option<StoredDevicePair> {
        let guard = self.pairs.lock().expect("pair cache lock");
        guard
            .iter()
            .find(|p| {
                p.peer_device_id == peer_device_id
                    && p.account_fingerprint == account_fingerprint
                    && p.anonymous == anonymous
            })
            .cloned()
    }

    pub fn to_json(&self) -> Result<String> {
        let guard = self.pairs.lock().expect("pair cache lock");
        Ok(serde_json::to_string(&*guard)?)
    }
}
