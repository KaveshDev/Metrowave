use crate::error::{IntegrationsError, Result};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use quick_xml::Reader;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::time::{Duration, timeout};
#[cfg(not(target_os = "android"))]
use tokio_native_tls::TlsConnector;
#[cfg(target_os = "android")]
use tokio_rustls::TlsConnector;

pub const GOOGLE_CAST_PORT: u16 = 8009;
pub const FCAST_PORT: u16 = 46899;
pub const DEFAULT_MEDIA_RECEIVER_APP_ID: &str = "CC1AD845";
pub const CAST_CONNECTION_NS: &str = "urn:x-cast:com.google.cast.tp.connection";
pub const CAST_HEARTBEAT_NS: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
pub const CAST_RECEIVER_NS: &str = "urn:x-cast:com.google.cast.receiver";
pub const CAST_MEDIA_NS: &str = "urn:x-cast:com.google.cast.media";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CastProtocol {
    GoogleCast,
    Dlna,
    Fcast,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastDevice {
    pub id: String,
    pub name: String,
    pub protocol: CastProtocol,
    pub host: String,
    pub port: u16,
    pub location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CastMedia {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub artwork_url: Option<String>,
    pub mime_type: String,
    pub duration_ms: i64,
    pub content_length_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CastSessionState {
    pub connected: bool,
    pub is_playing: bool,
    pub is_buffering: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub volume: f32,
    pub has_ended: bool,
}

impl Default for CastSessionState {
    fn default() -> Self {
        Self {
            connected: false,
            is_playing: false,
            is_buffering: false,
            position_ms: 0,
            duration_ms: 0,
            volume: 1.0,
            has_ended: false,
        }
    }
}

/// HTTP `Range: bytes=...` single-range parser matching `CastProxyServer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    pub start: u64,
    pub end: u64,
}

impl ByteRange {
    pub fn len(self) -> u64 {
        self.end - self.start + 1
    }

    pub fn is_empty(self) -> bool {
        self.end < self.start
    }

    pub fn parse(header: &str, total_len: u64) -> Option<Self> {
        if total_len == 0 {
            return None;
        }
        let spec = header.trim().strip_prefix("bytes=")?;
        if spec.contains(',') {
            return None;
        }
        let (start_str, end_str) = spec.split_once('-')?;
        if start_str.is_empty() {
            let suffix: u64 = end_str.trim().parse().ok()?;
            if suffix == 0 {
                return None;
            }
            let start = total_len.saturating_sub(suffix);
            return Some(Self {
                start,
                end: total_len - 1,
            });
        }
        let start: u64 = start_str.trim().parse().ok()?;
        if start >= total_len {
            return None;
        }
        let end = if end_str.trim().is_empty() {
            total_len - 1
        } else {
            let requested_end: u64 = end_str.trim().parse().ok()?;
            if requested_end < start {
                return None;
            }
            requested_end.min(total_len - 1)
        };
        Some(Self { start, end })
    }
}

/// Proxied track source stored in `CastProxyServer`.
#[derive(Clone)]
pub enum ProxySource {
    InMemory {
        bytes: Arc<Vec<u8>>,
        mime_type: String,
    },
    UpstreamUrl {
        url: String,
        mime_type: String,
        content_length: u64,
        user_agent: Option<String>,
    },
}

/// Lightweight local HTTP range proxy server for Google Cast, DLNA, and FCast receivers.
pub struct CastProxyServer {
    port: u16,
    streams: Arc<Mutex<HashMap<String, ProxySource>>>,
    shutdown_tx: watch::Sender<bool>,
}

impl CastProxyServer {
    pub async fn start(bind_addr: IpAddr) -> Result<Self> {
        let listener = TcpListener::bind(SocketAddr::new(bind_addr, 0)).await?;
        let port = listener.local_addr()?.port();
        let streams: Arc<Mutex<HashMap<String, ProxySource>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let http = metrolist_innertube::configure_http_builder(reqwest::Client::builder(), false)
            .build()?;

        let streams_bg = Arc::clone(&streams);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_rx.changed() => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _peer)) = accepted else { break; };
                        let map = Arc::clone(&streams_bg);
                        let client = http.clone();
                        tokio::spawn(async move {
                            let _ = handle_proxy_connection(stream, map, client).await;
                        });
                    }
                }
            }
        });

        Ok(Self {
            port,
            streams,
            shutdown_tx,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn stage(&self, source: ProxySource) -> Result<String> {
        let mut token_bytes = [0u8; 24];
        getrandom::fill(&mut token_bytes)
            .map_err(|e| IntegrationsError::Crypto(format!("Proxy token rng: {e}")))?;
        let token = URL_SAFE_NO_PAD.encode(token_bytes);
        self.streams
            .lock()
            .expect("proxy streams poisoned")
            .insert(token.clone(), source);
        Ok(token)
    }

    pub fn media_url(&self, host_ip: &str, token: &str) -> String {
        format!("http://{host_ip}:{}/stream/{token}", self.port)
    }

    pub fn stop(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

async fn handle_proxy_connection(
    stream: TcpStream,
    streams: Arc<Mutex<HashMap<String, ProxySource>>>,
    http: reqwest::Client,
) -> Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).await? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        write_half
            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
            .await?;
        return Ok(());
    }
    let method = parts[0];
    let path = parts[1];
    let mut range_hdr: Option<String> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("range")
        {
            range_hdr = Some(v.trim().to_string());
        }
    }

    if method != "GET" && method != "HEAD" {
        write_half
            .write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n")
            .await?;
        return Ok(());
    }

    let token = path
        .trim_start_matches("/stream/")
        .split('?')
        .next()
        .unwrap_or("");
    let source = streams
        .lock()
        .expect("proxy lock poisoned")
        .get(token)
        .cloned();
    let Some(source) = source else {
        write_half
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
            .await?;
        return Ok(());
    };

    match source {
        ProxySource::InMemory { bytes, mime_type } => {
            let total = bytes.len() as u64;
            if let Some(rh) = range_hdr {
                let Some(br) = ByteRange::parse(&rh, total) else {
                    let hdr = format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\n\r\n"
                    );
                    write_half.write_all(hdr.as_bytes()).await?;
                    return Ok(());
                };
                let slice = &bytes[br.start as usize..=br.end as usize];
                let hdr = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: {mime_type}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {}-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    br.start,
                    br.end,
                    slice.len()
                );
                write_half.write_all(hdr.as_bytes()).await?;
                if method == "GET" {
                    write_half.write_all(slice).await?;
                }
            } else {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {mime_type}\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                );
                write_half.write_all(hdr.as_bytes()).await?;
                if method == "GET" {
                    write_half.write_all(&bytes).await?;
                }
            }
        }
        ProxySource::UpstreamUrl {
            url,
            mime_type,
            content_length,
            user_agent,
        } => {
            let parsed_range = range_hdr
                .as_deref()
                .and_then(|r| ByteRange::parse(r, content_length));
            if range_hdr.is_some() && parsed_range.is_none() {
                let hdr = format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{content_length}\r\nContent-Length: 0\r\n\r\n"
                );
                write_half.write_all(hdr.as_bytes()).await?;
                return Ok(());
            }
            let mut req = http.get(&url);
            if let Some(ua) = user_agent {
                req = req.header(reqwest::header::USER_AGENT, ua);
            }
            if let Some(br) = parsed_range {
                req = req.header(
                    reqwest::header::RANGE,
                    format!("bytes={}-{}", br.start, br.end),
                );
            }
            let mut resp = req.send().await?;
            let status_line = if let Some(br) = parsed_range {
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: {mime_type}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {}-{}/{content_length}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    br.start,
                    br.end,
                    br.len()
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {mime_type}\r\nAccept-Ranges: bytes\r\nContent-Length: {content_length}\r\nConnection: close\r\n\r\n"
                )
            };
            write_half.write_all(status_line.as_bytes()).await?;
            if method == "GET" {
                while let Some(chunk) = resp.chunk().await? {
                    write_half.write_all(&chunk).await?;
                }
            }
        }
    }
    write_half.flush().await?;
    Ok(())
}

