//! Engine integration tests: prepare → hooks → errors, all against a
//! mock fetcher (no network; multi-thread runtime required by the
//! loader's blocking-fetch seam).

use super::*;
use crate::exec::{ExecOptions, ProxySetting};
use crate::intercept::fetcher::{FetchResponse, HttpFetcher};
use crate::vars::VarMap;
use std::collections::HashMap;
use std::sync::Mutex;

/// Canned fetcher: records calls, serves configured URLs.
#[derive(Default)]
struct MockFetcher {
    responses: Mutex<HashMap<String, (u16, String)>>,
    calls: Mutex<Vec<FetchRequest>>,
}

impl MockFetcher {
    fn with(responses: &[(&str, u16, &str)]) -> Arc<Self> {
        let mut map = HashMap::new();
        for (url, status, body) in responses {
            map.insert((*url).to_string(), (*status, (*body).to_string()));
        }
        Arc::new(Self {
            responses: Mutex::new(map),
            calls: Mutex::new(Vec::new()),
        })
    }
}

impl HttpFetcher for MockFetcher {
    fn fetch(&self, request: FetchRequest) -> std::result::Result<FetchResponse, String> {
        self.calls.lock().unwrap().push(request.clone());
        match self.responses.lock().unwrap().get(&request.url) {
            Some((status, body)) => Ok(FetchResponse {
                status: *status,
                status_text: "OK".into(),
                url: request.url,
                headers: vec![("content-type".into(), "application/json".into())],
                body: body.clone(),
            }),
            None => Err(format!("mock has no {}", request.url)),
        }
    }
}

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "httpc-engine-test-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, content).unwrap();
    path
}

fn http_path(dir: &Path) -> PathBuf {
    write(dir, "api.http", "GET http://target.test/\n")
}

fn options() -> RunOptions {
    RunOptions {
        interceptors: InterceptorMode::Enabled,
        ..Default::default()
    }
}

fn sample_request() -> HttpRequest {
    HttpRequest {
        name: Some("demo".into()),
        method: "GET".into(),
        url: "http://target.test/x".into(),
        headers: vec![("Accept".into(), "application/json".into())],
        body: None,
        line: 1,
        flags: Default::default(),
        save_targets: vec![],
        extract: vec![],
    }
}

async fn prepare_mock(
    dir: &Path,
    options: &RunOptions,
    mock: Arc<MockFetcher>,
) -> Result<Option<InterceptorSet>> {
    // Default empty variable view; tests that exercise `runRequest`
    // against a live chain go through `run_str` / `run_all_str`.
    let vars: VarsProvider = Arc::new(VarMap::new);
    InterceptorSet::prepare_with_fetcher(&http_path(dir), options, mock, vars).await
}

/// `expect_err` without the `Debug` bound (`InterceptorSet` holds a
/// runtime and has no `Debug`).
fn expect_blocked(outcome: Result<Option<InterceptorSet>>) -> HttpcError {
    match outcome {
        Err(err) => err,
        Ok(_) => panic!("expected a blocking interceptor error"),
    }
}

/// Unwrap a successful [`crate::RunReport`] into its single result.
fn expect_run(report: crate::RunReport) -> crate::RunResult {
    if let Some(error) = report.error {
        panic!("run failed: {error}");
    }
    report.results.into_iter().next().expect("one result")
}

