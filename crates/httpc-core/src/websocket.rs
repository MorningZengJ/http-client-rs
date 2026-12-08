//! WebSocket and GraphQL-over-WebSocket requests, and GraphQL HTTP
//! normalization.
//!
//! `WEBSOCKET ws://…` connects, sends the `===` message blocks, and
//! exposes incoming frames as a [`TextStream`] for
//! `response.body.onEachMessage()`. `GRAPHQL ws://…` speaks
//! `graphql-transport-ws`; `GRAPHQL http://…` is normalized to a POST
//! with a JSON `{query, variables}` body.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde_json::{Value as JsonValue, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsConnector;
use tokio_socks::tcp::Socks5Stream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Response;
use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};

use crate::error::{HttpcError, Result};
use crate::exec::{
    ExecOptions, ExecResponse, ProxyEndpoint, ProxyScheme, request_proxy_setting, websocket_proxy,
};
use crate::parser::HttpRequest;
use crate::text_stream::{
    StreamContext, StreamDirection, StreamHandle, StreamItem, StreamKind, StreamLimits,
    StreamObserver, StreamTap, TextStream,
};

trait AsyncReadWrite: AsyncRead + AsyncWrite {}
impl<T: AsyncRead + AsyncWrite + ?Sized> AsyncReadWrite for T {}

type BoxedStream = Box<dyn AsyncReadWrite + Send + Unpin>;
type WsSocket = tokio_tungstenite::WebSocketStream<BoxedStream>;

/// One `===` block in a WebSocket body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsBlock {
    pub text: String,
    /// `=== wait-for-server`: hold this block until a server frame arrives.
    pub wait_for_server: bool,
}

/// Parse the WebSocket message blocks. A body without `===` is one
/// message; text before the first separator is the first message (IDEA's
/// syntax), and consecutive `=== wait-for-server` lines each consume one
/// server response.
pub fn parse_blocks(body: Option<&str>) -> Vec<WsBlock> {
    let body = body.unwrap_or("");
    let mut blocks = Vec::new();
    let mut current: Option<WsBlock> = None;
    for line in body.lines() {
        if let Some(rest) = line.trim_start().strip_prefix("===") {
            if let Some(block) = current.take() {
                blocks.push(finish_block(block));
            }
            current = Some(WsBlock {
                text: String::new(),
                wait_for_server: rest.trim().eq_ignore_ascii_case("wait-for-server"),
            });
        } else {
            let block = current.get_or_insert_with(|| WsBlock {
                text: String::new(),
                wait_for_server: false,
            });
            if !block.text.is_empty() {
                block.text.push('\n');
            }
            block.text.push_str(line);
        }
    }
    if let Some(block) = current {
        blocks.push(finish_block(block));
    }
    // An empty/blank body produces one empty block; treat it as no
    // messages. Explicit empty `===` blocks are still kept.
    if blocks.len() == 1 && blocks[0].text.is_empty() && !blocks[0].wait_for_server {
        blocks.clear();
    }
    blocks
}

fn finish_block(mut block: WsBlock) -> WsBlock {
    block.text = block.text.trim_end().to_string();
    block
}

pub fn is_websocket_url(url: &str) -> bool {
    url.starts_with("ws://") || url.starts_with("wss://")
}

/// `GRAPHQL http(s)://…` becomes a normal POST with a JSON body.
pub fn normalize_graphql_http(mut request: HttpRequest) -> Result<HttpRequest> {
    let payload = graphql_payload(request.body.as_deref())?;
    request.method = "POST".to_string();
    request.body = Some(payload.to_string());
    if !request
        .headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        request
            .headers
            .push(("Content-Type".to_string(), "application/json".to_string()));
    }
    Ok(request)
}

fn graphql_payload(body: Option<&str>) -> Result<JsonValue> {
    let body = body.unwrap_or("").trim();
    if body.is_empty() {
        return Err(HttpcError::GraphQl(
            "request body must contain a GraphQL query".to_string(),
        ));
    }
    if let Ok(JsonValue::Object(object)) = serde_json::from_str::<JsonValue>(body)
        && object.contains_key("query")
    {
        return Ok(JsonValue::Object(object));
    }
    if let Some((query, variables)) = split_graphql_variables(body) {
        return Ok(json!({ "query": query, "variables": variables }));
    }
    Ok(json!({ "query": body }))
}