/// Google Cast V2 wire message (`CastMessage` protobuf on TLS port 8009 with 4-byte BE header).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastWireMessage {
    pub source_id: String,
    pub destination_id: String,
    pub namespace: String,
    pub payload_utf8: String,
}

impl CastWireMessage {
    /// Encodes as `[4-byte BE length][CastMessage protobuf]`.
    pub fn encode_framed(&self) -> Vec<u8> {
        let mut msg = Vec::with_capacity(
            32 + self.source_id.len()
                + self.destination_id.len()
                + self.namespace.len()
                + self.payload_utf8.len(),
        );
        // field 1: protocol_version = 0 (CASTV2_1_0)
        write_varint_field(&mut msg, 1, 0);
        // field 2: source_id
        write_string_field(&mut msg, 2, &self.source_id);
        // field 3: destination_id
        write_string_field(&mut msg, 3, &self.destination_id);
        // field 4: namespace
        write_string_field(&mut msg, 4, &self.namespace);
        // field 5: payload_type = 0 (STRING)
        write_varint_field(&mut msg, 5, 0);
        // field 6: payload_utf8
        write_string_field(&mut msg, 6, &self.payload_utf8);

        let mut framed = Vec::with_capacity(4 + msg.len());
        framed.extend_from_slice(&(msg.len() as u32).to_be_bytes());
        framed.extend_from_slice(&msg);
        framed
    }