fn header<'a>(request: &'a HttpRequest, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mutation_replacement_and_primitive_returns() {
    let dir = temp_dir("mutate");
    write(
        &dir,
        "mut.interceptor.js",
        r#"export function onRequest(request) {
            request.headers["X-Mutated"] = "yes";
        }"#,
    );
    write(
        &dir,
        "replace.interceptor.js",
        r#"export function order() { return 10; }
        export function onRequest(request) {
            return {
                name: request.name,
                method: "POST",
                url: request.url,
                headers: { ...request.headers, "X-Replaced": "1" },
                body: "replaced",
            };
        }"#,
    );
    write(
        &dir,
        "prim.interceptor.js",
        r#"export function order() { return 20; }
        export function onRequest(request) {
            request.headers["X-Prim"] = "1";
            return 42; // non-object → the mutated argument wins
        }"#,
    );

    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare succeeds")
        .expect("interceptors found");
    let out = set.on_request(sample_request()).await.expect("hooks run");

    assert_eq!(out.method, "POST", "replacement applied");
    assert_eq!(out.body.as_deref(), Some("replaced"));
    assert_eq!(header(&out, "X-Mutated"), Some("yes"));
    assert_eq!(header(&out, "X-Replaced"), Some("1"));
    assert_eq!(header(&out, "X-Prim"), Some("1"));
    assert_eq!(out.name.as_deref(), Some("demo"), "name survives merge");
    assert_eq!(out.line, 1, "parser-only fields survive");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ordering_ascending_with_filename_tie_break() {
    let dir = temp_dir("order");
    let append = |marker: &str, order: i32| {
        format!(
            "export function order() {{ return {order}; }}
             export function onRequest(request) {{
                 const prev = request.headers[\"X-Seq\"] || \"\";
                 request.headers[\"X-Seq\"] = prev + \"{marker}\";
             }}"
        )
    };
    write(&dir, "later.interceptor.js", &append("L", 5));
    write(&dir, "earlier.interceptor.js", &append("E", 1));
    write(&dir, "b.interceptor.js", &append("b", 0));
    write(&dir, "a.interceptor.js", &append("a", 0));

    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let out = set.on_request(sample_request()).await.expect("hooks");
    assert_eq!(
        header(&out, "X-Seq"),
        Some("abEL"),
        "ascending order(); equal orders tie-break by file name"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_order_return_blocks_prepare() {
    let dir = temp_dir("badorder");
    write(
        &dir,
        "badorder.interceptor.js",
        r#"export function order() { return "x"; }"#,
    );
    let err = expect_blocked(prepare_mock(&dir, &options(), Arc::new(MockFetcher::default())).await);
    let text = err.to_string();
    assert!(text.contains("badorder.interceptor.js"), "{text}");
    assert!(text.contains("finite number"), "{text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hook_exception_blocks_with_file_and_stack() {
    let dir = temp_dir("throw");
    write(
        &dir,
        "bad.interceptor.js",
        r#"export function onRequest() {
            throw new ReferenceError("nope");
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("load is fine")
        .expect("found");
    let err = set
        .on_request(sample_request())
        .await
        .expect_err("throwing hook blocks");
    let text = err.to_string();
    assert!(text.contains("bad.interceptor.js"), "{text}");
    assert!(text.contains("nope"), "{text}");
    assert!(text.contains("onRequest"), "phase named: {text}");
    assert!(
        text.contains("at ") && text.contains(":1:"),
        "stack frame with position: {text}"
    );
    // Structured fields for programmatic consumers (GUI click-to-jump).
    let HttpcError::Interceptor {
        phase,
        position,
        stack,
        ..
    } = &err
    else {
        panic!("interceptor variant expected: {err:?}");
    };
    assert_eq!(phase.as_deref(), Some("onRequest"));
    let position = position.expect("top interceptor frame");
    assert_eq!(position.line, 2, "throw sits on line 2 of the fixture");
    assert!(
        stack
            .iter()
            .any(|frame| frame.file.ends_with("bad.interceptor.js")),
        "stack keeps the interceptor frame: {stack:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typescript_stacks_point_at_original_lines() {
    let dir = temp_dir("tsline");
    // Line 4 (after a stripped interface + blank line) throws.
    write(
        &dir,
        "types.interceptor.ts",
        "interface Skip { x: number }\n\nexport function onRequest(request: any): void {\n    throw new Error(\"ts-boom\");\n}\n",
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("interface is erasable, load succeeds")
        .expect("found");
    let err = set
        .on_request(sample_request())
        .await
        .expect_err("throw blocks");
    let text = err.to_string();
    assert!(text.contains("ts-boom"), "{text}");
    assert!(text.contains("types.interceptor.ts"), "{text}");
    assert!(text.contains(":4:"), "original .ts line in stack: {text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relative_ts_imports_resolve_against_importer() {
    let dir = temp_dir("relimport");
    write(
        &dir,
        "helper.ts",
        "export function tag(v: string): string { return v + \"-tagged\"; }\n",
    );
    write(
        &dir,
        "importer.interceptor.js",
        r#"import { tag } from "./helper.ts";
        export function onRequest(request) {
            request.headers["X-Tag"] = tag("v");
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let out = set.on_request(sample_request()).await.expect("hooks");
    assert_eq!(header(&out, "X-Tag"), Some("v-tagged"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_exports_is_a_silent_passthrough() {
    let dir = temp_dir("noop");
    write(&dir, "noop.interceptor.js", "1 + 1;\n");
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("top-level code loads")
        .expect("file found");
    let original = sample_request();
    let out = set.on_request(original.clone()).await.expect("no hooks");
    assert_eq!(out, original, "byte-identical passthrough");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabled_mode_never_parses_scripts() {
    let dir = temp_dir("disabled");
    write(&dir, "broken.interceptor.js", "this is not valid js ;;;");

    // Enabled: the syntax error blocks with the file named.
    let err = expect_blocked(prepare_mock(&dir, &options(), Arc::new(MockFetcher::default())).await);
    let text = err.to_string();
    assert!(text.contains("broken.interceptor.js"), "{text}");

    // Disabled: not even parsed — no interceptors, no error.
    let disabled = RunOptions {
        interceptors: InterceptorMode::Disabled,
        ..Default::default()
    };
    let set = prepare_mock(&dir, &disabled, Arc::new(MockFetcher::default()))
        .await
        .expect("disabled never fails on scripts");
    assert!(set.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fetch_global_resolves_and_rejects_as_promised() {
    let dir = temp_dir("fetchok");
    write(
        &dir,
        "fetcher.interceptor.js",
        r#"export async function onRequest(request) {
            const res = await fetch("http://x.test/api", { method: "GET" });
            const data = await res.json();
            request.headers["X-Tea"] = String(res.status) + ":" + String(data.tea);
        }"#,
    );
    let mock = MockFetcher::with(&[("http://x.test/api", 418, r#"{"tea":true}"#)]);
    let set = prepare_mock(&dir, &options(), mock.clone())
        .await
        .expect("prepare")
        .expect("found");
    let out = set.on_request(sample_request()).await.expect("fetch ok");
    assert_eq!(header(&out, "X-Tea"), Some("418:true"));
    assert_eq!(mock.calls.lock().unwrap().len(), 1);

    // Rejection inside a hook surfaces as a blocking error with the
    // interceptor file attached.
    let dir = temp_dir("fetchfail");
    write(
        &dir,
        "fetchfail.interceptor.js",
        r#"export async function onRequest(request) {
            await fetch("http://missing.test/");
        }"#,
    );
    let mock = MockFetcher::with(&[]);
    let set = prepare_mock(&dir, &options(), mock)
        .await
        .expect("prepare")
        .expect("found");
    let err = set
        .on_request(sample_request())
        .await
        .expect_err("fetch failure blocks");
    let text = err.to_string();
    assert!(text.contains("fetchfail.interceptor.js"), "{text}");
    assert!(text.contains("mock has no"), "{text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn response_hooks_feed_extraction_sources() {
    let dir = temp_dir("respextract");
    write(
        &dir,
        "shape.interceptor.ts",
        r#"export function onResponse(response: { body: string }) {
            response.body = JSON.stringify({ token: "ABC" });
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");

    let response = ExecResponse {
        status: 200,
        reason: "OK".into(),
        url: "http://target.test/".into(),
        headers: vec![],
        body: b"{\"old\":1}".to_vec(),
        elapsed: Duration::from_millis(1),
    };
    let hooked = set
        .on_response(&sample_request(), response)
        .await
        .expect("hook runs");
    assert_eq!(hooked.body, br#"{"token":"ABC"}"#.to_vec());

    // Exactly what `> name = json.token` extraction consumes.
    let extracted = crate::chain::evaluate_source("json.token", &hooked).expect("extract");
    assert_eq!(extracted, "ABC");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn response_object_body_error_reports_field_phase_and_file() {
    let dir = temp_dir("bodyobj");
    write(
        &dir,
        "bodyobj.interceptor.js",
        r#"export function onResponse(response) {
            response.body = JSON.parse(response.body);
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");

    let response = ExecResponse {
        status: 200,
        reason: "OK".into(),
        url: "http://target.test/".into(),
        headers: vec![],
        body: b"{\"code\":\"290001\"}".to_vec(),
        elapsed: Duration::from_millis(1),
    };
    let err = set
        .on_response(&sample_request(), response)
        .await
        .expect_err("object body blocks");
    let text = err.to_string();
    assert!(text.contains("bodyobj.interceptor.js"), "{text}");
    assert!(text.contains("onResponse"), "{text}");
    assert!(
        text.contains("`body` must be a string (got object)"),
        "{text}"
    );
    assert!(text.contains("JSON.stringify"), "hint present: {text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fetch_init_parsing_routes_into_the_request() {
    let mock = MockFetcher::with(&[("http://x.test/write", 201, "ok")]);
    let fetcher: SharedFetcher = mock.clone();
    let envelope = execute_fetch(
        &fetcher,
        "http://x.test/write",
        Some(r#"{"method":"POST","headers":{"X-A":"b"},"body":"payload"}"#),
    );
    assert_eq!(envelope.status, Some(201));
    assert!(envelope.error.is_none());

    let recorded = mock.calls.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    let call = &recorded[0];
    assert_eq!(call.method, "POST");
    assert_eq!(call.body.as_deref(), Some("payload"));
    assert_eq!(call.headers, vec![("X-A".to_string(), "b".to_string())]);

    // Malformed init becomes an error envelope, not a panic.
    let bad = execute_fetch(&fetcher, "http://x.test/write", Some("{oops"));
    assert!(bad.error.is_some(), "invalid JSON reported");
    let bad_type = execute_fetch(&fetcher, "http://x.test/write", Some(r#"{"method": 42}"#));
    assert!(bad_type.error.is_some(), "wrong types reported");
}

// ---------------------------------------------------------------------------
// runRequest global
// ---------------------------------------------------------------------------

/// Minimal blocking HTTP server on a throwaway loopback port:
/// `/login` answers with a token JSON, every other path echoes the
/// request path. Dropping sends a `/__stop` sentinel and joins the
/// thread (also runs during panic unwinding).
struct TestServer {
    port: u16,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl TestServer {
    fn spawn() -> Self {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let port = listener.local_addr().expect("local addr").port();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 8192];
                let mut read = Vec::new();
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            read.extend_from_slice(&buf[..n]);
                            if read.windows(4).any(|window| window == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let text = String::from_utf8_lossy(&read);
                let path = text.split_whitespace().nth(1).unwrap_or("/").to_string();
                if path == "/__stop" {
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    break;
                }
                let body = if path.starts_with("/login") {
                    r#"{"token":"t-42"}"#.to_string()
                } else {
                    path.clone()
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self {
            port,
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        use std::io::{Read, Write};
        if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", self.port)) {
            let _ = stream.write_all(b"GET /__stop HTTP/1.1\r\nHost: test\r\n\r\n");
            let mut buf = [0u8; 256];
            let _ = stream.read(&mut buf);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Stateful server for the `resendRequest` retry tests: records every
/// hit, serves `/login` a token, and answers `/api/data` with 401
/// `{"error":"未登录"}` unless the request carries `Bearer t-42` — so
/// a detect → login → retry loop is observable end to end.
struct RetryServer {
    port: u16,
    hits: Arc<Mutex<Vec<String>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl RetryServer {
    fn spawn() -> Self {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind retry server");
        let port = listener.local_addr().expect("local addr").port();
        let hits = Arc::new(Mutex::new(Vec::new()));
        let thread_hits = Arc::clone(&hits);
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 8192];
                let mut read = Vec::new();
                // Headers up to the blank line, then the body per
                // Content-Length (TestServer stops at the blank line;
                // the arbitrary-object test asserts POST bodies).
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            read.extend_from_slice(&buf[..n]);
                            if read.windows(4).any(|window| window == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let header_end = read
                    .windows(4)
                    .position(|window| window == b"\r\n\r\n")
                    .map(|position| position + 4)
                    .unwrap_or(read.len());
                let header_text = String::from_utf8_lossy(&read[..header_end]).into_owned();
                let header_value = |name: &str| {
                    header_text.lines().find_map(|line| {
                        let (n, v) = line.split_once(':')?;
                        n.trim()
                            .eq_ignore_ascii_case(name)
                            .then(|| v.trim().to_string())
                    })
                };
                let content_length = header_value("content-length")
                    .and_then(|text| text.parse::<usize>().ok())
                    .unwrap_or(0);
                while read.len() < header_end + content_length {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => read.extend_from_slice(&buf[..n]),
                        Err(_) => break,
                    }
                }
                let mut parts = header_text.split_whitespace();
                let method = parts.next().unwrap_or("GET").to_string();
                let path = parts.next().unwrap_or("/").to_string();
                let authorization = header_value("authorization").unwrap_or_default();
                let body = String::from_utf8_lossy(&read[header_end..])
                    .trim_end()
                    .to_string();
                if path == "/__stop" {
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    break;
                }
                thread_hits
                    .lock()
                    .unwrap()
                    .push(format!("{method} {path} auth={authorization}"));
                let (status, reason, body) = if path == "/login" {
                    (200, "OK", r#"{"token":"t-42"}"#.to_string())
                } else if path == "/api/data" {
                    if authorization == "Bearer t-42" {
                        (200, "OK", r#"{"data":"ok"}"#.to_string())
                    } else {
                        (401, "Unauthorized", r#"{"error":"未登录"}"#.to_string())
                    }
                } else {
                    let x_sent = header_value("x-sent").unwrap_or_default();
                    (200, "OK", format!("{method}|{path}|{x_sent}|{body}"))
                };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len(),
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self {
            port,
            hits,
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }

    fn hits(&self) -> Vec<String> {
        self.hits.lock().unwrap().clone()
    }
}

impl Drop for RetryServer {
    fn drop(&mut self) {
        use std::io::{Read, Write};
        if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", self.port)) {
            let _ = stream.write_all(b"GET /__stop HTTP/1.1\r\nHost: test\r\n\r\n");
            let mut buf = [0u8; 256];
            let _ = stream.read(&mut buf);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Options for tests that hit the local [`TestServer`]: interceptors
/// on, proxy pinned to `Direct` so environment proxies can't hijack
/// loopback traffic.
fn local_options() -> RunOptions {
    RunOptions {
        interceptors: InterceptorMode::Enabled,
        exec: ExecOptions {
            proxy: ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_request_by_name_index_and_default() {
    let server = TestServer::spawn();
    let dir = temp_dir("runreq");
    write(
        &dir,
        "auth.http",
        &format!(
            "### login\nGET {}\n\n### other\nGET {}\n",
            server.url("/login"),
            server.url("/other")
        ),
    );
    write(
        &dir,
        "caller.interceptor.js",
        r#"export async function onRequest(request) {
            const first = await runRequest("auth.http");
            const byName = await runRequest("auth.http", "login");
            const byIndex = await runRequest("auth.http", 1);
            request.headers["X-First"] = String(first.status) + "|" + first.body;
            request.headers["X-Name"] = String(byName.status) + "|" + byName.body;
            request.headers["X-Index"] = byIndex.body;
            request.headers["X-Shape"] =
                typeof byName.elapsedMs + "," + Object.keys(byName.headers).length;
        }"#,
    );

    let set = prepare_mock(&dir, &local_options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let out = set
        .on_request(sample_request())
        .await
        .expect("runRequest succeeds");
    assert_eq!(header(&out, "X-First"), Some(r#"200|{"token":"t-42"}"#));
    assert_eq!(header(&out, "X-Name"), Some(r#"200|{"token":"t-42"}"#));
    assert_eq!(header(&out, "X-Index"), Some("/other"));
    // Same shape `onResponse` hooks receive: elapsedMs is a number,
    // headers is a populated plain object.
    let shape = header(&out, "X-Shape").expect("shape header");
    let mut parts = shape.splitn(2, ',');
    assert_eq!(parts.next(), Some("number"), "elapsedMs is a number");
    assert_ne!(parts.next(), Some("0"), "headers populated: {shape}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_request_resolves_relative_and_absolute_paths() {
    let server = TestServer::spawn();
    let dir = temp_dir("runrel");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    write(
        &dir.join("sub"),
        "auth.http",
        &format!("### login\nGET {}\n", server.url("/login")),
    );
    let absolute = dir.join("sub/auth.http");
    let absolute_json = serde_json::to_string(&absolute.to_string_lossy()).unwrap();
    let interceptor = format!(
        "export async function onRequest(request) {{\n\
           const rel = await runRequest(\"sub/auth.http\", \"login\");\n\
           const abs = await runRequest({absolute_json}, \"login\");\n\
           request.headers[\"X-Rel\"] = String(rel.status) + \"|\" + rel.body;\n\
           request.headers[\"X-Abs\"] = String(abs.status);\n\
         }}"
    );
    write(&dir, "rel.interceptor.js", &interceptor);

    let set = prepare_mock(&dir, &local_options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let out = set
        .on_request(sample_request())
        .await
        .expect("both paths resolve");
    assert_eq!(
        header(&out, "X-Rel"),
        Some(r#"200|{"token":"t-42"}"#),
        "relative path resolves against the current .http file's directory"
    );
    assert_eq!(header(&out, "X-Abs"), Some("200"), "absolute path passes through");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_request_missing_file_blocks() {
    let dir = temp_dir("runmiss");
    write(
        &dir,
        "caller.interceptor.js",
        r#"export async function onRequest() {
            await runRequest("nope.http");
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let err = set
        .on_request(sample_request())
        .await
        .expect_err("missing target blocks");
    let text = err.to_string();
    assert!(text.contains("caller.interceptor.js"), "{text}");
    assert!(text.contains("runRequest:"), "{text}");
    assert!(text.contains("failed to read"), "{text}");
    assert!(text.contains("nope.http"), "{text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_request_missing_request_blocks() {
    let dir = temp_dir("runnoreq");
    write(&dir, "auth.http", "GET http://target.test/\n");

    // By name.
    write(
        &dir,
        "caller.interceptor.js",
        r#"export async function onRequest() {
            await runRequest("auth.http", "nope");
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let text = set
        .on_request(sample_request())
        .await
        .expect_err("unknown name blocks")
        .to_string();
    assert!(text.contains("runRequest:"), "{text}");
    assert!(text.contains(r#"request not found: name "nope""#), "{text}");

    // By index.
    write(
        &dir,
        "caller.interceptor.js",
        r#"export async function onRequest() {
            await runRequest("auth.http", 99);
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let text = set
        .on_request(sample_request())
        .await
        .expect_err("unknown index blocks")
        .to_string();
    assert!(text.contains("runRequest:"), "{text}");
    assert!(text.contains("request not found: index 99"), "{text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_request_unresolvable_var_blocks() {
    let dir = temp_dir("runvar");
    write(&dir, "auth.http", "GET http://127.0.0.1:1/{{missing}}\n");
    write(
        &dir,
        "caller.interceptor.js",
        r#"export async function onRequest() {
            await runRequest("auth.http");
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let text = set
        .on_request(sample_request())
        .await
        .expect_err("undefined variable blocks before any network I/O")
        .to_string();
    assert!(text.contains("runRequest:"), "{text}");
    assert!(text.contains("undefined variable"), "{text}");
    assert!(text.contains("{{missing}}"), "{text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_request_bad_selector_type_blocks() {
    let dir = temp_dir("runsel");
    write(&dir, "auth.http", "GET http://target.test/\n");
    write(
        &dir,
        "caller.interceptor.js",
        r#"export async function onRequest() {
            await runRequest("auth.http", {});
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let text = set
        .on_request(sample_request())
        .await
        .expect_err("wrong selector type blocks in the JS wrapper")
        .to_string();
    assert!(text.contains("runRequest:"), "{text}");
    assert!(
        text.contains("second argument must be a string"),
        "{text}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_request_skips_target_interceptors_and_side_effects() {
    let server = TestServer::spawn();
    let dir = temp_dir("runevil");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    // Target request carries both side-effect directives; its own
    // directory holds an interceptor that throws if ever loaded.
    write(
        &dir.join("sub"),
        "target.http",
        &format!(
            "### go\nGET {}\n>> out.txt\n> tok = body\n",
            server.url("/go")
        ),
    );
    write(
        &dir.join("sub"),
        "evil.interceptor.js",
        r#"export function onRequest() {
            throw new Error("evil interceptor ran");
        }"#,
    );
    write(
        &dir,
        "caller.interceptor.js",
        r#"export async function onRequest(request) {
            const r = await runRequest("sub/target.http", "go");
            request.headers["X-Go"] = String(r.status) + "|" + r.body;
        }"#,
    );

    // Success alone proves the target interceptor never loaded (it
    // would throw and block the run through runRequest's envelope).
    let set = prepare_mock(&dir, &local_options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let out = set
        .on_request(sample_request())
        .await
        .expect("nested run ignores target interceptors");
    assert_eq!(header(&out, "X-Go"), Some("200|/go"));
    assert!(
        !dir.join("sub/out.txt").exists(),
        ">> save must not run for a nested request"
    );
    assert!(
        !dir.join("sub/.httpc-session.json").exists(),
        "> extraction must not persist for a nested request"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_request_sees_live_chain_vars_mid_run_all() {
    let server = TestServer::spawn();
    let dir = temp_dir("runchain");
    write(
        &dir,
        "main.http",
        &format!(
            "### first\nGET {}\n> token = json.token\n\n### second\nGET {}\n",
            server.url("/login"),
            server.url("/ping")
        ),
    );
    write(
        &dir,
        "target.http",
        &format!("### whoami\nGET {}\n", server.url("/whoami/{{token}}")),
    );
    write(
        &dir,
        "chain.interceptor.js",
        r#"export async function onRequest(request) {
            if (request.name !== "second") return;
            const r = await runRequest("target.http", "whoami");
            request.headers["X-Seen"] = r.body;
        }"#,
    );

    let path = dir.join("main.http");
    // Request 1 extracts `token` into the chain; request 2's hook must
    // see it through the live VarsProvider when resolving the target.
    let report = crate::run_all(&path, &local_options()).await;
    if let Some(error) = report.error {
        panic!("chain runs: {error}");
    }
    let results = report.results;
    assert_eq!(results.len(), 2);
    let seen = results[1]
        .request
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("X-Seen"))
        .map(|(_, value)| value.as_str());
    assert_eq!(
        seen,
        Some("/whoami/t-42"),
        "nested request resolved {{token}} extracted earlier in the same run"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_request_applies_target_directory_header_rules() {
    let server = RetryServer::spawn();
    let dir = temp_dir("runheaders");
    // `/api/data` answers 401 unless the request carries `Bearer t-42`.
    // The credential lives in a header-rule file next to the TARGET
    // file, in a subdirectory the caller never looks at.
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    write(
        &dir.join("sub"),
        "target.http",
        &format!("### data\nGET {}\n", server.url("/api/data")),
    );
    write(
        &dir.join("sub"),
        ".headers.yml",
        "headers:\n  Authorization: 'Bearer t-42'\n",
    );
    write(
        &dir,
        "caller.http",
        &format!("### go\nGET {}\n", server.url("/ping")),
    );
    write(
        &dir,
        "caller.interceptor.js",
        r#"export async function onRequest(request) {
    if (request.name !== "go") return;
    const r = await runRequest("sub/target.http", "data");
    request.headers["X-Nested-Status"] = String(r.status);
}"#,
    );

    let path = dir.join("caller.http");
    let report = crate::run_all(&path, &local_options()).await;
    if let Some(error) = report.error {
        panic!("run: {error}");
    }
    let status = report.results[0]
        .request
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("X-Nested-Status"))
        .map(|(_, value)| value.as_str());
    assert_eq!(
        status,
        Some("200"),
        "nested request carried the target directory's header"
    );
    assert_eq!(
        server.hits(),
        vec![
            "GET /api/data auth=Bearer t-42".to_string(),
            "GET /ping auth=".to_string(),
        ],
        "the injected credential was really sent"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_request_without_header_file_gets_401() {
    // Control for the test above: same layout, no `.headers.yml` — the
    // nested request must fail the server's credential check.
    let server = RetryServer::spawn();
    let dir = temp_dir("runnoheaders");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    write(
        &dir.join("sub"),
        "target.http",
        &format!("### data\nGET {}\n", server.url("/api/data")),
    );
    write(
        &dir,
        "caller.http",
        &format!("### go\nGET {}\n", server.url("/ping")),
    );
    write(
        &dir,
        "caller.interceptor.js",
        r#"export async function onRequest(request) {
    if (request.name !== "go") return;
    const r = await runRequest("sub/target.http", "data");
    request.headers["X-Nested-Status"] = String(r.status);
}"#,
    );

    let path = dir.join("caller.http");
    let report = crate::run_all(&path, &local_options()).await;
    if let Some(error) = report.error {
        panic!("run: {error}");
    }
    let status = report.results[0]
        .request
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("X-Nested-Status"))
        .map(|(_, value)| value.as_str());
    assert_eq!(status, Some("401"), "no header file, no credential");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn console_lines_buffer_with_file_phase_and_formatting() {
    let dir = temp_dir("console");
    write(
        &dir,
        "log.interceptor.js",
        r#"export function order() {
            console.log("ordering");
            return 0;
        }
        export async function onRequest(request) {
            console.log("hello", 42, { a: 1 });
            console.warn("careful");
            console.error(new Error("boom"));
        }"#,
    );

    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");

    // order() runs during prepare — its line is already buffered.
    let order_logs = set.take_logs();
    assert_eq!(order_logs.len(), 1, "{order_logs:?}");
    assert_eq!(order_logs[0].level, "log");
    assert_eq!(order_logs[0].message, "ordering");
    assert_eq!(order_logs[0].phase.as_deref(), Some("order"));
    assert!(
        order_logs[0]
            .file
            .as_deref()
            .unwrap_or("")
            .ends_with("log.interceptor.js"),
        "{order_logs:?}"
    );

    set.on_request(sample_request()).await.expect("hooks run");
    let logs = set.take_logs();
    assert_eq!(logs.len(), 3, "{logs:?}");
    assert_eq!(logs[0].message, r#"hello 42 {"a":1}"#);
    assert_eq!(logs[0].phase.as_deref(), Some("onRequest"));
    assert_eq!(logs[1].level, "warn");
    assert_eq!(logs[1].message, "careful");
    assert_eq!(logs[2].level, "error");
    assert_eq!(logs[2].message, "Error: boom");
    // DRAIN semantics: nothing accumulates after take_logs.
    assert!(set.take_logs().is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_result_carries_console_logs() {
    let server = TestServer::spawn();
    let dir = temp_dir("runlog");
    write(
        &dir,
        "demo.http",
        &format!("### main\nGET {}\n", server.url("/ping")),
    );
    write(
        &dir,
        "log.interceptor.js",
        r#"export async function onRequest(request) {
            console.log("seen", request.method);
        }"#,
    );

    let path = dir.join("demo.http");
    let content = std::fs::read_to_string(&path).unwrap();
    let result = expect_run(
        crate::run_str(&content, &path, None, None, &local_options()).await,
    );
    assert_eq!(result.logs.len(), 1, "{:?}", result.logs);
    assert_eq!(result.logs[0].level, "log");
    assert_eq!(result.logs[0].message, "seen GET");
    assert_eq!(result.logs[0].phase.as_deref(), Some("onRequest"));
    assert!(
        result.logs[0]
            .file
            .as_deref()
            .unwrap_or("")
            .ends_with("log.interceptor.js"),
        "{:?}",
        result.logs
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn resend_request_sends_arbitrary_object_and_returns_response() {
    let server = RetryServer::spawn();
    let dir = temp_dir("resend-obj");
    write(
        &dir,
        "caller.interceptor.js",
        &format!(
            r#"export async function onRequest(request) {{
                const r = await resendRequest({{
                    method: "POST",
                    url: "{}",
                    headers: {{ "X-Sent": "yes" }},
                    body: "ping",
                }});
                request.headers["X-Got"] = String(r.status) + "|" + r.body;
            }}"#,
            server.url("/api/echo")
        ),
    );

    let set = prepare_mock(&dir, &local_options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let out = set
        .on_request(sample_request())
        .await
        .expect("resendRequest succeeds");
    assert_eq!(
        header(&out, "X-Got"),
        Some("200|POST|/api/echo|yes|ping"),
        "method/headers/body hit the wire and the response came back"
    );
    assert_eq!(
        server.hits(),
        vec!["POST /api/echo auth=".to_string()],
        "exactly one send"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn resend_request_retry_after_login_replaces_response_and_feeds_pipeline() {
    let server = RetryServer::spawn();
    let dir = temp_dir("resend-retry");
    write(
        &dir,
        "auth.http",
        &format!("### login\nGET {}\n", server.url("/login")),
    );
    write(
        &dir,
        "main.http",
        &format!(
            "### data\nGET {}\n>> data.json\n> tok = json.data\n",
            server.url("/api/data")
        ),
    );
    write(
        &dir,
        "auth.interceptor.js",
        r#"let token = null;
export async function onRequest(request) {
  if (token) request.headers.Authorization = "Bearer " + token;
}
export async function onResponse(response, request) {
  if (response.status === 401 && response.body.includes("未登录") && !request.headers.Authorization) {
    const login = await runRequest("auth.http", "login");
    token = JSON.parse(login.body).token;
    request.headers.Authorization = "Bearer " + token;
    return await resendRequest(request);
  }
}"#,
    );

    let path = dir.join("main.http");
    let content = std::fs::read_to_string(&path).unwrap();
    let result = expect_run(
        crate::run_str(&content, &path, None, None, &local_options()).await,
    );
    assert_eq!(result.response.status, 200, "{:?}", result.response);
    assert!(result.response.body_text().contains("ok"), "retried body is final");
    assert_eq!(
        server.hits(),
        vec![
            "GET /api/data auth=".to_string(),
            "GET /login auth=".to_string(),
            "GET /api/data auth=Bearer t-42".to_string(),
        ],
        "401 → login → retry, exactly once (no re-entry loop)"
    );
    let saved = std::fs::read_to_string(dir.join("data.json")).expect(">> saved");
    assert!(
        saved.contains("ok"),
        ">> save received the retried response: {saved:?}"
    );
    let session = std::fs::read_to_string(dir.join(".httpc-session.json")).expect("session saved");
    assert!(
        session.contains("ok"),
        "> extraction saw the retried response: {session:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn resend_request_invalid_object_blocks_with_file_and_phase() {
    let dir1 = temp_dir("resend-bad-shape");
    write(
        &dir1,
        "auth.interceptor.js",
        r#"export async function onRequest(request) {
            await resendRequest({ method: "GET" });
        }"#,
    );
    let set = prepare_mock(&dir1, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let err = set
        .on_request(sample_request())
        .await
        .expect_err("missing url must block");
    let text = err.to_string();
    assert!(text.contains("auth.interceptor.js"), "{text}");
    assert!(text.contains("onRequest"), "{text}");
    assert!(text.contains("resendRequest:"), "{text}");
    assert!(text.contains("`url` is required"), "{text}");

    let dir2 = temp_dir("resend-non-object");
    write(
        &dir2,
        "auth.interceptor.js",
        r#"export async function onRequest(request) {
            await resendRequest("nope");
        }"#,
    );
    let set = prepare_mock(&dir2, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let err = set
        .on_request(sample_request())
        .await
        .expect_err("non-object must block");
    let text = err.to_string();
    assert!(text.contains("auth.interceptor.js"), "{text}");
    assert!(text.contains("onRequest"), "{text}");
    assert!(
        text.contains("resendRequest: request must be a plain object"),
        "{text}"
    );

    let _ = std::fs::remove_dir_all(&dir1);
    let _ = std::fs::remove_dir_all(&dir2);
}

// ---------------------------------------------------------------------------
// Structured diagnostics: stack parsing, positions, console call sites
// ---------------------------------------------------------------------------

#[test]
fn parse_stack_reads_quickjs_frame_shapes() {
    let stack = "    at /abs/bad.interceptor.js:2:13\n    at __httpcCall (eval_script:1:42)\n    at onRequest (native)\n    not a frame line\n";
    let frames = parse_stack(stack);
    assert_eq!(
        frames.len(),
        2,
        "native/garbage lines are dropped: {frames:?}"
    );
    assert_eq!(frames[0].file, "/abs/bad.interceptor.js");
    assert_eq!((frames[0].line, frames[0].column), (2, 13));
    assert_eq!(frames[0].function, None, "throw-site frame has no function");
    assert_eq!(frames[1].function.as_deref(), Some("__httpcCall"));
    assert_eq!(frames[1].file, "eval_script");
    assert_eq!((frames[1].line, frames[1].column), (1, 42));
}

#[test]
fn parse_stack_keeps_windows_drive_colons() {
    let frames = parse_stack(r"    at onRequest (C:\work\x.interceptor.ts:4:9)");
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert_eq!(frames[0].file, r"C:\work\x.interceptor.ts");
    assert_eq!((frames[0].line, frames[0].column), (4, 9));
    assert_eq!(frames[0].function.as_deref(), Some("onRequest"));
}

#[test]
fn top_position_prefers_interceptor_frames_over_internal_ones() {
    let frames = parse_stack(
        "    at eval_script:1:9\n    at helper (/w/util.interceptor.js:7:3)\n    at main (/w/main.interceptor.ts:12:5)",
    );
    let position = top_position(&frames, Path::new("/w/main.interceptor.ts"))
        .expect("an interceptor frame exists");
    assert_eq!(
        (position.line, position.column),
        (7, 3),
        "topmost interceptor frame wins even when an internal frame is first"
    );

    let only_internal = parse_stack("    at eval_script:1:9\n    at <anonymous> (eval_script:2:1)");
    assert_eq!(
        top_position(&only_internal, Path::new("/w/x.interceptor.js")),
        None,
        "internal-only stacks degrade to no position"
    );
}

#[test]
fn interceptor_display_embeds_frames_after_the_message() {
    let err = HttpcError::Interceptor {
        file: "bad.interceptor.js".into(),
        message: "onRequest: nope".into(),
        phase: Some("onRequest".into()),
        position: Some(ScriptPosition {
            line: 2,
            column: 13,
        }),
        stack: vec![ScriptFrame {
            file: "bad.interceptor.js".into(),
            line: 2,
            column: 13,
            function: None,
        }],
    };
    assert_eq!(
        err.to_string(),
        "interceptor bad.interceptor.js failed: onRequest: nope\n    at bad.interceptor.js:2:13"
    );
    match err {
        HttpcError::Interceptor {
            phase,
            position,
            stack,
            ..
        } => {
            assert_eq!(phase.as_deref(), Some("onRequest"));
            assert_eq!(position.map(|p| p.line), Some(2));
            assert_eq!(stack.len(), 1);
        }
        other => panic!("expected interceptor variant: {other:?}"),
    }
}

#[test]
fn script_log_deserializes_without_position_fields() {
    // history.json entries written before line/column existed.
    let old = r#"{"level":"log","message":"hi","file":"a.interceptor.js","phase":"onRequest"}"#;
    let log: ScriptLog = serde_json::from_str(old).expect("old log entry");
    assert_eq!(log.line, None);
    assert_eq!(log.column, None);
    assert_eq!(log.message, "hi");
    assert_eq!(log.phase.as_deref(), Some("onRequest"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn console_lines_carry_call_site_positions() {
    let dir = temp_dir("console-pos");
    write(
        &dir,
        "log.interceptor.js",
        "export function onRequest(request) {\n    console.log(\"hello\");\n}\n",
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    set.on_request(sample_request()).await.expect("hook runs");
    let logs = set.take_logs();
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert_eq!(logs[0].message, "hello");
    assert_eq!(logs[0].phase.as_deref(), Some("onRequest"));
    assert!(
        logs[0]
            .file
            .as_deref()
            .unwrap_or_default()
            .ends_with("log.interceptor.js"),
        "{logs:?}"
    );
    assert_eq!(
        logs[0].line,
        Some(2),
        "console.log sits on line 2: {logs:?}"
    );
    assert!(logs[0].column.is_some(), "column attached: {logs:?}");

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Execution tracing
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn traces_capture_hook_lifecycle_when_enabled() {
    let dir = temp_dir("trace-ok");
    write(
        &dir,
        "traced.interceptor.js",
        r#"export function onRequest(request) {
            request.headers["X-Trace"] = "1";
        }"#,
    );
    let mut opts = options();
    opts.trace_scripts = true;
    let set = prepare_mock(&dir, &opts, Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    set.on_request(sample_request()).await.expect("hook runs");
    let traces = set.take_traces();
    assert_eq!(traces.len(), 3, "load + order + onRequest: {traces:?}");
    assert_eq!(traces[0].phase, "load");
    assert_eq!(traces[0].status, TraceStatus::Ok);
    assert_eq!(traces[0].elapsed_ms, None, "load has no per-file timer");
    assert_eq!(traces[1].phase, "order");
    assert!(traces[1].elapsed_ms.is_some(), "{traces:?}");
    let hook = &traces[2];
    assert_eq!(hook.phase, "onRequest");
    assert_eq!(hook.status, TraceStatus::Ok);
    assert!(
        hook.file
            .as_deref()
            .unwrap_or_default()
            .ends_with("traced.interceptor.js"),
        "{traces:?}"
    );
    assert!(hook.elapsed_ms.is_some(), "{traces:?}");
    let summary = hook.summary.as_ref().expect("produced-state summary");
    assert_eq!(summary.method.as_deref(), Some("GET"));
    assert_eq!(summary.url.as_deref(), Some("http://target.test/x"));
    assert_eq!(
        summary.headers, 2,
        "summary shows the hook's PRODUCED state (Accept + X-Trace)"
    );
    assert_eq!(summary.body_bytes, 0, "empty body");
    // Drained once — the next read is empty (same semantics as logs).
    assert!(set.take_traces().is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn traces_stay_empty_when_disabled() {
    let dir = temp_dir("trace-off");
    write(
        &dir,
        "plain.interceptor.js",
        r#"export function onRequest(request) {
            request.headers["X-A"] = "b";
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    set.on_request(sample_request()).await.expect("hook runs");
    assert!(
        set.take_traces().is_empty(),
        "no tracing without trace_scripts"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_hook_traces_received_state() {
    let dir = temp_dir("trace-err");
    write(
        &dir,
        "boom.interceptor.js",
        r#"export function onRequest() {
            throw new Error("kaboom");
        }"#,
    );
    let mut opts = options();
    opts.trace_scripts = true;
    let set = prepare_mock(&dir, &opts, Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    set.on_request(sample_request())
        .await
        .expect_err("throw blocks");
    let traces = set.take_traces();
    let hook = traces
        .iter()
        .find(|trace| trace.phase == "onRequest")
        .expect("hook trace survives the failure");
    assert_eq!(hook.status, TraceStatus::Error);
    assert!(hook.elapsed_ms.is_some(), "{traces:?}");
    let summary = hook.summary.as_ref().expect("received-state summary");
    assert_eq!(
        summary.method.as_deref(),
        Some("GET"),
        "error summaries snapshot what the hook received"
    );
    assert_eq!(
        traces.iter().filter(|trace| trace.phase == "load").count(),
        1,
        "load succeeded before the failure: {traces:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// RunReport: failures keep the failed phase's buffered output
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_run_keeps_pending_console_lines() {
    let dir = temp_dir("fail-logs");
    write(
        &dir,
        "bad.interceptor.js",
        "export function onRequest() {\n    console.log(\"before the throw\");\n    throw new Error(\"boom\");\n}\n",
    );
    let mut opts = options();
    opts.trace_scripts = true;
    let path = dir.join("api.http");
    let report =
        crate::run_str("GET http://target.test/\n", &path, None, None, &opts).await;

    let error = report.error.expect("interceptor failure");
    let text = error.to_string();
    assert!(text.contains("boom"), "{text}");
    let HttpcError::Interceptor { phase, position, .. } = &error else {
        panic!("interceptor variant: {error:?}");
    };
    assert_eq!(phase.as_deref(), Some("onRequest"));
    assert_eq!(
        position.map(|p| p.line),
        Some(3),
        "throw sits on line 3"
    );
    assert!(report.results.is_empty(), "no result for a failed run");
    assert_eq!(
        report.pending_logs.len(),
        1,
        "{:?}",
        report.pending_logs
    );
    assert_eq!(report.pending_logs[0].message, "before the throw");
    assert!(
        report.pending_traces.iter().any(|t| t.phase == "onRequest"),
        "failed hook trace rides along: {:?}",
        report.pending_traces
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Script preview: standalone runs with no request under test
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preview_runs_hooks_without_sending_the_request() {
    let dir = temp_dir("preview-ok");
    let script = write(
        &dir,
        "p.interceptor.js",
        "export function order() { return 7; }\nexport function onRequest(request) {\n    request.headers[\"X-Preview\"] = \"1\";\n}\n",
    );
    let report = crate::intercept::run_script_preview(
        &script,
        &crate::intercept::ScriptPreviewOptions::default(),
    )
    .await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let request = report.request_after.expect("request produced");
    assert_eq!(header(&request, "X-Preview"), Some("1"));
    assert_eq!(request.url, "https://example.com/", "synthetic default");
    assert!(
        report
            .traces
            .iter()
            .any(|t| t.phase == "onRequest" && t.status == TraceStatus::Ok),
        "traces always on for previews: {:?}",
        report.traces
    );
    assert!(report.response_after.is_none(), "synthetic response off");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preview_failure_carries_structured_error_and_logs() {
    let dir = temp_dir("preview-err");
    let script = write(
        &dir,
        "bad.interceptor.js",
        "export function onRequest() {\n    console.log(\"side effect\");\n    throw new Error(\"preview-boom\");\n}\n",
    );
    let report = crate::intercept::run_script_preview(
        &script,
        &crate::intercept::ScriptPreviewOptions::default(),
    )
    .await;
    let error = report.error.expect("failure");
    assert_eq!(error.kind, "interceptor");
    assert_eq!(error.phase.as_deref(), Some("onRequest"));
    let position = error.position.expect("position");
    assert_eq!(position.line, 3, "throw sits on line 3");
    assert!(!error.stack.is_empty(), "stack parsed: {:?}", error.stack);
    assert_eq!(report.logs.len(), 1, "{:?}", report.logs);
    assert_eq!(report.logs[0].message, "side effect");
    assert!(report.request_after.is_none(), "failed phase produced none");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preview_runs_on_response_with_synthetic_200() {
    let dir = temp_dir("preview-res");
    let script = write(
        &dir,
        "r.interceptor.js",
        "export function onResponse(response) {\n    response.headers[\"X-Seen\"] = String(response.status);\n}\n",
    );
    let report = crate::intercept::run_script_preview(
        &script,
        &crate::intercept::ScriptPreviewOptions {
            synthetic_response: true,
            ..Default::default()
        },
    )
    .await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let response = report.response_after.expect("synthetic response ran");
    assert_eq!(response.status, 200);
    assert!(
        response
            .headers
            .iter()
            .any(|(key, value)| key.eq_ignore_ascii_case("x-seen") && value == "200"),
        "hook saw the synthetic status: {:?}",
        response.headers
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preview_run_request_obeys_file_access_policy() {
    // A preview is still request-controlled content: nested
    // `runRequest` targets must be parsed under the caller's policy,
    // not the unrestricted core default.
    let dir = temp_dir("preview-policy");
    let allowed = dir.join("workspace");
    std::fs::create_dir_all(&allowed).unwrap();
    write(&dir, "outside.txt", "secret");
    write(
        &allowed,
        "nested.http",
        "### read\nGET https://example.com/\n\n< ../outside.txt\n",
    );
    let script = write(
        &allowed,
        "preview.interceptor.js",
        "export async function onRequest(request) {\n    await runRequest(\"nested.http\", \"read\");\n}\n",
    );
    let report = crate::intercept::run_script_preview(
        &script,
        &crate::intercept::ScriptPreviewOptions {
            file_access: Some(crate::FileAccessPolicy {
                read_roots: vec![allowed.clone()],
                write_roots: vec![allowed.clone()],
            }),
            ..Default::default()
        },
    )
    .await;
    let error = report.error.expect("the outside reference must fail");
    assert_eq!(error.kind, "interceptor");
    assert!(
        error.message.contains("outside the workspace"),
        "{}",
        error.message
    );

    let _ = std::fs::remove_dir_all(&dir);
}