/// IDEA allows a GraphQL operation followed by a JSON variables
/// dictionary. Return `(query, variables)` when the body ends with a
/// top-level JSON object.
fn split_graphql_variables(body: &str) -> Option<(String, JsonValue)> {
    let trimmed = body.trim_end();
    if !trimmed.ends_with('}') {
        return None;
    }
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut start = None;
    let mut last_group = None;
    for (index, ch) in body.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => {
                if depth == 0 {
                    start = Some(index);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
                if depth == 0
                    && let Some(group_start) = start.take()
                {
                    last_group = Some((group_start, index + ch.len_utf8()));
                }
            }
            _ => {}
        }
    }
    let (group_start, group_end) = last_group?;
    if group_end != trimmed.len() {
        return None;
    }
    let variables: JsonValue = serde_json::from_str(&body[group_start..group_end]).ok()?;
    if !variables.is_object() || variables.get("query").is_some() {
        return None;
    }
    let query = body[..group_start].trim();
    if query.is_empty() {
        return None;
    }
    Some((query.to_string(), variables))
}

pub async fn execute_websocket(
    request: &HttpRequest,
    options: &ExecOptions,
    limits: StreamLimits,
    observer: Option<Arc<dyn StreamObserver>>,
) -> Result<(ExecResponse, StreamHandle)> {
    let (socket, response, started) = connect(request, None, options).await?;
    let (write, read) = socket.split();
    let (out_tx, out_rx) = mpsc::unbounded_channel();
    let (send_tx, send_rx) = mpsc::channel(64);
    let cancel = Arc::new(AtomicBool::new(false));
    let task_cancel = Arc::clone(&cancel);
    let info = StreamContext {
        kind: StreamKind::WebSocket,
        name: request.name.clone(),
        method: request.method.clone(),
        url: request.url.clone(),
    }
    .into_info();
    let tap = observer.map(|observer| StreamTap::new(info.clone(), observer));
    let task_tap = tap.clone();
    let blocks = parse_blocks(request.body.as_deref());
    let task = tokio::spawn(run_websocket(
        write,
        read,
        blocks,
        LiveConnection {
            out: out_tx,
            sends: send_rx,
            cancel: task_cancel,
            limits,
            tap: task_tap,
        },
    ));
    let stream = TextStream::from_parts(
        out_rx,
        Some(send_tx),
        task.abort_handle(),
        cancel,
        info,
        tap,
    );
    Ok((synthetic_response(request, response, started), stream))
}

pub async fn execute_graphql_ws(
    request: &HttpRequest,
    options: &ExecOptions,
    limits: StreamLimits,
    observer: Option<Arc<dyn StreamObserver>>,
) -> Result<(ExecResponse, StreamHandle)> {
    let payload = graphql_payload(request.body.as_deref())?;
    let (socket, response, started) =
        connect(request, Some("graphql-transport-ws"), options).await?;
    let (write, read) = socket.split();
    let (out_tx, out_rx) = mpsc::unbounded_channel();
    let (send_tx, send_rx) = mpsc::channel(64);
    let cancel = Arc::new(AtomicBool::new(false));
    let task_cancel = Arc::clone(&cancel);
    let info = StreamContext {
        kind: StreamKind::GraphQl,
        name: request.name.clone(),
        method: request.method.clone(),
        url: request.url.clone(),
    }
    .into_info();
    let tap = observer.map(|observer| StreamTap::new(info.clone(), observer));
    let task_tap = tap.clone();
    let task = tokio::spawn(run_graphql_ws(
        write,
        read,
        payload,
        LiveConnection {
            out: out_tx,
            sends: send_rx,
            cancel: task_cancel,
            limits,
            tap: task_tap,
        },
    ));
    let stream = TextStream::from_parts(
        out_rx,
        Some(send_tx),
        task.abort_handle(),
        cancel,
        info,
        tap,
    );
    Ok((synthetic_response(request, response, started), stream))
}

