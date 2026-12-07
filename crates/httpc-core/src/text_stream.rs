//! Text streams for handler scripts and the GUI live-stream panel:
//! SSE/NDJSON lines and WebSocket messages.
//!
//! A stream is a bounded-in-practice item channel consumed one item at a
//! time by `response.body.onEachLine()` / `onEachMessage()`. Closing a
//! stream aborts its reader task, so `unsubscribe()` really stops reading
//! instead of only hiding items.
//!
//! An optional [`StreamObserver`] receives a copy of every produced item
//! (plus open/close transitions), independently of script consumption.
//! The desktop GUI uses it to show live WebSocket/SSE messages while a
//! request is still running — and after it, because an observed stream is
//! handed to the host instead of being closed with the response handler.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::StreamExt;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

/// One item delivered to a script.
#[derive(Debug, Clone)]
pub enum StreamItem {
    /// One line (SSE/NDJSON) or one WebSocket/GraphQL message.
    Value(String),
    /// The stream failed; the JS loop throws after delivering it.
    Error(String),
    /// Normal end of stream.
    Done,
}

/// Wire kind of a live stream, mirrored in the GUI panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum StreamKind {
    #[serde(rename = "sse")]
    Sse,
    #[serde(rename = "ndjson")]
    Ndjson,
    #[serde(rename = "websocket")]
    WebSocket,
    #[serde(rename = "graphql")]
    GraphQl,
}

/// Which way a stream item travelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamDirection {
    Incoming,
    Outgoing,
}

/// Identity and request attribution of one live stream.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct StreamInfo {
    pub id: u64,
    pub kind: StreamKind,
    pub name: Option<String>,
    pub method: String,
    pub url: String,
}

/// One observed stream transition. `Opened` is emitted separately (with
/// the [`StreamInfo`]) because it precedes any message.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum StreamEvent {
    Message {
        id: u64,
        direction: StreamDirection,
        text: String,
        /// Epoch milliseconds; the GUI renders local time.
        at: u64,
    },
    Error {
        id: u64,
        message: String,
        at: u64,
    },
    Closed {
        id: u64,
        at: u64,
    },
}

/// Host-side recipient of live stream events. Implementations must be
/// cheap and non-blocking: they run on the producer task.
pub trait StreamObserver: Send + Sync {
    /// The stream exists. Called exactly once, before any message event.
    fn opened(&self, info: &StreamInfo);
    /// Hand the live handle to the observer so it can send/close. The
    /// observer keeps the stream alive past the request when it stores
    /// this handle.
    fn attach(&self, handle: StreamHandle);
    fn event(&self, event: StreamEvent);
}

/// Cloneable, `Debug`-friendly reference stored in
/// [`RunOptions::stream_observer`](crate::RunOptions::stream_observer).
#[derive(Clone)]
pub struct StreamObserverHandle(Arc<dyn StreamObserver>);

impl StreamObserverHandle {
    pub fn new(observer: impl StreamObserver + 'static) -> Self {
        Self(Arc::new(observer))
    }

    pub(crate) fn shared(&self) -> Arc<dyn StreamObserver> {
        Arc::clone(&self.0)
    }
}

impl std::fmt::Debug for StreamObserverHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StreamObserverHandle")
    }
}

/// Request-side description used to build a [`StreamInfo`].
#[derive(Debug, Clone)]
pub struct StreamContext {
    pub kind: StreamKind,
    pub name: Option<String>,
    pub method: String,
    pub url: String,
}

impl StreamContext {
    pub(crate) fn into_info(self) -> StreamInfo {
        StreamInfo {
            id: next_stream_id(),
            kind: self.kind,
            name: self.name,
            method: self.method,
            url: self.url,
        }
    }
}

/// Per-stream limits. The run's script deadline is the outer bound for
/// scripts; these keep one stream from exhausting memory or looping
/// forever, including streams the GUI observes after the run ended.
#[derive(Debug, Clone)]
pub struct StreamLimits {
    pub max_duration: Duration,
    pub max_messages: usize,
    /// Total bytes accepted from the wire (incoming only).
    pub max_bytes: usize,
}

impl Default for StreamLimits {
    fn default() -> Self {
        Self {
            max_duration: Duration::from_secs(30),
            max_messages: 10_000,
            max_bytes: 64 * 1024 * 1024,
        }
    }
}

static NEXT_STREAM_ID: AtomicU64 = AtomicU64::new(1);

