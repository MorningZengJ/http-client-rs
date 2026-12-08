//! In-script host functions: fetch, runRequest, resendRequest, and
//! console logging (against local loopback servers).

use super::*;
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fetch_global_resolves_and_rejects_as_promised() {
    let dir = TempDir::new("fetchok");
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
    let dir = TempDir::new("fetchfail");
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
    let dir = TempDir::new("runreq");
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
    let dir = TempDir::new("runrel");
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
    assert_eq!(
        header(&out, "X-Abs"),
        Some("200"),
        "absolute path passes through"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_request_missing_file_blocks() {
    let dir = TempDir::new("runmiss");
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
    let dir = TempDir::new("runnoreq");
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
    let dir = TempDir::new("runvar");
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
    let dir = TempDir::new("runsel");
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
    assert!(text.contains("second argument must be a string"), "{text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_request_skips_target_interceptors_and_side_effects() {
    let server = TestServer::spawn();
    let dir = TempDir::new("runevil");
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
    let dir = TempDir::new("runchain");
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
    let report = crate::chain::run_all(&path, &local_options()).await;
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
    let dir = TempDir::new("runheaders");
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
    let report = crate::chain::run_all(&path, &local_options()).await;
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
    let dir = TempDir::new("runnoheaders");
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
    let report = crate::chain::run_all(&path, &local_options()).await;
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
    let dir = TempDir::new("console");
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
    let dir = TempDir::new("runlog");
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
    let result =
        expect_run(crate::chain::run_str(&content, &path, None, None, &local_options()).await);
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
    let dir = TempDir::new("resend-obj");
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
    let dir = TempDir::new("resend-retry");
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
    let result =
        expect_run(crate::chain::run_str(&content, &path, None, None, &local_options()).await);
    assert_eq!(result.response.status, 200, "{:?}", result.response);
    assert!(
        result.response.body_text().contains("ok"),
        "retried body is final"
    );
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
    let dir1 = TempDir::new("resend-bad-shape");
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

    let dir2 = TempDir::new("resend-non-object");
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
    let dir = TempDir::new("console-pos");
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