async fn connect(
    request: &HttpRequest,
    subprotocol: Option<&str>,
    options: &ExecOptions,
) -> Result<(WsSocket, Response, Instant)> {
    if !is_websocket_url(&request.url) {
        return Err(HttpcError::WebSocket(
            "WEBSOCKET and GraphQL subscriptions require a ws:// or wss:// URL".to_string(),
        ));
    }
    let mut ws_request = request
        .url
        .as_str()
        .into_client_request()
        .map_err(|err| HttpcError::WebSocket(err.to_string()))?;
    for (name, value) in &request.headers {
        // The WebSocket handshake sets these itself; forwarding a
        // duplicate (for example `Connection` or `Upgrade`) is invalid.
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "host"
                | "connection"
                | "upgrade"
                | "sec-websocket-key"
                | "sec-websocket-version"
                | "sec-websocket-accept"
                | "sec-websocket-protocol"
                | "sec-websocket-extensions"
        ) {
            continue;
        }
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| HttpcError::InvalidHeaderName(name.clone()))?;
        let header_value = HeaderValue::from_str(value)
            .map_err(|err| HttpcError::InvalidHeaderValue(name.clone(), err.to_string()))?;
        ws_request.headers_mut().append(header_name, header_value);
    }
    if let Some(protocol) = subprotocol {
        ws_request.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_str(protocol)
                .map_err(|err| HttpcError::WebSocket(err.to_string()))?,
        );
    }
    let started = Instant::now();
    let target = reqwest::Url::parse(&request.url)
        .map_err(|err| HttpcError::InvalidUrl(request.url.clone(), err.to_string()))?;
    let host = target
        .host_str()
        .ok_or_else(|| HttpcError::WebSocket("WebSocket URL has no host".to_string()))?
        .trim_start_matches('[')
        .trim_end_matches(']');
    let secure = target.scheme() == "wss";
    let port = target
        .port_or_known_default()
        .unwrap_or(if secure { 443 } else { 80 });
    let proxy = websocket_proxy(&request.url, &request_proxy_setting(request, options))
        .map_err(HttpcError::WebSocket)?;
    let stream = open_stream(host, port, secure, proxy, options.insecure).await?;
    let (socket, response) = tokio_tungstenite::client_async(ws_request, stream)
        .await
        .map_err(|err| HttpcError::WebSocket(err.to_string()))?;
    Ok((socket, response, started))
}

/// Connect directly or through an HTTP CONNECT / SOCKS5 tunnel, then
/// wrap the result in TLS for `wss://`. An `https://` proxy adds an outer
/// TLS layer to the proxy before CONNECT; a `wss://` target then adds the
/// usual inner TLS layer on the tunnel (nested TLS).
async fn open_stream(
    host: &str,
    port: u16,
    secure: bool,
    proxy: Option<ProxyEndpoint>,
    insecure: bool,
) -> Result<BoxedStream> {
    let stream: BoxedStream = match proxy {
        None => Box::new(connect_tcp(host, port).await?),
        Some(proxy) => match proxy.scheme {
            ProxyScheme::Http => {
                let tcp: BoxedStream = Box::new(connect_tcp(&proxy.host, proxy.port).await?);
                http_connect(tcp, &proxy, host, port).await?
            }
            ProxyScheme::Https => {
                let tcp: BoxedStream = Box::new(connect_tcp(&proxy.host, proxy.port).await?);
                let tls = tls_wrap(tcp, &proxy.host, insecure).await?;
                http_connect(tls, &proxy, host, port).await?
            }
            ProxyScheme::Socks5 => Box::new(socks5_connect(&proxy, host, port).await?),
        },
    };
    if secure {
        tls_wrap(stream, host, insecure).await
    } else {
        Ok(stream)
    }
}

async fn connect_tcp(host: &str, port: u16) -> Result<TcpStream> {
    let target = format!("{host}:{port}");
    TcpStream::connect(&target)
        .await
        .map_err(|err| HttpcError::WebSocket(format!("connect {target}: {err}")))
}