fn next_stream_id() -> u64 {
    NEXT_STREAM_ID.fetch_add(1, Ordering::Relaxed)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Producer-side event emitter. It also owns the "opened exactly once"
/// flag so an early first message still produces `Opened` before it.
#[derive(Clone)]
pub(crate) struct StreamTap {
    info: StreamInfo,
    observer: Arc<dyn StreamObserver>,
    opened: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
}

impl StreamTap {
    pub(crate) fn new(info: StreamInfo, observer: Arc<dyn StreamObserver>) -> Self {
        Self {
            info,
            observer,
            opened: Arc::new(AtomicBool::new(false)),
            closed: Arc::new(AtomicBool::new(false)),
        }
    }

    fn announce(&self) {
        if !self.opened.swap(true, Ordering::SeqCst) {
            self.observer.opened(&self.info);
        }
    }

    pub(crate) fn message(&self, direction: StreamDirection, text: impl Into<String>) {
        self.announce();
        self.observer.event(StreamEvent::Message {
            id: self.info.id,
            direction,
            text: text.into(),
            at: now_ms(),
        });
    }

    pub(crate) fn error(&self, message: impl Into<String>) {
        self.announce();
        self.observer.event(StreamEvent::Error {
            id: self.info.id,
            message: message.into(),
            at: now_ms(),
        });
    }

    pub(crate) fn closed(&self) {
        self.announce();
        if !self.closed.swap(true, Ordering::SeqCst) {
            self.observer.event(StreamEvent::Closed {
                id: self.info.id,
                at: now_ms(),
            });
        }
    }

    fn attach(&self, handle: &StreamHandle) {
        self.announce();
        self.observer.attach(handle.clone());
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
}

/// A live stream held by [`StreamRegistry`] and (optionally) the host.
pub struct TextStream {
    info: StreamInfo,
    rx: tokio::sync::Mutex<mpsc::UnboundedReceiver<StreamItem>>,
    cancel: Arc<AtomicBool>,
    abort: AbortHandle,
    /// Present for writable streams (WebSocket / GraphQL).
    sender: Option<mpsc::Sender<String>>,
    tap: Option<StreamTap>,
    closed: Arc<AtomicBool>,
}

impl TextStream {
    /// Build a line-oriented stream from an HTTP byte stream. The reader
    /// task starts immediately; observed lines reach the observer even
    /// when no script reads the channel.
    pub fn spawn_lines<S>(
        stream: S,
        limits: StreamLimits,
        context: StreamContext,
        observer: Option<Arc<dyn StreamObserver>>,
    ) -> StreamHandle
    where
        S: futures_util::Stream<Item = Result<Vec<u8>, String>> + Send + 'static,
    {
        let info = context.into_info();
        let tap = observer.map(|observer| StreamTap::new(info.clone(), observer));
        let (tx, rx) = mpsc::unbounded_channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let task_cancel = Arc::clone(&cancel);
        let task_tap = tap.clone();
        let task = tokio::spawn(async move {
            run_line_stream(stream, limits, tx, task_tap.clone(), task_cancel).await;
            if let Some(tap) = task_tap {
                tap.closed();
            }
        });
        let handle = StreamHandle(Arc::new(Self {
            info,
            rx: tokio::sync::Mutex::new(rx),
            cancel,
            abort: task.abort_handle(),
            sender: None,
            tap,
            closed: Arc::new(AtomicBool::new(false)),
        }));
        if let Some(tap) = &handle.0.tap {
            tap.attach(&handle);
        }
        handle
    }

    /// Wrap a channel produced by a WebSocket/GraphQL task. The caller
    /// builds the info/tap first so the producer task can emit events
    /// from its very first frame.
    pub(crate) fn from_parts(
        rx: mpsc::UnboundedReceiver<StreamItem>,
        sender: Option<mpsc::Sender<String>>,
        abort: AbortHandle,
        cancel: Arc<AtomicBool>,
        info: StreamInfo,
        tap: Option<StreamTap>,
    ) -> StreamHandle {
        let handle = StreamHandle(Arc::new(Self {
            info,
            rx: tokio::sync::Mutex::new(rx),
            cancel,
            abort,
            sender,
            tap,
            closed: Arc::new(AtomicBool::new(false)),
        }));
        if let Some(tap) = &handle.0.tap {
            tap.attach(&handle);
        }
        handle
    }

    async fn next(&self) -> StreamItem {
        let mut rx = self.rx.lock().await;
        match rx.recv().await {
            Some(item) => item,
            None => StreamItem::Done,
        }
    }

    async fn send(&self, text: String) -> Result<(), String> {
        let Some(sender) = &self.sender else {
            return Err("this stream is not writable".to_string());
        };
        sender
            .send(text)
            .await
            .map_err(|_| "the stream is closed".to_string())
    }

    fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.cancel.store(true, Ordering::SeqCst);
        self.abort.abort();
        if let Some(tap) = &self.tap {
            tap.closed();
        }
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst) || self.tap.as_ref().is_some_and(StreamTap::is_closed)
    }
}