    pub fn decode_body(bytes: &[u8]) -> Result<Self> {
        let mut pos = 0usize;
        let mut source_id = String::new();
        let mut destination_id = String::new();
        let mut namespace = String::new();
        let mut payload_utf8 = String::new();

        while pos < bytes.len() {
            let tag = read_varint(bytes, &mut pos)?;
            let field = tag >> 3;
            let wire = tag & 0x07;
            match wire {
                0 => {
                    let _ = read_varint(bytes, &mut pos)?;
                }
                2 => {
                    let len = read_varint(bytes, &mut pos)? as usize;
                    if pos + len > bytes.len() {
                        return Err(IntegrationsError::Cast(
                            "Truncated CastMessage field".into(),
                        ));
                    }
                    let slice = &bytes[pos..pos + len];
                    pos += len;
                    let text = std::str::from_utf8(slice)
                        .map_err(|_| IntegrationsError::Cast("Non-UTF8 CastMessage string".into()))?
                        .to_string();
                    match field {
                        2 => source_id = text,
                        3 => destination_id = text,
                        4 => namespace = text,
                        6 => payload_utf8 = text,
                        _ => {}
                    }
                }
                _ => {
                    return Err(IntegrationsError::Cast(format!(
                        "Unsupported wire type {wire}"
                    )));
                }
            }
        }
        Ok(Self {
            source_id,
            destination_id,
            namespace,
            payload_utf8,
        })
    }
}

fn write_varint_field(out: &mut Vec<u8>, field: u64, value: u64) {
    write_varint(out, field << 3);
    write_varint(out, value);
}

fn write_string_field(out: &mut Vec<u8>, field: u64, value: &str) {
    write_varint(out, (field << 3) | 2);
    write_varint(out, value.len() as u64);
    out.extend_from_slice(value.as_bytes());
}

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        if (value & !0x7f) == 0 {
            out.push(value as u8);
            return;
        }
        out.push(((value & 0x7f) as u8) | 0x80);
        value >>= 7;
    }
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Result<u64> {
    let mut res = 0u64;
    let mut shift = 0u32;
    while shift < 64 {
        let b = *bytes
            .get(*pos)
            .ok_or_else(|| IntegrationsError::Cast("Truncated varint".into()))?;
        *pos += 1;
        res |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok(res);
        }
        shift += 7;
    }
    Err(IntegrationsError::Cast("Malformed Cast varint".into()))
}

pub fn google_cast_media_info(media_url: &str, media: &CastMedia) -> Value {
    let content_type = media
        .mime_type
        .split(';')
        .next()
        .unwrap_or("audio/mp4")
        .trim();
    let mut metadata = json!({
        "metadataType": 3,
        "title": media.title,
    });
    if let Some(artist) = media.artist.as_deref().filter(|s| !s.trim().is_empty()) {
        metadata["artist"] = json!(artist);
    }
    if let Some(album) = media.album.as_deref().filter(|s| !s.trim().is_empty()) {
        metadata["albumName"] = json!(album);
    }
    if let Some(art) = media
        .artwork_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        metadata["images"] = json!([{ "url": art }]);
    }
    json!({
        "contentId": media_url,
        "streamType": "BUFFERED",
        "contentType": content_type,
        "duration": (media.duration_ms as f64) / 1000.0,
        "metadata": metadata,
    })
}

/// Async Google Cast receiver session over TLS (port 8009).
pub struct GoogleCastClient {
    outbound_tx: mpsc::Sender<CastWireMessage>,
    source_id: String,
    transport_id: String,
    media_session_id: Option<i64>,
    request_seq: std::sync::atomic::AtomicI64,
    shutdown_tx: watch::Sender<bool>,
}

#[cfg(target_os = "android")]
#[derive(Debug)]
struct CastAcceptAnyCert;

#[cfg(target_os = "android")]
impl rustls::client::danger::ServerCertVerifier for CastAcceptAnyCert {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(not(target_os = "android"))]
async fn connect_cast_tls(host: &str, port: u16) -> Result<tokio_native_tls::TlsStream<TcpStream>> {
    let tcp = TcpStream::connect((host, port)).await?;
    let raw_tls = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .build()
        .map_err(|e| IntegrationsError::Cast(format!("TLS init: {e}")))?;
    let connector = TlsConnector::from(raw_tls);
    connector
        .connect(host, tcp)
        .await
        .map_err(|e| IntegrationsError::Cast(format!("Cast TLS connect: {e}")))
}

#[cfg(target_os = "android")]
async fn connect_cast_tls(
    host: &str,
    port: u16,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>> {
    use std::sync::Arc;
    let tcp = TcpStream::connect((host, port)).await?;
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| IntegrationsError::Cast(format!("TLS init: {e}")))?
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(CastAcceptAnyCert))
    .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(cfg));
    let server_name =
        rustls::pki_types::ServerName::try_from(host.to_string()).unwrap_or_else(|_| {
            rustls::pki_types::ServerName::IpAddress(
                std::net::IpAddr::V4(Ipv4Addr::LOCALHOST).into(),
            )
        });
    connector
        .connect(server_name, tcp)
        .await
        .map_err(|e| IntegrationsError::Cast(format!("Cast TLS connect: {e}")))
}