/// Perform the HTTP CONNECT exchange over an already-connected stream
/// (plain TCP for `http://` proxies, TLS for `https://` proxies).
async fn http_connect(
    mut stream: BoxedStream,
    proxy: &ProxyEndpoint,
    host: &str,
    port: u16,
) -> Result<BoxedStream> {
    let proxy_addr = format!("{}:{}", proxy.host, proxy.port);
    let authority = format!("{host}:{port}");
    let mut request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let (Some(username), Some(password)) = (&proxy.username, &proxy.password) {
        let token = STANDARD.encode(format!("{username}:{password}"));
        request.push_str(&format!("Proxy-Authorization: Basic {token}\r\n"));
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|err| HttpcError::WebSocket(format!("proxy {proxy_addr} CONNECT write: {err}")))?;
    let mut head = Vec::new();
    let mut buffer = [0u8; 1024];
    loop {
        let read = stream.read(&mut buffer).await.map_err(|err| {
            HttpcError::WebSocket(format!("proxy {proxy_addr} CONNECT read: {err}"))
        })?;
        if read == 0 {
            return Err(HttpcError::WebSocket(
                "proxy closed the connection during CONNECT".to_string(),
            ));
        }
        head.extend_from_slice(&buffer[..read]);
        if head.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if head.len() > 16 * 1024 {
            return Err(HttpcError::WebSocket(
                "proxy CONNECT response is too large".to_string(),
            ));
        }
    }
    let text = String::from_utf8_lossy(&head);
    let status = text
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok());
    if status != Some(200) {
        return Err(HttpcError::WebSocket(format!(
            "proxy CONNECT {authority} failed: {}",
            text.lines().next().unwrap_or("")
        )));
    }
    Ok(stream)
}

async fn socks5_connect(
    proxy: &ProxyEndpoint,
    host: &str,
    port: u16,
) -> Result<Socks5Stream<TcpStream>> {
    let proxy_addr = format!("{}:{}", proxy.host, proxy.port);
    let target = format!("{host}:{port}");
    let result = match (&proxy.username, &proxy.password) {
        (Some(username), Some(password)) => {
            Socks5Stream::connect_with_password(
                proxy_addr.as_str(),
                target.as_str(),
                username,
                password,
            )
            .await
        }
        _ => Socks5Stream::connect(proxy_addr.as_str(), target.as_str()).await,
    };
    result.map_err(|err| HttpcError::WebSocket(format!("SOCKS5 proxy {proxy_addr}: {err}")))
}

async fn tls_wrap(stream: BoxedStream, host: &str, insecure: bool) -> Result<BoxedStream> {
    let config = tls_config(insecure).map_err(HttpcError::WebSocket)?;
    let connector = TlsConnector::from(Arc::new(config));
    let server_name = ServerName::try_from(host.to_string())
        .map_err(|err| HttpcError::WebSocket(format!("invalid TLS server name {host:?}: {err}")))?;
    let tls = connector
        .connect(server_name, stream)
        .await
        .map_err(|err| HttpcError::WebSocket(format!("TLS handshake with {host}: {err}")))?;
    Ok(Box::new(tls))
}