impl Drop for TextStream {
    fn drop(&mut self) {
        self.close();
    }
}

/// A shared, cloneable handle to a live stream. Cloning keeps the
/// underlying reader task alive; [`StreamHandle::close`] stops it for
/// every holder.
#[derive(Clone)]
pub struct StreamHandle(Arc<TextStream>);

impl StreamHandle {
    pub fn info(&self) -> &StreamInfo {
        &self.0.info
    }

    pub(crate) async fn next(&self) -> StreamItem {
        self.0.next().await
    }

    pub async fn send(&self, text: String) -> Result<(), String> {
        self.0.send(text).await
    }

    pub fn close(&self) {
        self.0.close();
    }

    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }
}

/// Read the HTTP byte stream into lines, emitting observer events before
/// handing each line to the script channel. The channel is unbounded so a
/// slow (or absent) script consumer cannot stall the live panel; the
/// message/byte limits bound the buffered backlog instead.
async fn run_line_stream<S>(
    stream: S,
    limits: StreamLimits,
    tx: mpsc::UnboundedSender<StreamItem>,
    tap: Option<StreamTap>,
    cancel: Arc<AtomicBool>,
) where
    S: futures_util::Stream<Item = Result<Vec<u8>, String>> + Send + 'static,
{
    let mut stream = Box::pin(stream);
    let deadline = tokio::time::Instant::now() + limits.max_duration;
    let mut buffer = Vec::new();
    let mut count = 0usize;
    let mut bytes = 0usize;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        let next = tokio::time::timeout_at(deadline, stream.next()).await;
        match next {
            Err(_) => {
                fail(
                    &tx,
                    tap.as_ref(),
                    "text stream timed out while waiting for data",
                );
                return;
            }
            Ok(None) => {
                if !buffer.is_empty() {
                    let text = decode_line(&buffer);
                    if !accept_line(
                        &mut count,
                        &mut bytes,
                        &limits,
                        text.len(),
                        &tx,
                        tap.as_ref(),
                    ) {
                        return;
                    }
                    if !text.is_empty()
                        && let Some(tap) = &tap
                    {
                        tap.message(StreamDirection::Incoming, &text);
                    }
                    if tx.send(StreamItem::Value(text)).is_err() {
                        return;
                    }
                }
                let _ = tx.send(StreamItem::Done);
                return;
            }
            Ok(Some(Err(error))) => {
                fail(&tx, tap.as_ref(), &error);
                return;
            }
            Ok(Some(Ok(chunk))) => {
                buffer.extend_from_slice(&chunk);
                while let Some(position) = buffer.iter().position(|byte| *byte == b'\n') {
                    let line: Vec<u8> = buffer.drain(..=position).collect();
                    let text = decode_line(&line);
                    if !accept_line(
                        &mut count,
                        &mut bytes,
                        &limits,
                        text.len(),
                        &tx,
                        tap.as_ref(),
                    ) {
                        return;
                    }
                    if !text.is_empty()
                        && let Some(tap) = &tap
                    {
                        tap.message(StreamDirection::Incoming, &text);
                    }
                    if tx.send(StreamItem::Value(text)).is_err() {
                        return;
                    }
                }
            }
        }
    }
}

/// Enforce the message and byte limits before a line is published.
fn accept_line(
    count: &mut usize,
    bytes: &mut usize,
    limits: &StreamLimits,
    size: usize,
    tx: &mpsc::UnboundedSender<StreamItem>,
    tap: Option<&StreamTap>,
) -> bool {
    *count += 1;
    *bytes += size;
    if *count > limits.max_messages {
        fail(tx, tap, "text stream message limit exceeded");
        return false;
    }
    if *bytes > limits.max_bytes {
        fail(tx, tap, "text stream byte limit exceeded");
        return false;
    }
    true
}

fn fail(tx: &mpsc::UnboundedSender<StreamItem>, tap: Option<&StreamTap>, message: &str) {
    if let Some(tap) = tap {
        tap.error(message);
    }
    let _ = tx.send(StreamItem::Error(message.to_string()));
}

fn decode_line(line: &[u8]) -> String {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    String::from_utf8_lossy(line).into_owned()
}

/// Process-local stream handles for one run.
#[derive(Default)]
pub struct StreamRegistry {
    streams: Mutex<HashMap<u64, StreamHandle>>,
}