impl GoogleCastClient {
    pub async fn connect(
        host: &str,
        port: u16,
    ) -> Result<(Self, mpsc::UnboundedReceiver<CastWireMessage>)> {
        let tls = connect_cast_tls(host, port).await?;

        let (mut reader, mut writer) = tokio::io::split(tls);
        let (outbound_tx, mut outbound_rx) = mpsc::channel::<CastWireMessage>(32);
        let (inbound_tx, inbound_rx) = mpsc::unbounded_channel::<CastWireMessage>();
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        let mut rnd = [0u8; 4];
        let _ = getrandom::fill(&mut rnd);
        let source_id = format!("sender-{}", u32::from_le_bytes(rnd));

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_rx.changed() => break,
                    Some(msg) = outbound_rx.recv() => {
                        let framed = msg.encode_framed();
                        if writer.write_all(&framed).await.is_err() {
                            break;
                        }
                        let _ = writer.flush().await;
                    }
                    hdr_res = async {
                        let mut hdr = [0u8; 4];
                        reader.read_exact(&mut hdr).await?;
                        let len = u32::from_be_bytes(hdr) as usize;
                        if len > 256 * 1024 {
                            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "Cast frame too large"));
                        }
                        let mut body = vec![0u8; len];
                        reader.read_exact(&mut body).await?;
                        Ok::<Vec<u8>, std::io::Error>(body)
                    } => {
                        match hdr_res {
                            Ok(body) => {
                                if let Ok(parsed) = CastWireMessage::decode_body(&body) {
                                    let _ = inbound_tx.send(parsed);
                                }
                            }
                            Err(_) => break,
                        }
                    }
                }
            }
        });

        let client = Self {
            outbound_tx,
            source_id: source_id.clone(),
            transport_id: "receiver-0".to_string(),
            media_session_id: None,
            request_seq: std::sync::atomic::AtomicI64::new(1),
            shutdown_tx,
        };
        client
            .send_message("receiver-0", CAST_CONNECTION_NS, r#"{"type":"CONNECT"}"#)
            .await?;
        Ok((client, inbound_rx))
    }

    pub fn set_transport(&mut self, transport_id: String, media_session_id: Option<i64>) {
        self.transport_id = transport_id;
        self.media_session_id = media_session_id;
    }

    fn next_req_id(&self) -> i64 {
        self.request_seq
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    }

    pub async fn send_message(&self, dest: &str, ns: &str, json_payload: &str) -> Result<()> {
        self.outbound_tx
            .send(CastWireMessage {
                source_id: self.source_id.clone(),
                destination_id: dest.to_string(),
                namespace: ns.to_string(),
                payload_utf8: json_payload.to_string(),
            })
            .await
            .map_err(|_| IntegrationsError::Cast("Cast receiver closed".into()))
    }

    pub async fn ping(&self) -> Result<()> {
        self.send_message("receiver-0", CAST_HEARTBEAT_NS, r#"{"type":"PING"}"#)
            .await
    }

    pub async fn launch_default_receiver(&self) -> Result<()> {
        let payload = json!({
            "type": "LAUNCH",
            "appId": DEFAULT_MEDIA_RECEIVER_APP_ID,
            "requestId": self.next_req_id(),
        });
        self.send_message("receiver-0", CAST_RECEIVER_NS, &payload.to_string())
            .await
    }

    pub async fn load(
        &self,
        media_url: &str,
        media: &CastMedia,
        position_ms: i64,
        autoplay: bool,
    ) -> Result<()> {
        let payload = json!({
            "type": "LOAD",
            "requestId": self.next_req_id(),
            "media": google_cast_media_info(media_url, media),
            "autoplay": autoplay,
            "currentTime": (position_ms as f64) / 1000.0,
        });
        self.send_message(&self.transport_id, CAST_MEDIA_NS, &payload.to_string())
            .await
    }

    pub async fn play(&self) -> Result<()> {
        self.send_media_command("PLAY", None).await
    }

    pub async fn pause(&self) -> Result<()> {
        self.send_media_command("PAUSE", None).await
    }

    pub async fn seek(&self, position_ms: i64) -> Result<()> {
        self.send_media_command(
            "SEEK",
            Some(json!({ "currentTime": (position_ms as f64) / 1000.0 })),
        )
        .await
    }

    pub async fn stop(&self) -> Result<()> {
        self.send_media_command("STOP", None).await
    }

    pub async fn set_volume(&self, level: f32) -> Result<()> {
        let payload = json!({
            "type": "SET_VOLUME",
            "requestId": self.next_req_id(),
            "volume": { "level": level.clamp(0.0, 1.0) },
        });
        self.send_message("receiver-0", CAST_RECEIVER_NS, &payload.to_string())
            .await
    }

    async fn send_media_command(&self, cmd: &str, extra: Option<Value>) -> Result<()> {
        let mut obj = json!({
            "type": cmd,
            "requestId": self.next_req_id(),
        });
        if let Some(msid) = self.media_session_id {
            obj["mediaSessionId"] = json!(msid);
        }
        if let Some(Value::Object(extra_map)) = extra {
            for (k, v) in extra_map {
                obj[k] = v;
            }
        }
        self.send_message(&self.transport_id, CAST_MEDIA_NS, &obj.to_string())
            .await
    }

    pub fn close(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

/// FCast protocol constants and framing (`[4-byte LE length][1-byte opcode][UTF-8 JSON]`).
pub mod fcast {
    pub const OPCODE_PLAY: u8 = 1;
    pub const OPCODE_PAUSE: u8 = 2;
    pub const OPCODE_RESUME: u8 = 3;
    pub const OPCODE_STOP: u8 = 4;
    pub const OPCODE_SEEK: u8 = 5;
    pub const OPCODE_PLAYBACK_UPDATE: u8 = 6;
    pub const OPCODE_VOLUME_UPDATE: u8 = 7;
    pub const OPCODE_SET_VOLUME: u8 = 8;
    pub const OPCODE_PLAYBACK_ERROR: u8 = 9;
    pub const OPCODE_VERSION: u8 = 11;
    pub const OPCODE_PING: u8 = 12;
    pub const OPCODE_PONG: u8 = 13;
    pub const OPCODE_INITIAL: u8 = 14;
    pub const OPCODE_SUBSCRIBE_EVENT: u8 = 17;
    pub const OPCODE_EVENT: u8 = 19;
    pub const MAX_PACKET_SIZE: usize = 32_000;
}

pub fn encode_fcast_packet(opcode: u8, json_body: Option<&str>) -> Result<Vec<u8>> {
    let body_bytes = json_body.map(|s| s.as_bytes()).unwrap_or(&[]);
    let len = body_bytes.len() + 1;
    if len > fcast::MAX_PACKET_SIZE {
        return Err(IntegrationsError::Cast(
            "FCast packet exceeds 32 KB limit".into(),
        ));
    }
    let mut out = Vec::with_capacity(4 + len);
    out.extend_from_slice(&(len as u32).to_le_bytes());
    out.push(opcode);
    out.extend_from_slice(body_bytes);
    Ok(out)
}

pub struct FcastClient {
    outbound_tx: mpsc::Sender<Vec<u8>>,
    shutdown_tx: watch::Sender<bool>,
}

impl FcastClient {
    pub async fn connect(
        host: &str,
        port: u16,
        app_version: &str,
    ) -> Result<(Self, mpsc::UnboundedReceiver<(u8, String)>)> {
        let stream = TcpStream::connect((host, port)).await?;
        let (mut reader, mut writer) = stream.into_split();
        let (outbound_tx, mut outbound_rx) = mpsc::channel::<Vec<u8>>(32);
        let (inbound_tx, inbound_rx) = mpsc::unbounded_channel::<(u8, String)>();
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_rx.changed() => break,
                    Some(pkt) = outbound_rx.recv() => {
                        if writer.write_all(&pkt).await.is_err() {
                            break;
                        }
                        let _ = writer.flush().await;
                    }
                    pkt_res = async {
                        let mut hdr = [0u8; 4];
                        reader.read_exact(&mut hdr).await?;
                        let len = u32::from_le_bytes(hdr) as usize;
                        if len == 0 || len > fcast::MAX_PACKET_SIZE {
                            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "Invalid FCast length"));
                        }
                        let mut op = [0u8; 1];
                        reader.read_exact(&mut op).await?;
                        let mut body = vec![0u8; len - 1];
                        reader.read_exact(&mut body).await?;
                        Ok::<(u8, String), std::io::Error>((op[0], String::from_utf8_lossy(&body).into_owned()))
                    } => {
                        match pkt_res {
                            Ok(pkt) => { let _ = inbound_tx.send(pkt); }
                            Err(_) => break,
                        }
                    }
                }
            }
        });

        let client = Self {
            outbound_tx,
            shutdown_tx,
        };
        client
            .send(fcast::OPCODE_VERSION, Some(r#"{"version":3}"#))
            .await?;
        let init = json!({
            "displayName": "Metrolist",
            "appName": "Metrolist",
            "appVersion": app_version,
        });
        client
            .send(fcast::OPCODE_INITIAL, Some(&init.to_string()))
            .await?;
        client
            .send(
                fcast::OPCODE_SUBSCRIBE_EVENT,
                Some(r#"{"event":{"type":1}}"#),
            )
            .await?;
        Ok((client, inbound_rx))
    }

    pub async fn send(&self, opcode: u8, body: Option<&str>) -> Result<()> {
        let pkt = encode_fcast_packet(opcode, body)?;
        self.outbound_tx
            .send(pkt)
            .await
            .map_err(|_| IntegrationsError::Cast("FCast socket closed".into()))
    }

    pub async fn load(&self, media_url: &str, media: &CastMedia, position_ms: i64) -> Result<()> {
        let mime = media
            .mime_type
            .split(';')
            .next()
            .unwrap_or("audio/mp4")
            .trim();
        let body = json!({
            "container": mime,
            "url": media_url,
            "time": (position_ms as f64) / 1000.0,
            "metadata": {
                "title": media.title,
                "artist": media.artist,
                "thumbnailUrl": media.artwork_url,
            }
        });
        self.send(fcast::OPCODE_PLAY, Some(&body.to_string())).await
    }

    pub async fn pause(&self) -> Result<()> {
        self.send(fcast::OPCODE_PAUSE, None).await
    }

    pub async fn resume(&self) -> Result<()> {
        self.send(fcast::OPCODE_RESUME, None).await
    }

    pub async fn stop(&self) -> Result<()> {
        self.send(fcast::OPCODE_STOP, None).await
    }

    pub async fn seek(&self, position_ms: i64) -> Result<()> {
        let body = json!({ "time": (position_ms as f64) / 1000.0 });
        self.send(fcast::OPCODE_SEEK, Some(&body.to_string())).await
    }

    pub async fn set_volume(&self, volume: f32) -> Result<()> {
        let body = json!({ "volume": volume.clamp(0.0, 1.0) });
        self.send(fcast::OPCODE_SET_VOLUME, Some(&body.to_string()))
            .await
    }

    pub fn close(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

/// Validates and parses DLNA / UPnP XML documents safely (rejecting DOCTYPE / ENTITY / XInclude).
pub fn parse_safe_dlna_xml(xml: &str) -> Result<HashMap<String, Vec<String>>> {
    let lower = xml.to_ascii_lowercase();
    if lower.contains("<!doctype")
        || lower.contains("<!entity")
        || lower.contains(":xinclude")
        || lower.contains("xi:include")
    {
        return Err(IntegrationsError::Xml(
            "DLNA XML rejected DOCTYPE/ENTITY/XInclude declaration".into(),
        ));
    }
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut stack: Vec<String> = Vec::new();
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                stack.push(e.local_name().as_ref().to_string());
            }
            Ok(Event::End(_)) => {
                stack.pop();
            }
            Ok(Event::Text(e)) => {
                if let Some(current) = stack.last() {
                    let val = quick_xml::escape::unescape(&e)
                        .map_err(|err| IntegrationsError::Xml(err.to_string()))?
                        .into_owned();
                    if !val.is_empty() {
                        map.entry(current.clone()).or_default().push(val);
                    }
                }
            }
            Ok(Event::DocType(_)) => {
                return Err(IntegrationsError::Xml("XML DOCTYPE forbidden".into()));
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(IntegrationsError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(map)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DlnaDescriptor {
    pub id: String,
    pub name: String,
    pub av_transport_type: String,
    pub av_transport_url: String,
    pub rendering_control_type: Option<String>,
    pub rendering_control_url: Option<String>,
    pub is_sonos: bool,
}

/// Async DLNA / UPnP SOAP controller supporting AVTransport and RenderingControl.
#[derive(Clone)]
pub struct DlnaClient {
    http: reqwest::Client,
    descriptor: DlnaDescriptor,
}

impl DlnaClient {
    pub async fn connect(http: reqwest::Client, descriptor_location: &str) -> Result<Self> {
        let resp = http.get(descriptor_location).send().await?;
        if !resp.status().is_success() {
            return Err(IntegrationsError::Cast(format!(
                "DLNA descriptor HTTP {}",
                resp.status()
            )));
        }
        let xml = resp.text().await?;
        let parsed = parse_safe_dlna_xml(&xml)?;
        let is_sonos = parsed
            .get("manufacturer")
            .and_then(|v| v.first())
            .is_some_and(|m| m.to_ascii_lowercase().contains("sonos"));
        let name = if is_sonos {
            parsed
                .get("roomName")
                .and_then(|v| v.first())
                .filter(|s| !s.trim().is_empty())
                .cloned()
        } else {
            None
        }
        .or_else(|| parsed.get("friendlyName").and_then(|v| v.first()).cloned())
        .unwrap_or_else(|| "DLNA Renderer".to_string());
        let id = parsed
            .get("UDN")
            .and_then(|v| v.first())
            .cloned()
            .unwrap_or_else(|| descriptor_location.to_string());

        let base = reqwest::Url::parse(descriptor_location)
            .map_err(|e| IntegrationsError::Cast(format!("Invalid DLNA location: {e}")))?;
        let service_types = parsed.get("serviceType").cloned().unwrap_or_default();
        let control_urls = parsed.get("controlURL").cloned().unwrap_or_default();

        let mut av_transport = None;
        let mut rendering_control = None;
        for (st, cu) in service_types.iter().zip(control_urls.iter()) {
            let resolved = base
                .join(cu)
                .map_err(|e| IntegrationsError::Cast(format!("Invalid DLNA control URL: {e}")))?
                .to_string();
            if st.contains(":AVTransport:") && av_transport.is_none() {
                av_transport = Some((st.clone(), resolved));
            } else if st.contains(":RenderingControl:") && rendering_control.is_none() {
                rendering_control = Some((st.clone(), resolved));
            }
        }
        let (av_transport_type, av_transport_url) = av_transport
            .ok_or_else(|| IntegrationsError::Cast("Missing AVTransport service".into()))?;
        let (rendering_control_type, rendering_control_url) = match rendering_control {
            Some((t, u)) => (Some(t), Some(u)),
            None => (None, None),
        };
        Ok(Self {
            http,
            descriptor: DlnaDescriptor {
                id,
                name,
                av_transport_type,
                av_transport_url,
                rendering_control_type,
                rendering_control_url,
                is_sonos,
            },
        })
    }

    pub fn descriptor(&self) -> &DlnaDescriptor {
        &self.descriptor
    }

    async fn soap(
        &self,
        url: &str,
        service_type: &str,
        action: &str,
        inner_xml: &str,
    ) -> Result<HashMap<String, Vec<String>>> {
        let envelope = build_dlna_soap_envelope(service_type, action, inner_xml);
        let resp = self
            .http
            .post(url)
            .header(
                reqwest::header::CONTENT_TYPE,
                r#"text/xml; charset="utf-8""#,
            )
            .header("SOAPACTION", format!(r#""{service_type}#{action}""#))
            .body(envelope)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(IntegrationsError::Cast(format!(
                "DLNA SOAP {action} HTTP {}",
                resp.status()
            )));
        }
        let xml = resp.text().await?;
        parse_safe_dlna_xml(&xml)
    }

    pub async fn load(
        &self,
        media_url: &str,
        media: &CastMedia,
        position_ms: i64,
        autoplay: bool,
    ) -> Result<()> {
        let didl = build_didl_metadata(media_url, media);
        let primary = self
            .soap(
                &self.descriptor.av_transport_url,
                &self.descriptor.av_transport_type,
                "SetAVTransportURI",
                &format!(
                    "<InstanceID>0</InstanceID><CurrentURI>{}</CurrentURI><CurrentURIMetaData>{}</CurrentURIMetaData>",
                    xml_escape(media_url),
                    xml_escape(&didl),
                ),
            )
            .await;
        if primary.is_err() {
            self.soap(
                &self.descriptor.av_transport_url,
                &self.descriptor.av_transport_type,
                "SetAVTransportURI",
                &format!(
                    "<InstanceID>0</InstanceID><CurrentURI>{}</CurrentURI><CurrentURIMetaData></CurrentURIMetaData>",
                    xml_escape(media_url),
                ),
            )
            .await?;
        }
        if position_ms > 0 {
            self.seek(position_ms).await?;
        }
        if autoplay {
            self.play().await?;
        }
        Ok(())
    }

    pub async fn play(&self) -> Result<()> {
        self.soap(
            &self.descriptor.av_transport_url,
            &self.descriptor.av_transport_type,
            "Play",
            "<InstanceID>0</InstanceID><Speed>1</Speed>",
        )
        .await?;
        Ok(())
    }

    pub async fn pause(&self) -> Result<()> {
        self.soap(
            &self.descriptor.av_transport_url,
            &self.descriptor.av_transport_type,
            "Pause",
            "<InstanceID>0</InstanceID>",
        )
        .await?;
        Ok(())
    }

    pub async fn seek(&self, position_ms: i64) -> Result<()> {
        self.soap(
            &self.descriptor.av_transport_url,
            &self.descriptor.av_transport_type,
            "Seek",
            &format!(
                "<InstanceID>0</InstanceID><Unit>REL_TIME</Unit><Target>{}</Target>",
                format_dlna_time(position_ms)
            ),
        )
        .await?;
        Ok(())
    }

    pub async fn stop(&self) -> Result<()> {
        self.soap(
            &self.descriptor.av_transport_url,
            &self.descriptor.av_transport_type,
            "Stop",
            "<InstanceID>0</InstanceID>",
        )
        .await?;
        Ok(())
    }

    pub async fn set_volume(&self, volume: f32) -> Result<()> {
        let Some(url) = self.descriptor.rendering_control_url.as_deref() else {
            return Ok(());
        };
        let Some(svc) = self.descriptor.rendering_control_type.as_deref() else {
            return Ok(());
        };
        let pct = (volume.clamp(0.0, 1.0) * 100.0).round() as u32;
        self.soap(
            url,
            svc,
            "SetVolume",
            &format!("<InstanceID>0</InstanceID><Channel>Master</Channel><DesiredVolume>{pct}</DesiredVolume>"),
        )
        .await?;
        Ok(())
    }
}

pub fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn format_dlna_time(ms: i64) -> String {
    let total_secs = (ms.max(0)) / 1000;
    let h = total_secs / 3600;
    let m = (total_secs / 60) % 60;
    let s = total_secs % 60;
    format!("{h}:{m:02}:{s:02}")
}

pub fn build_dlna_soap_envelope(service_type: &str, action: &str, inner_xml: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body><u:{action} xmlns:u="{service_type}">{inner_xml}</u:{action}></s:Body></s:Envelope>"#
    )
}

pub fn build_didl_metadata(media_url: &str, media: &CastMedia) -> String {
    let mime = media
        .mime_type
        .split(';')
        .next()
        .unwrap_or("audio/mp4")
        .trim();
    let dur_attr = if media.duration_ms > 0 {
        format!(r#" duration="{}""#, format_dlna_time(media.duration_ms))
    } else {
        String::new()
    };
    format!(
        r#"<DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/"><item id="0" parentID="0" restricted="1"><dc:title>{}</dc:title><upnp:class>object.item.audioItem.musicTrack</upnp:class><res protocolInfo="http-get:*:{}:*"{dur_attr}>{}</res></item></DIDL-Lite>"#,
        xml_escape(&media.title),
        xml_escape(mime),
        xml_escape(media_url),
    )
}

/// Discovers LAN Google Cast (`_googlecast._tcp.local.`), FCast (`_fcast._tcp.local.`), and DLNA SSDP devices.
pub async fn discover_cast_devices(scan_duration: Duration) -> Result<Vec<CastDevice>> {
    let mut found: HashMap<String, CastDevice> = HashMap::new();

    if let Ok(mdns) = ServiceDaemon::new() {
        let gcast_rx = mdns.browse("_googlecast._tcp.local.").ok();
        let fcast_rx = mdns.browse("_fcast._tcp.local.").ok();
        let deadline = tokio::time::Instant::now() + scan_duration;
        while tokio::time::Instant::now() < deadline {
            if let Some(rx) = &gcast_rx {
                while let Ok(ev) = rx.try_recv() {
                    if let ServiceEvent::ServiceResolved(info) = ev
                        && let Some(ip) = info.get_addresses_v4().into_iter().next()
                    {
                        let id = info
                            .get_property_val_str("id")
                            .unwrap_or_else(|| info.get_fullname())
                            .to_string();
                        let name = info
                            .get_property_val_str("fn")
                            .unwrap_or_else(|| info.get_fullname())
                            .to_string();
                        found.insert(
                            id.clone(),
                            CastDevice {
                                id,
                                name,
                                protocol: CastProtocol::GoogleCast,
                                host: ip.to_string(),
                                port: info.get_port(),
                                location: None,
                            },
                        );
                    }
                }
            }
            if let Some(rx) = &fcast_rx {
                while let Ok(ev) = rx.try_recv() {
                    if let ServiceEvent::ServiceResolved(info) = ev
                        && let Some(ip) = info.get_addresses_v4().into_iter().next()
                    {
                        let id = info.get_fullname().to_string();
                        found.insert(
                            id.clone(),
                            CastDevice {
                                id,
                                name: info
                                    .get_fullname()
                                    .trim_end_matches("._fcast._tcp.local.")
                                    .to_string(),
                                protocol: CastProtocol::Fcast,
                                host: ip.to_string(),
                                port: info.get_port(),
                                location: None,
                            },
                        );
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        let _ = mdns.shutdown();
    }

    // Also probe SSDP multicast for DLNA MediaRenderers cleanly with short timeout
    if let Ok(dlna_list) = timeout(scan_duration, ssdp_discover_dlna())
        .await
        .unwrap_or(Ok(Vec::new()))
    {
        for dev in dlna_list {
            found.entry(dev.id.clone()).or_insert(dev);
        }
    }

    Ok(found.into_values().collect())
}

async fn ssdp_discover_dlna() -> Result<Vec<CastDevice>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_nonblocking(true)?;
    let query = concat!(
        "M-SEARCH * HTTP/1.1\r\n",
        "HOST: 239.255.255.250:1900\r\n",
        "MAN: \"ssdp:discover\"\r\n",
        "MX: 1\r\n",
        "ST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n",
        "\r\n"
    );
    let _ = socket.send_to(query.as_bytes(), "239.255.255.250:1900");

    let mut out = Vec::new();
    let mut seen_locs = std::collections::HashSet::new();
    let mut buf = [0u8; 4096];
    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        while let Ok((len, peer)) = socket.recv_from(&mut buf) {
            let text = String::from_utf8_lossy(&buf[..len]);
            let mut location = None;
            let mut usn = None;
            for line in text.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("location") {
                        location = Some(v.trim().to_string());
                    } else if k.trim().eq_ignore_ascii_case("usn") {
                        usn = Some(v.trim().to_string());
                    }
                }
            }
            if let Some(loc) = location
                && seen_locs.insert(loc.clone())
            {
                out.push(CastDevice {
                    id: usn.unwrap_or_else(|| loc.clone()),
                    name: format!("DLNA ({})", peer.ip()),
                    protocol: CastProtocol::Dlna,
                    host: peer.ip().to_string(),
                    port: peer.port(),
                    location: Some(loc),
                });
            }
        }
    }
    Ok(out)
}