fn tls_config(insecure: bool) -> std::result::Result<rustls::ClientConfig, String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|err| format!("TLS config: {err}"))?;
    let mut config = if insecure {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerify { provider }))
            .with_no_client_auth()
    } else {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        builder.with_root_certificates(roots).with_no_client_auth()
    };
    // WebSocket (and CONNECT to an HTTPS proxy) speaks HTTP/1.1; do not
    // let the server negotiate h2, which tungstenite's handshake cannot
    // carry.
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// `trust_all_certs` / `--insecure` for WebSocket: accept any server
/// certificate. This is an explicit user opt-in, same as the HTTP path.
#[derive(Debug)]
struct NoVerify {
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn synthetic_response(request: &HttpRequest, response: Response, started: Instant) -> ExecResponse {
    let status = response.status();
    ExecResponse {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").to_string(),
        url: request.url.clone(),
        headers: response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_string(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect(),
        body: Vec::new(),
        elapsed: started.elapsed(),
    }
}

/// Producer-side state shared by the WebSocket and GraphQL tasks.
struct LiveConnection {
    out: mpsc::UnboundedSender<StreamItem>,
    sends: mpsc::Receiver<String>,
    cancel: Arc<AtomicBool>,
    limits: StreamLimits,
    tap: Option<StreamTap>,
}

async fn run_websocket(
    mut write: SplitSink<WsSocket, Message>,
    mut read: SplitStream<WsSocket>,
    blocks: Vec<WsBlock>,
    mut live: LiveConnection,
) {
    let mut blocks: VecDeque<WsBlock> = blocks.into();
    let mut count = 0usize;
    let mut bytes = 0usize;
    loop {
        if live.cancel.load(Ordering::SeqCst) {
            break;
        }
        if let Some(front) = blocks.front()
            && !front.wait_for_server
        {
            let block = blocks.pop_front().expect("front exists");
            if !block.text.is_empty()
                && !send_text(&mut write, &block.text, live.tap.as_ref()).await
            {
                break;
            }
            continue;
        }
        tokio::select! {
            message = read.next() => {
                match message {
                    Some(Ok(Message::Text(text))) => {
                        let text = text.as_str().to_string();
                        if !accept_incoming(&mut count, &mut bytes, &live.limits, text.len(), &live.out, live.tap.as_ref()) {
                            break;
                        }
                        if let Some(tap) = &live.tap {
                            tap.message(StreamDirection::Incoming, &text);
                        }
                        deliver(&live.out, StreamItem::Value(text));
                        send_waiting_block(&mut write, &mut blocks, live.tap.as_ref()).await;
                    }
                    Some(Ok(Message::Binary(payload))) => {
                        let text = String::from_utf8_lossy(&payload).into_owned();
                        if !accept_incoming(&mut count, &mut bytes, &live.limits, payload.len(), &live.out, live.tap.as_ref()) {
                            break;
                        }
                        if let Some(tap) = &live.tap {
                            tap.message(StreamDirection::Incoming, &text);
                        }
                        deliver(&live.out, StreamItem::Value(text));
                        send_waiting_block(&mut write, &mut blocks, live.tap.as_ref()).await;
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = write.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Close(_))) => {
                        deliver(&live.out, StreamItem::Done);
                        break;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(error)) => {
                        fail_stream(&live.out, live.tap.as_ref(), &error.to_string());
                        break;
                    }
                    None => {
                        deliver(&live.out, StreamItem::Done);
                        break;
                    }
                }
            }
            Some(text) = live.sends.recv() => {
                if !send_text(&mut write, &text, live.tap.as_ref()).await {
                    break;
                }
            }
        }
    }
}

/// Write one outgoing text frame and mirror it to the live panel only
/// after the write succeeded.
async fn send_text(
    write: &mut SplitSink<WsSocket, Message>,
    text: &str,
    tap: Option<&StreamTap>,
) -> bool {
    if write.send(Message::text(text)).await.is_err() {
        return false;
    }
    if let Some(tap) = tap {
        tap.message(StreamDirection::Outgoing, text);
    }
    true
}

async fn send_waiting_block(
    write: &mut SplitSink<WsSocket, Message>,
    blocks: &mut VecDeque<WsBlock>,
    tap: Option<&StreamTap>,
) {
    if blocks.front().is_some_and(|block| block.wait_for_server) {
        let block = blocks.pop_front().expect("front exists");
        if !block.text.is_empty() {
            let _ = send_text(write, &block.text, tap).await;
        }
    }
}

/// Enforce the incoming message/byte limits before publishing a frame.
fn accept_incoming(
    count: &mut usize,
    bytes: &mut usize,
    limits: &StreamLimits,
    size: usize,
    out: &mpsc::UnboundedSender<StreamItem>,
    tap: Option<&StreamTap>,
) -> bool {
    *count += 1;
    *bytes += size;
    if *count > limits.max_messages {
        fail_stream(out, tap, "text stream message limit exceeded");
        return false;
    }
    if *bytes > limits.max_bytes {
        fail_stream(out, tap, "text stream byte limit exceeded");
        return false;
    }
    true
}

fn fail_stream(out: &mpsc::UnboundedSender<StreamItem>, tap: Option<&StreamTap>, message: &str) {
    if let Some(tap) = tap {
        tap.error(message);
    }
    let _ = out.send(StreamItem::Error(message.to_string()));
}

async fn run_graphql_ws(
    mut write: SplitSink<WsSocket, Message>,
    mut read: SplitStream<WsSocket>,
    payload: JsonValue,
    mut live: LiveConnection,
) {
    let init = json!({ "type": "connection_init", "payload": {} }).to_string();
    if !send_text(&mut write, &init, live.tap.as_ref()).await {
        fail_stream(&live.out, live.tap.as_ref(), "GraphQL handshake failed");
        return;
    }
    let subscribe = json!({
        "id": "1",
        "type": "subscribe",
        "payload": payload,
    })
    .to_string();
    let mut subscribed = false;
    let mut count = 0usize;
    let mut bytes = 0usize;
    loop {
        if live.cancel.load(Ordering::SeqCst) {
            break;
        }
        tokio::select! {
            message = read.next() => {
                match message {
                    Some(Ok(Message::Text(text))) => {
                        let text = text.as_str().to_string();
                        if !accept_incoming(&mut count, &mut bytes, &live.limits, text.len(), &live.out, live.tap.as_ref()) {
                            break;
                        }
                        if let Some(tap) = &live.tap {
                            tap.message(StreamDirection::Incoming, &text);
                        }
                        let Ok(value) = serde_json::from_str::<JsonValue>(&text) else {
                            continue;
                        };
                        match value.get("type").and_then(JsonValue::as_str).unwrap_or("") {
                            "connection_ack" => {
                                if !subscribed {
                                    subscribed = true;
                                    if !send_text(&mut write, &subscribe, live.tap.as_ref()).await {
                                        break;
                                    }
                                }
                            }
                            "next" => {
                                if let Some(payload) = value.get("payload") {
                                    deliver(&live.out, StreamItem::Value(payload.to_string()));
                                }
                            }
                            "error" => {
                                let message = value
                                    .get("payload")
                                    .map(|payload| payload.to_string())
                                    .unwrap_or_else(|| "GraphQL subscription error".to_string());
                                fail_stream(&live.out, live.tap.as_ref(), &message);
                                break;
                            }
                            "complete" => {
                                deliver(&live.out, StreamItem::Done);
                                break;
                            }
                            "ping" => {
                                let pong = json!({ "type": "pong" }).to_string();
                                let _ = send_text(&mut write, &pong, live.tap.as_ref()).await;
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Message::Binary(payload))) => {
                        let text = String::from_utf8_lossy(&payload).into_owned();
                        if !accept_incoming(&mut count, &mut bytes, &live.limits, payload.len(), &live.out, live.tap.as_ref()) {
                            break;
                        }
                        if let Some(tap) = &live.tap {
                            tap.message(StreamDirection::Incoming, &text);
                        }
                        deliver(&live.out, StreamItem::Value(text));
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = write.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Close(_))) => {
                        deliver(&live.out, StreamItem::Done);
                        break;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(error)) => {
                        fail_stream(&live.out, live.tap.as_ref(), &error.to_string());
                        break;
                    }
                    None => {
                        deliver(&live.out, StreamItem::Done);
                        break;
                    }
                }
            }
            Some(text) = live.sends.recv() => {
                if !send_text(&mut write, &text, live.tap.as_ref()).await {
                    break;
                }
            }
        }
    }
}

fn deliver(out: &mpsc::UnboundedSender<StreamItem>, item: StreamItem) {
    let _ = out.send(item);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_include_text_before_the_first_separator() {
        let blocks = parse_blocks(Some("hello\n=== wait-for-server\nsecond"));
        assert_eq!(
            blocks,
            vec![
                WsBlock {
                    text: "hello".to_string(),
                    wait_for_server: false,
                },
                WsBlock {
                    text: "second".to_string(),
                    wait_for_server: true,
                },
            ]
        );
    }

    #[test]
    fn repeated_wait_for_server_blocks_consume_multiple_messages() {
        let blocks = parse_blocks(Some(
            "hello\n=== wait-for-server\n=== wait-for-server\nthird",
        ));
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].text, "hello");
        assert!(!blocks[0].wait_for_server);
        assert!(blocks[1].wait_for_server);
        assert_eq!(blocks[1].text, "");
        assert!(blocks[2].wait_for_server);
        assert_eq!(blocks[2].text, "third");
    }

    #[test]
    fn a_body_without_separators_is_one_message() {
        let blocks = parse_blocks(Some("single message"));
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].text, "single message");
        assert!(!blocks[0].wait_for_server);
        assert!(parse_blocks(Some("   ")).is_empty());
        assert!(parse_blocks(None).is_empty());
    }

    #[test]
    fn graphql_variables_block_is_split_from_the_query() {
        let payload = graphql_payload(Some(
            "query { ok }\n{\n  \"name\": \"France\",\n  \"capital\": \"Paris\"\n}",
        ))
        .expect("payload");
        assert_eq!(payload["query"], "query { ok }");
        assert_eq!(payload["variables"]["name"], "France");
        assert_eq!(payload["variables"]["capital"], "Paris");
    }

    #[test]
    fn graphql_query_with_braces_in_strings_is_not_mistaken_for_variables() {
        let payload = graphql_payload(Some("query { field(arg: \"{x}\") }\n{\n  \"x\": 1\n}"))
            .expect("payload");
        assert_eq!(payload["query"], "query { field(arg: \"{x}\") }");
        assert_eq!(payload["variables"]["x"], 1);
        let payload = graphql_payload(Some("query { field(arg: \"{x}\") }")).expect("payload");
        assert_eq!(payload["query"], "query { field(arg: \"{x}\") }");
        assert!(payload.get("variables").is_none());
    }

    #[test]
    fn graphql_json_body_is_kept_verbatim() {
        let payload = graphql_payload(Some("{\"query\":\"{ ok }\",\"variables\":{\"x\":1}}"))
            .expect("payload");
        assert_eq!(payload["query"], "{ ok }");
        assert_eq!(payload["variables"]["x"], 1);
    }

    #[test]
    fn graphql_empty_body_is_rejected() {
        assert!(graphql_payload(Some("")).is_err());
        assert!(graphql_payload(None).is_err());
    }
}