impl StreamRegistry {
    pub fn register(&self, stream: StreamHandle) -> u64 {
        let id = stream.info().id;
        self.streams
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(id, stream);
        id
    }

    pub async fn next(&self, id: u64) -> StreamItem {
        let stream = self.get(id);
        match stream {
            Some(stream) => stream.next().await,
            None => StreamItem::Done,
        }
    }

    pub async fn send(&self, id: u64, text: String) -> Result<(), String> {
        let stream = self.get(id).ok_or_else(|| "stream not found".to_string())?;
        stream.send(text).await
    }

    pub fn close(&self, id: u64) {
        let stream = self
            .streams
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&id);
        if let Some(stream) = stream {
            stream.close();
        }
    }

    /// Close every stream that a script did not consume. Called after the
    /// response handler so an unread SSE connection cannot outlive the run.
    pub fn close_all(&self) {
        let streams: Vec<StreamHandle> = self
            .streams
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .drain()
            .map(|(_, stream)| stream)
            .collect();
        for stream in streams {
            stream.close();
        }
    }

    fn get(&self, id: u64) -> Option<StreamHandle> {
        self.streams
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&id)
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(kind: StreamKind) -> StreamContext {
        StreamContext {
            kind,
            name: None,
            method: "GET".to_string(),
            url: "http://test.local/".to_string(),
        }
    }

    #[derive(Default)]
    struct RecordingObserver {
        opened: Mutex<Vec<StreamInfo>>,
        attached: Mutex<Vec<u64>>,
        events: Mutex<Vec<StreamEvent>>,
    }

    impl RecordingObserver {
        fn events(&self) -> Vec<StreamEvent> {
            self.events
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .clone()
        }
    }

    impl StreamObserver for RecordingObserver {
        fn opened(&self, info: &StreamInfo) {
            self.opened
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(info.clone());
        }

        fn attach(&self, handle: StreamHandle) {
            self.attached
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(handle.info().id);
        }

        fn event(&self, event: StreamEvent) {
            self.events
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(event);
        }
    }

    #[tokio::test]
    async fn line_stream_splits_crlf_and_flushes_the_tail() {
        let chunks = vec![Ok(b"data: one\r\n".to_vec()), Ok(b"data: two".to_vec())];
        let stream = futures_util::stream::iter(chunks);
        let text = TextStream::spawn_lines(
            stream,
            StreamLimits::default(),
            context(StreamKind::Sse),
            None,
        );
        assert!(matches!(text.next().await, StreamItem::Value(value) if value == "data: one"));
        assert!(matches!(text.next().await, StreamItem::Value(value) if value == "data: two"));
        assert!(matches!(text.next().await, StreamItem::Done));
    }

    #[tokio::test]
    async fn registry_close_removes_the_stream() {
        let registry = StreamRegistry::default();
        let stream = TextStream::spawn_lines(
            futures_util::stream::pending::<Result<Vec<u8>, String>>(),
            StreamLimits::default(),
            context(StreamKind::Sse),
            None,
        );
        let id = registry.register(stream);
        registry.close(id);
        assert!(matches!(registry.next(id).await, StreamItem::Done));
    }

    #[tokio::test]
    async fn line_stream_reports_errors() {
        let stream = futures_util::stream::iter(vec![Err("boom".to_string())]);
        let text = TextStream::spawn_lines(
            stream,
            StreamLimits::default(),
            context(StreamKind::Sse),
            None,
        );
        assert!(matches!(text.next().await, StreamItem::Error(message) if message == "boom"));
    }

    #[tokio::test]
    async fn line_stream_enforces_the_message_limit() {
        let chunks = vec![
            Ok(b"one\n".to_vec()),
            Ok(b"two\n".to_vec()),
            Ok(b"three\n".to_vec()),
        ];
        let text = TextStream::spawn_lines(
            futures_util::stream::iter(chunks),
            StreamLimits {
                max_duration: Duration::from_secs(5),
                max_messages: 2,
                max_bytes: 1024,
            },
            context(StreamKind::Sse),
            None,
        );
        assert!(matches!(text.next().await, StreamItem::Value(value) if value == "one"));
        assert!(matches!(text.next().await, StreamItem::Value(value) if value == "two"));
        assert!(
            matches!(text.next().await, StreamItem::Error(message) if message.contains("limit"))
        );
    }

    #[tokio::test]
    async fn line_stream_enforces_the_byte_limit() {
        let chunks = vec![Ok(b"0123456789\n".to_vec())];
        let text = TextStream::spawn_lines(
            futures_util::stream::iter(chunks),
            StreamLimits {
                max_duration: Duration::from_secs(5),
                max_messages: 10,
                max_bytes: 5,
            },
            context(StreamKind::Sse),
            None,
        );
        assert!(
            matches!(text.next().await, StreamItem::Error(message) if message.contains("byte limit"))
        );
    }

    #[tokio::test]
    async fn line_stream_times_out_without_data() {
        let text = TextStream::spawn_lines(
            futures_util::stream::pending::<Result<Vec<u8>, String>>(),
            StreamLimits {
                max_duration: Duration::from_millis(50),
                max_messages: 10,
                max_bytes: 1024,
            },
            context(StreamKind::Sse),
            None,
        );
        assert!(
            matches!(text.next().await, StreamItem::Error(message) if message.contains("timed out"))
        );
    }

    #[tokio::test]
    async fn observer_sees_open_messages_and_close() {
        let observer = Arc::new(RecordingObserver::default());
        let chunks = vec![Ok(b"one\n".to_vec()), Ok(b"two\n".to_vec())];
        let handle = TextStream::spawn_lines(
            futures_util::stream::iter(chunks),
            StreamLimits::default(),
            context(StreamKind::Ndjson),
            Some(observer.clone() as Arc<dyn StreamObserver>),
        );
        assert!(matches!(handle.next().await, StreamItem::Value(value) if value == "one"));
        assert!(matches!(handle.next().await, StreamItem::Value(value) if value == "two"));
        assert!(matches!(handle.next().await, StreamItem::Done));
        wait_for_closed(&observer).await;

        let opened = observer
            .opened
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0].kind, StreamKind::Ndjson);
        let attached = observer
            .attached
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        assert_eq!(attached.as_slice(), &[opened[0].id]);

        let events = observer.events();
        assert_eq!(events.len(), 3, "{events:?}");
        assert!(matches!(
            &events[0],
            StreamEvent::Message { direction: StreamDirection::Incoming, text, .. } if text == "one"
        ));
        assert!(matches!(
            &events[1],
            StreamEvent::Message { direction: StreamDirection::Incoming, text, .. } if text == "two"
        ));
        assert!(matches!(events[2], StreamEvent::Closed { .. }));
    }

    #[tokio::test]
    async fn observed_handle_reports_closed_after_the_producer_finishes() {
        let observer = Arc::new(RecordingObserver::default());
        let handle = TextStream::spawn_lines(
            futures_util::stream::iter(Vec::<Result<Vec<u8>, String>>::new()),
            StreamLimits::default(),
            context(StreamKind::Sse),
            Some(observer.clone() as Arc<dyn StreamObserver>),
        );
        assert!(matches!(handle.next().await, StreamItem::Done));
        wait_for_closed(&observer).await;
        assert!(handle.is_closed());
    }

    #[tokio::test]
    async fn registry_close_reports_closed_to_the_observer_once() {
        let observer = Arc::new(RecordingObserver::default());
        let registry = StreamRegistry::default();
        let stream = TextStream::spawn_lines(
            futures_util::stream::pending::<Result<Vec<u8>, String>>(),
            StreamLimits::default(),
            context(StreamKind::Sse),
            Some(observer.clone() as Arc<dyn StreamObserver>),
        );
        let id = registry.register(stream);
        registry.close_all();
        assert!(matches!(registry.next(id).await, StreamItem::Done));
        // Closing the registry's handle must reach the observer exactly once.
        wait_for_closed(&observer).await;
        let closed = observer
            .events()
            .into_iter()
            .filter(|event| matches!(event, StreamEvent::Closed { .. }))
            .count();
        assert_eq!(closed, 1);
    }

    #[test]
    fn stream_events_serialize_for_the_gui() {
        let value = serde_json::to_value(StreamEvent::Message {
            id: 7,
            direction: StreamDirection::Outgoing,
            text: "hello".to_string(),
            at: 42,
        })
        .expect("serialize");
        assert_eq!(value["type"], "message");
        assert_eq!(value["id"], 7);
        assert_eq!(value["direction"], "outgoing");
        assert_eq!(value["text"], "hello");
        assert_eq!(value["at"], 42);

        let value = serde_json::to_value(StreamKind::GraphQl).expect("serialize");
        assert_eq!(value, "graphql");
    }

    async fn wait_for_closed(observer: &RecordingObserver) {
        for _ in 0..100 {
            if observer
                .events()
                .iter()
                .any(|event| matches!(event, StreamEvent::Closed { .. }))
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("stream did not report Closed");
    }
}