#[cfg(test)]
mod url_and_graphql_tests {
    use super::*;
    use crate::parser::HttpRequest;

    fn request(method: &str, body: Option<&str>, headers: Vec<(String, String)>) -> HttpRequest {
        HttpRequest {
            name: None,
            method: method.to_string(),
            url: "https://api.test/graphql".to_string(),
            headers,
            body: body.map(str::to_string),
            line: 1,
            flags: Default::default(),
            save_targets: Vec::new(),
            extract: Vec::new(),
            version: None,
            timeout: None,
            connection_timeout: None,
            proxy: None,
            pre_scripts: Vec::new(),
            response_scripts: Vec::new(),
        }
    }

    #[test]
    fn websocket_url_detection_is_prefix_based() {
        assert!(is_websocket_url("ws://host/path"));
        assert!(is_websocket_url("wss://host/path"));
        assert!(!is_websocket_url("http://host/path"));
        assert!(!is_websocket_url("https://host/path"));
    }

    #[test]
    fn graphql_http_becomes_a_json_post_and_keeps_an_existing_content_type() {
        let normalized =
            normalize_graphql_http(request("GRAPHQL", Some("query { me }"), Vec::new()))
                .expect("normalize");
        assert_eq!(normalized.method, "POST");
        assert_eq!(
            normalized.body.as_deref(),
            Some(r#"{"query":"query { me }"}"#)
        );
        assert!(
            normalized
                .headers
                .iter()
                .any(|(name, value)| name == "Content-Type" && value == "application/json")
        );

        let custom = normalize_graphql_http(request(
            "GRAPHQL",
            Some("query { me }"),
            vec![("content-type".into(), "application/graphql".into())],
        ))
        .expect("normalize");
        assert_eq!(custom.headers.len(), 1);
        assert_eq!(custom.headers[0].1, "application/graphql");
    }

    #[test]
    fn graphql_http_rejects_an_empty_body() {
        let error = normalize_graphql_http(request("GRAPHQL", None, Vec::new())).unwrap_err();
        assert!(matches!(error, HttpcError::GraphQl(_)), "{error}");
    }
}
