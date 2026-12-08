use std::sync::{Arc, RwLock};

use crate::exec;
use crate::exec::ExecResponse;
use crate::parser::{ExtractRule, HttpRequest, SaveTarget};
use crate::{FileAccessPolicy, ScriptGlobals, display_chain};

use super::*;
use crate::test_support::TempDir;

fn response_with(body: &str, headers: &[(&str, &str)]) -> ExecResponse {
    ExecResponse {
        status: 200,
        reason: "OK".into(),
        url: "http://a/".into(),
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body: body.as_bytes().to_vec(),
        elapsed: std::time::Duration::from_millis(1),
    }
}

#[derive(Default)]
struct StreamObserverData {
    opened: std::sync::Mutex<Vec<crate::text_stream::StreamInfo>>,
    events: std::sync::Mutex<Vec<crate::text_stream::StreamEvent>>,
    handles: std::sync::Mutex<Vec<crate::text_stream::StreamHandle>>,
}

/// Minimal observer used by the live-panel tests. Cloning shares the
/// recordings so the run options and the assertions see one buffer.
#[derive(Default, Clone)]
struct TestStreamObserver(std::sync::Arc<StreamObserverData>);

impl crate::text_stream::StreamObserver for TestStreamObserver {
    fn opened(&self, info: &crate::text_stream::StreamInfo) {
        self.0
            .opened
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(info.clone());
    }

    fn attach(&self, handle: crate::text_stream::StreamHandle) {
        self.0
            .handles
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(handle);
    }

    fn event(&self, event: crate::text_stream::StreamEvent) {
        self.0
            .events
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(event);
    }
}

impl TestStreamObserver {
    fn events(&self) -> Vec<crate::text_stream::StreamEvent> {
        self.0
            .events
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    fn close_handles(&self) {
        for handle in self
            .0
            .handles
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .iter()
        {
            handle.close();
        }
    }
}

async fn wait_for_stream_closed(observer: &TestStreamObserver) {
    for _ in 0..100 {
        if observer
            .events()
            .iter()
            .any(|event| matches!(event, crate::text_stream::StreamEvent::Closed { .. }))
        {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("stream did not report Closed");
}

#[test]
fn evaluate_json_header_and_body_sources() {
    let response = response_with(
        r#"{"data":{"token":"abc","items":[{"id":7}]}}"#,
        &[("X-Request-Id", "r-1")],
    );
    assert_eq!(
        evaluate_source("json.data.token", &response).unwrap(),
        "abc"
    );
    assert_eq!(
        evaluate_source("json.data.items.0.id", &response).unwrap(),
        "7"
    );
    assert_eq!(
        evaluate_source("header.X-Request-Id", &response).unwrap(),
        "r-1"
    );
    assert!(
        evaluate_source("body", &response)
            .unwrap()
            .contains("token")
    );
}

#[test]
fn evaluate_xpath_source() {
    let response = response_with(
        "<root><item id=\"1\">A</item><item id=\"2\">B</item></root>",
        &[],
    );
    assert_eq!(evaluate_source("xpath.//item", &response).unwrap(), "A");
    assert_eq!(
        evaluate_source("xpath.count(//item)", &response).unwrap(),
        "2"
    );
    assert_eq!(
        evaluate_source("xpath.string(//item[2]/@id)", &response).unwrap(),
        "2"
    );

    let error = evaluate_source("xpath.//missing", &response).unwrap_err();
    assert!(error.contains("matched no nodes"), "{error}");

    let non_xml = response_with("{}", &[]);
    let error = evaluate_source("xpath.//item", &non_xml).unwrap_err();
    assert!(error.contains("not well-formed XML"), "{error}");
}

#[test]
fn response_view_decodes_and_parses_once() {
    let response = response_with(r#"{"a":1}"#, &[]);
    let view = ResponseView::new(&response);
    assert!(
        std::ptr::eq(view.text(), view.text()),
        "the text view is computed once"
    );
    let first = view.json().unwrap() as *const serde_json::Value;
    let second = view.json().unwrap() as *const serde_json::Value;
    assert!(std::ptr::eq(first, second), "JSON is parsed once");
}

#[test]
fn evaluate_source_errors_are_specific() {
    let response = response_with("not-json", &[]);
    assert!(
        evaluate_source("json.a", &response)
            .unwrap_err()
            .contains("not JSON")
    );
    let json = response_with("{}", &[]);
    assert!(
        evaluate_source("json.missing", &json)
            .unwrap_err()
            .contains("no field")
    );
    assert!(
        evaluate_source("header.X-Nope", &json)
            .unwrap_err()
            .contains("no header")
    );
    assert!(
        evaluate_source("cookie.x", &json)
            .unwrap_err()
            .contains("must be")
    );
}

#[test]
fn vars_provider_reads_live_chain_state() {
    let chain = Arc::new(RwLock::new(ChainState {
        environment: None,
        env_vars: VarMap::from([("a".to_string(), "1".to_string())]),
        session: Session::default(),
        file_vars: VarMap::new(),
    }));
    let options = RunOptions::default();
    let globals = Arc::new(RwLock::new(ScriptGlobals::default()));
    let provider = vars_provider(&chain, &options, &globals);
    assert_eq!(provider().get("a").map(String::as_str), Some("1"));

    // Writes between hook calls (e.g. `run_all` extracts) are
    // visible to the next provider invocation — no stale snapshot.
    chain
        .write()
        .unwrap()
        .env_vars
        .insert("b".to_string(), "2".to_string());
    let vars = provider();
    assert_eq!(vars.get("b").map(String::as_str), Some("2"));
    assert_eq!(vars.get("a").map(String::as_str), Some("1"));
}

#[test]
fn chain_variable_precedence() {
    let mut session = Session::default();
    session.update(
        "",
        &VarMap::from([
            ("from-session".to_string(), "s".to_string()),
            ("shadowed".to_string(), "session".to_string()),
        ]),
    );
    let chain = ChainState {
        environment: None,
        env_vars: VarMap::from([
            ("from-env".to_string(), "e".to_string()),
            ("shadowed".to_string(), "env".to_string()),
        ]),
        session,
        file_vars: VarMap::from([("from-file".to_string(), "f".to_string())]),
    };
    let options = RunOptions {
        cli_vars: VarMap::from([("shadowed".to_string(), "cli".to_string())]),
        ..Default::default()
    };
    let vars = chain.vars_for_with_globals(&options, &VarMap::new());
    assert_eq!(vars.get("from-env").map(String::as_str), Some("e"));
    assert_eq!(vars.get("from-session").map(String::as_str), Some("s"));
    assert_eq!(vars.get("from-file").map(String::as_str), Some("f"));
    assert_eq!(vars.get("shadowed").map(String::as_str), Some("cli"));
    assert_eq!(
        vars.get("$historyFolder").map(String::as_str),
        Some(".httpc-history")
    );
    // CLI can override even $historyFolder.
    let options = RunOptions {
        cli_vars: VarMap::from([("$historyFolder".to_string(), "h".to_string())]),
        ..Default::default()
    };
    assert_eq!(
        chain
            .vars_for_with_globals(&options, &VarMap::new())
            .get("$historyFolder")
            .map(String::as_str),
        Some("h")
    );
}

#[tokio::test]
async fn save_targets_write_and_skip() {
    let dir = std::env::temp_dir().join(format!(
        "httpc-save-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let http_path = dir.join("t.http");
    let response = response_with("saved-body", &[]);

    let request = HttpRequest {
        name: None,
        method: "GET".into(),
        url: "http://a/".into(),
        headers: vec![],
        body: None,
        line: 1,
        flags: Default::default(),
        save_targets: vec![
            SaveTarget {
                path: "out/a.json".into(),
                force: false,
            },
            SaveTarget {
                path: "out/a.json".into(),
                force: false,
            }, // exists now
            SaveTarget {
                path: "out/a.json".into(),
                force: true,
            }, // overwrite
        ],
        extract: vec![],
        version: None,
        timeout: None,
        connection_timeout: None,
        proxy: None,
        pre_scripts: Vec::new(),
        response_scripts: Vec::new(),
    };

    let saved = save_targets(&request, &http_path, &response, None)
        .await
        .unwrap();
    assert!(saved[0].written);
    assert!(!saved[1].written, ">> must not overwrite");
    assert!(saved[2].written, ">>! must overwrite");
    let content = std::fs::read_to_string(dir.join("out/a.json")).unwrap();
    assert_eq!(content, "saved-body");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn save_targets_outside_the_access_policy_are_rejected() {
    let root = TempDir::new("save-policy-root");
    let outside = TempDir::new("save-policy-outside");
    let http_path = root.join("t.http");
    let target = outside.join("leak.txt");
    let response = response_with("secret", &[]);
    let request = HttpRequest {
        name: None,
        method: "GET".into(),
        url: "http://a/".into(),
        headers: vec![],
        body: None,
        line: 1,
        flags: Default::default(),
        save_targets: vec![SaveTarget {
            path: target.to_string_lossy().into_owned(),
            force: true,
        }],
        extract: vec![],
        version: None,
        timeout: None,
        connection_timeout: None,
        proxy: None,
        pre_scripts: Vec::new(),
        response_scripts: Vec::new(),
    };
    let policy = FileAccessPolicy {
        read_roots: vec![root.path().to_path_buf()],
        write_roots: vec![root.path().to_path_buf()],
    };

    match save_targets(&request, &http_path, &response, Some(&policy)).await {
        Err(HttpcError::FileAccessDenied { action, .. }) => {
            assert_eq!(action, "write");
        }
        other => panic!("expected a policy error, got {other:?}"),
    }
    assert!(!target.exists(), "nothing may be written outside the roots");

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&outside);
}

/// `YYYY-MM-DDTHHMMSS.<status>.<ext>` with digits only before the
/// status segment (local wall clock, e.g. `2026-11-25T170253.200.json`).
fn assert_auto_name(name: &str, status: &str, ext: &str) {
    let stem = name
        .strip_suffix(ext)
        .unwrap_or_else(|| panic!("ext: {name}"));
    let (stamp, got_status) = stem
        .rsplit_once('.')
        .unwrap_or_else(|| panic!("status dot: {name}"));
    assert_eq!(got_status, status, "status in {name}");
    assert_eq!(stamp.len(), 17, "timestamp shape: {name}");
    let bytes = stamp.as_bytes();
    assert!(
        bytes[..4].iter().all(u8::is_ascii_digit)
            && bytes[4] == b'-'
            && bytes[5..7].iter().all(u8::is_ascii_digit)
            && bytes[7] == b'-'
            && bytes[8..10].iter().all(u8::is_ascii_digit)
            && bytes[10] == b'T'
            && bytes[11..].iter().all(u8::is_ascii_digit),
        "timestamp shape: {name}"
    );
}

#[tokio::test]
async fn auto_save_body_writes_local_timestamped_file() {
    let dir = std::env::temp_dir().join(format!(
        "httpc-auto-save-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let http_path = dir.join("t.http");
    let response = response_with(
        r#"{"ok":true}"#,
        &[("Content-Type", "application/json; charset=utf-8")],
    );

    let saved = auto_save_body(&http_path, &response, None).await.unwrap();
    assert!(saved.written);
    assert_eq!(saved.path.parent(), Some(dir.as_path()));
    assert_auto_name(
        &saved.path.file_name().unwrap().to_string_lossy(),
        "200",
        ".json",
    );
    assert_eq!(std::fs::read(&saved.path).unwrap(), response.body);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn auto_save_body_creates_configured_output_dir() {
    let dir = std::env::temp_dir().join(format!(
        "httpc-auto-save-dir-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let http_path = dir.join("t.http");
    let output = dir.join("nested").join("out");
    let response = response_with("body", &[("Content-Type", "text/plain")]);

    let saved = auto_save_body(&http_path, &response, Some(&output))
        .await
        .unwrap();
    assert_eq!(saved.path.parent(), Some(output.as_path()));
    assert!(output.is_dir(), "missing output directory is created");
    assert_eq!(std::fs::read_to_string(&saved.path).unwrap(), "body");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn auto_save_body_reports_write_errors() {
    let dir = std::env::temp_dir().join(format!(
        "httpc-auto-save-error-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let http_path = dir.join("t.http");
    // A file where a directory is expected makes create_dir_all fail.
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, "not a directory").unwrap();
    let response = response_with("body", &[("Content-Type", "text/plain")]);

    let error = auto_save_body(&http_path, &response, Some(&blocker))
        .await
        .unwrap_err();
    let text = display_chain(&error);
    assert!(text.contains("failed to write"), "{text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn extension_for_maps_content_types() {
    for (value, want) in [
        (Some("application/json"), "json"),
        (Some("Application/JSON"), "json"),
        (Some("application/json; charset=utf-8"), "json"),
        (Some("application/problem+json"), "json"),
        (Some("text/html; charset=utf-8"), "html"),
        (Some("application/xhtml+xml"), "html"),
        (Some("application/xml"), "xml"),
        (Some("text/xml"), "xml"),
        (Some("application/atom+xml"), "xml"),
        (Some("image/png"), "txt"),
        (Some("text/plain"), "txt"),
        (None, "txt"),
    ] {
        assert_eq!(extension_for(value), want, "{value:?}");
    }
}

#[tokio::test]
async fn auto_save_body_overwrites_same_second() {
    let dir = std::env::temp_dir().join(format!(
        "httpc-auto-overwrite-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let http_path = dir.join("t.http");
    let first = response_with("first", &[("Content-Type", "application/json")]);
    let second = response_with("second", &[("Content-Type", "application/json")]);

    let a = auto_save_body(&http_path, &first, None).await.unwrap();
    let b = auto_save_body(&http_path, &second, None).await.unwrap();
    // Same-second runs collide on one path and overwrite; only a wall
    // clock tick between the calls yields two files.
    assert_eq!(std::fs::read_to_string(&b.path).unwrap(), "second");
    if a.path == b.path {
        assert_eq!(std::fs::read_to_string(&a.path).unwrap(), "second");
    } else {
        assert_eq!(std::fs::read_to_string(&a.path).unwrap(), "first");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn run_all_persists_extractions_in_one_session_write() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind session server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        for body in [r#"{"token":"t1"}"#, r#"{"token":"t2"}"#] {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("batch-session");
    let http_path = dir.join("s.http");
    let content = format!(
        "GET http://127.0.0.1:{port}/a\n\
             > token = json.token\n\
             \n\
             ### second\n\
             GET http://127.0.0.1:{port}/b?t={{{{token}}}}\n\
             > second = json.token\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let before = crate::session::session_write_count(&http_path);
    let report = run_all_str(&content, &http_path, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.results.len(), 2);
    // The second request sees the first extraction without a disk write.
    assert_eq!(
        report.results[1].request.url,
        format!("http://127.0.0.1:{port}/b?t=t1")
    );
    assert_eq!(
        crate::session::session_write_count(&http_path) - before,
        1,
        "one session flush for the whole run"
    );
    let session = crate::session::Session::load(&http_path).unwrap();
    assert_eq!(
        session.values("").get("token").map(String::as_str),
        Some("t1")
    );
    assert_eq!(
        session.values("").get("second").map(String::as_str),
        Some("t2")
    );
    let _ = handle.join();
}

#[test]
fn extract_rules_flow_into_session() {
    let dir = std::env::temp_dir().join(format!(
        "httpc-chain-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let http_path = dir.join("t.http");

    let mut chain = ChainState {
        environment: Some("dev".into()),
        env_vars: VarMap::new(),
        session: Session::default(),
        file_vars: VarMap::new(),
    };
    let request = HttpRequest {
        name: None,
        method: "GET".into(),
        url: "http://a/".into(),
        headers: vec![],
        body: None,
        line: 1,
        flags: Default::default(),
        save_targets: vec![],
        extract: vec![ExtractRule {
            name: "token".into(),
            source: "json.data.token".into(),
        }],
        version: None,
        timeout: None,
        connection_timeout: None,
        proxy: None,
        pre_scripts: Vec::new(),
        response_scripts: Vec::new(),
    };
    let response = response_with(r#"{"data":{"token":"t-123"}}"#, &[]);
    let updates = chain.extract_updates(&request, &response).unwrap();
    let session = Session::update_and_save(&http_path, &chain.session_key(), &updates).unwrap();
    chain.session = session;

    let reloaded = Session::load(&http_path).unwrap();
    assert_eq!(
        reloaded.values("dev").get("token").map(String::as_str),
        Some("t-123")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// Minimal loopback server for the cookie-jar test: `/set-token` and
/// `/set-other` answer with a `Set-Cookie`, every other path echoes
/// the request's `Cookie` header (empty when there is none).
struct CookieServer {
    port: u16,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl CookieServer {
    fn spawn() -> Self {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind cookie server");
        let port = listener.local_addr().expect("local addr").port();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut read = Vec::new();
                let mut buf = [0u8; 8192];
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
                let cookie = text
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("cookie")
                            .then(|| value.trim().to_string())
                    })
                    .unwrap_or_default();
                let (set_cookie, body) = match path.as_str() {
                    "/set-token" => ("Set-Cookie: token=abc; Path=/\r\n", String::new()),
                    "/set-other" => ("Set-Cookie: other=1; Path=/\r\n", String::new()),
                    _ => ("", cookie),
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\n{set_cookie}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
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

impl Drop for CookieServer {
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

#[tokio::test]
async fn response_script_can_query_and_mutate_html_dom() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind html server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = "<!doctype html><html><head><title>T</title></head><body>\
                            <p class=\"a\" id=\"x\">A &amp; B</p><span id=\"y\">&lt;tag&gt;</span>\
                            </body></html>";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("html-dom-scripts");
    let http_path = dir.join("s.http");
    let content = format!(
        "GET http://127.0.0.1:{port}/html\n\
             > {{%\n\
             const doc = response.body;\n\
             client.test(\"html-root\", () => client.assert(doc.documentElement.tagName === \"HTML\"));\n\
             client.test(\"html-body\", () => client.assert(doc.body !== null));\n\
             client.test(\"html-query\", () => client.assert(doc.getElementsByTagName(\"p\").length === 1));\n\
             client.test(\"html-case\", () => client.assert(doc.getElementsByTagName(\"P\").length === 1));\n\
             client.test(\"html-text\", () => client.assert(doc.getElementsByTagName(\"p\")[0].textContent === \"A & B\"));\n\
             client.test(\"html-entity\", () => client.assert(doc.getElementById(\"y\").textContent === \"<tag>\"));\n\
             const created = doc.createElement(\"div\");\n\
             created.setAttribute(\"CLASS\", \"new\");\n\
             created.textContent = \"C\";\n\
             doc.body.appendChild(created);\n\
             client.test(\"html-mutate\", () => client.assert(doc.getElementsByClassName(\"new\").length === 1));\n\
             const parsed = new DOMParser().parseFromString(\"<p>Hello</p>\", \"text/html\");\n\
             client.test(\"html-parser\", () => client.assert(parsed.body.firstChild.tagName === \"P\" && parsed.body.firstChild.textContent === \"Hello\"));\n\
             %}}\n"
    );
    let store = Arc::new(RwLock::new(ScriptGlobals::default()));
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        script_globals: Some(Arc::clone(&store)),
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 8, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test]
async fn response_script_can_query_and_mutate_xml_dom() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind xml server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = r#"<root><item id="1">A</item><item id="2">B</item></root>"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("dom-scripts");
    let http_path = dir.join("s.http");
    let content = format!(
        "GET http://127.0.0.1:{port}/xml\n\
             > {{%\n\
             const doc = response.body;\n\
             client.test(\"dom-query\", () => client.assert(doc.getElementsByTagName(\"item\").length === 3));\n\
             client.test(\"dom-attr\", () => client.assert(doc.getElementsByTagName(\"item\")[1].getAttribute(\"id\") === \"2\"));\n\
             client.test(\"dom-text\", () => client.assert(doc.documentElement.textContent === \"ABC\"));\n\
             client.test(\"dom-first\", () => client.assert(doc.documentElement.firstChild.nodeName === \"item\"));\n\
             client.test(\"dom-by-id\", () => client.assert(doc.getElementById(\"2\").textContent === \"B\"));\n\
             const created = doc.createElement(\"item\");\n\
             created.setAttribute(\"id\", \"3\");\n\
             created.textContent = \"C\";\n\
             doc.documentElement.appendChild(created);\n\
             client.test(\"dom-mutate\", () => client.assert(doc.getElementsByTagName(\"item\").length === 3));\n\
             client.test(\"dom-clone\", () => {{ const clone = doc.documentElement.cloneNode(true); client.assert(clone.getElementsByTagName(\"item\").length === 3); }});\n\
             const parsed = new DOMParser().parseFromString(\"<root><x>y</x></root>\", \"application/xml\");\n\
             client.test(\"dom-parser\", () => client.assert(parsed.documentElement.firstChild.textContent === \"y\"));\n\
             client.global.set(\"domCount\", String(doc.getElementsByTagName(\"item\").length));\n\
             client.log(\"cdp-dom=\" + doc.getElementsByTagName(\"item\").length);\n\
             %}}\n"
    );
    let store = Arc::new(RwLock::new(ScriptGlobals::default()));
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        script_globals: Some(Arc::clone(&store)),
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 8, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    assert!(
        result.logs.iter().any(|log| log.message == "cdp-dom=3"),
        "{:?}",
        result.logs
    );
    assert_eq!(
        store
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .variables
            .get("domCount")
            .map(String::as_str),
        Some("3")
    );
    let _ = handle.join();
}

#[tokio::test]
async fn response_script_can_use_crypto_and_jwt() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind crypto server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = "{\"ok\":true}";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("crypto-scripts");
    let http_path = dir.join("c.http");
    let content = format!(
        "GET http://127.0.0.1:{port}/crypto\n\
             > {{%\n\
             const hash = crypto.sha256().updateWithText(\"abc\").digest();\n\
             client.test(\"sha256\", () => client.assert(hash.toHex() === \"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\"));\n\
             client.test(\"sha256-b64\", () => client.assert(hash.toBase64() === \"ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=\"));\n\
             const hmac = crypto.hmac.sha256().withTextSecret(\"key\").updateWithText(\"The quick brown fox jumps over the lazy dog\").digest().toHex();\n\
             client.test(\"hmac\", () => client.assert(hmac === \"f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8\"));\n\
             const token = jwt.sign({{ sub: \"1\", aud: \"api\" }}, \"secret\", {{ algorithm: \"HS256\" }});\n\
             const payload = jwt.verify(token, \"secret\", {{ algorithm: \"HS256\", audience: \"api\" }});\n\
             client.test(\"jwt\", () => client.assert(payload.sub === \"1\"));\n\
             client.test(\"jwt-decode\", () => client.assert(jwt.decode(token).payload.sub === \"1\"));\n\
             const digest = crypto.subtle.digest(\"SHA-256\", string2byteArray(\"abc\"));\n\
             client.test(\"subtle-digest\", () => client.assert(new Uint8Array(digest).length === 32));\n\
             client.test(\"utf8\", () => client.assert(string2byteArray(\"é\").length === 2));\n\
             const pair = crypto.subtle.generateKey({{ name: \"ECDSA\", namedCurve: \"P-256\" }}, true, [\"sign\", \"verify\"]);\n\
             const signature = crypto.subtle.sign({{ name: \"ECDSA\", hash: \"SHA-256\" }}, pair.privateKey, string2byteArray(\"hello\"));\n\
             client.test(\"ecdsa\", () => client.assert(crypto.subtle.verify({{ name: \"ECDSA\", hash: \"SHA-256\" }}, pair.publicKey, signature, string2byteArray(\"hello\")) === true));\n\
             const exported = crypto.subtle.exportKey(\"spki\", pair.publicKey);\n\
             client.test(\"export\", () => client.assert(exported instanceof ArrayBuffer && exported.byteLength > 0));\n\
             const jwk = crypto.subtle.exportKey(\"jwk\", pair.privateKey);\n\
             client.test(\"jwk-export\", () => client.assert(jwk.kty === \"EC\" && jwk.crv === \"P-256\" && typeof jwk.d === \"string\"));\n\
             const jwkKey = crypto.subtle.importKey(\"jwk\", jwk, {{ name: \"ECDSA\", namedCurve: \"P-256\" }}, true, [\"sign\"]);\n\
             const jwkSignature = crypto.subtle.sign({{ name: \"ECDSA\", hash: \"SHA-256\" }}, jwkKey, string2byteArray(\"jwk\"));\n\
             client.test(\"jwk-import\", () => client.assert(crypto.subtle.verify({{ name: \"ECDSA\", hash: \"SHA-256\" }}, pair.publicKey, jwkSignature, string2byteArray(\"jwk\")) === true));\n\
             const wrapPair = crypto.subtle.generateKey({{ name: \"RSA-OAEP\", modulusLength: 2048, hash: \"SHA-256\" }}, true, [\"encrypt\", \"decrypt\"]);\n\
             const hmacKey = crypto.subtle.generateKey({{ name: \"HMAC\", hash: \"SHA-256\", length: 256 }}, true, [\"sign\", \"verify\"]);\n\
             const wrapped = crypto.subtle.wrapKey(\"raw\", hmacKey, wrapPair.publicKey, {{ name: \"RSA-OAEP\" }});\n\
             const unwrapped = crypto.subtle.unwrapKey(\"raw\", wrapped, wrapPair.privateKey, {{ name: \"RSA-OAEP\" }}, {{ name: \"HMAC\", hash: \"SHA-256\" }}, true, [\"sign\", \"verify\"]);\n\
             const sameBytes = (a, b) => {{ const x = new Uint8Array(a), y = new Uint8Array(b); return x.length === y.length && x.every((value, index) => value === y[index]); }};\n\
             client.test(\"wrap-unwrap\", () => client.assert(sameBytes(crypto.subtle.sign({{ name: \"HMAC\" }}, hmacKey, string2byteArray(\"wrap\")), crypto.subtle.sign({{ name: \"HMAC\" }}, unwrapped, string2byteArray(\"wrap\")))));\n\
             const random = new Uint8Array(8);\n\
             crypto.getRandomValues(random);\n\
             client.test(\"random\", () => client.assert(random.length === 8));\n\
             %}}\n"
    );
    let store = Arc::new(RwLock::new(ScriptGlobals::default()));
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        script_globals: Some(Arc::clone(&store)),
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 13, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test]
async fn inline_script_can_dynamically_import_local_module() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind import server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let response = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("dynamic-import");
    std::fs::write(
        dir.join("helper.js"),
        "export const answer = 42;\nexport const greet = (name) => `hi ${name}`;\n",
    )
    .expect("write helper module");
    let http_path = dir.join("i.http");
    let content = format!(
        "GET http://127.0.0.1:{port}/import\n\
             > {{%\n\
             const helper = await import(\"./helper.js\");\n\
             client.test(\"dynamic-import\", () => client.assert(helper.answer === 42));\n\
             client.test(\"dynamic-export\", () => client.assert(helper.greet(\"httpc\") === \"hi httpc\"));\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 2, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test]
async fn shell_execution_is_off_by_default() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind shell server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let response = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("shell-disabled");
    let http_path = dir.http_path();
    let content = format!(
        "GET http://127.0.0.1:{port}/shell\n\
             > {{%\n\
             try {{\n\
               execSync(\"echo should-not-run\");\n\
               client.test(\"disabled\", () => client.assert(false));\n\
             }} catch (error) {{\n\
               client.test(\"disabled\", () => client.assert(String(error.message).includes(\"disabled\")));\n\
             }}\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 1, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test]
async fn response_script_can_stream_sse_lines() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind sse server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            );
            let _ = stream.write_all(b"data: one\n\n");
            let _ = stream.flush();
            std::thread::sleep(std::time::Duration::from_millis(50));
            let _ = stream.write_all(b"data: two\n\n");
        }
    });

    let dir = TempDir::new("sse-scripts");
    let http_path = dir.http_path();
    let content = format!(
        "GET http://127.0.0.1:{port}/sse\n\
             > {{%\n\
             const lines = [];\n\
             let apiOk = false;\n\
             response.body.onEachLine((line, unsubscribe) => {{\n\
               apiOk = typeof unsubscribe === \"function\";\n\
               if (line !== \"\") lines.push(line);\n\
             }}, () => {{\n\
               client.test(\"sse-api\", () => client.assert(apiOk));\n\
               client.test(\"sse-count\", () => client.assert(lines.length === 2));\n\
               client.test(\"sse-first\", () => client.assert(lines[0] === \"data: one\"));\n\
               client.test(\"sse-last\", () => client.assert(lines[1] === \"data: two\"));\n\
             }});\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 4, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test]
async fn observer_sees_sse_messages_without_a_response_script() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind sse server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            );
            let _ = stream.write_all(b"data: one\n\n");
            let _ = stream.flush();
            std::thread::sleep(std::time::Duration::from_millis(30));
            let _ = stream.write_all(b"data: two\n\n");
        }
    });

    let dir = TempDir::new("sse-observer");
    let http_path = dir.http_path();
    let content = format!("GET http://127.0.0.1:{port}/sse\n");
    let observer = TestStreamObserver::default();
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        stream_observer: Some(crate::StreamObserverHandle::new(observer.clone())),
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    wait_for_stream_closed(&observer).await;
    observer.close_handles();

    let opened = observer
        .0
        .opened
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].kind, crate::text_stream::StreamKind::Sse);
    assert_eq!(opened[0].url, format!("http://127.0.0.1:{port}/sse"));

    let events = observer.events();
    let messages: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            crate::text_stream::StreamEvent::Message {
                direction: crate::text_stream::StreamDirection::Incoming,
                text,
                ..
            } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(messages, vec!["data: one", "data: two"]);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, crate::text_stream::StreamEvent::Closed { .. }))
    );
    let _ = handle.join();
}

#[tokio::test]
async fn response_script_can_stream_ndjson_lines() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ndjson server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n",
                );
            let _ = stream.write_all(b"{\"n\":1}\n");
            let _ = stream.flush();
            std::thread::sleep(std::time::Duration::from_millis(30));
            let _ = stream.write_all(b"{\"n\":2}\n");
        }
    });

    let dir = TempDir::new("ndjson-scripts");
    let http_path = dir.http_path();
    let content = format!(
        "GET http://127.0.0.1:{port}/ndjson\n\
             > {{%\n\
             const values = [];\n\
             response.body.onEachLine((line) => {{\n\
               if (typeof line === \"string\" && line.trim() === \"\") return;\n\
               const value = typeof line === \"string\" ? JSON.parse(line) : line;\n\
               values.push(value.n);\n\
             }}, () => {{\n\
               client.test(\"ndjson\", () => client.assert(values.length === 2 && values[0] === 1 && values[1] === 2));\n\
             }});\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 1, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test]
async fn stream_unsubscribe_stops_reading() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind sse server");
    let port = listener.local_addr().expect("local addr").port();
    // The server sends one line, then keeps the connection open for
    // two seconds. A working unsubscribe must finish well before that.
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            );
            let _ = stream.write_all(b"data: first\n\n");
            let _ = stream.flush();
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });

    let dir = TempDir::new("sse-unsubscribe");
    let http_path = dir.http_path();
    let content = format!(
        "GET http://127.0.0.1:{port}/sse\n\
             > {{%\n\
             const lines = [];\n\
             let subscription;\n\
             subscription = response.body.onEachLine((line) => {{\n\
               if (line !== \"\") lines.push(line);\n\
               if (subscription) subscription.unsubscribe();\n\
             }}, () => {{\n\
               client.test(\"unsubscribe\", () => client.assert(lines.length === 1));\n\
             }});\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let started = std::time::Instant::now();
    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    // The server keeps the connection open for two seconds; a working
    // unsubscribe must return well before that even when the test
    // binary is running many cases in parallel.
    assert!(
        started.elapsed() < std::time::Duration::from_millis(1500),
        "unsubscribe did not stop the stream: {:?}",
        started.elapsed()
    );
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 1, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn websocket_sends_blocks_and_receives_messages() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ws server");
    let port = listener.local_addr().expect("local addr").port();
    listener.set_nonblocking(true).expect("nonblocking");
    let handle = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("ws server runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).expect("tokio listener");
            let (stream, _) = listener.accept().await.expect("accept");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("ws handshake");
            while let Some(message) = socket.next().await {
                let Ok(Message::Text(text)) = message else {
                    break;
                };
                let reply = format!("echo: {}", text.as_str());
                if socket.send(Message::text(reply)).await.is_err() {
                    break;
                }
            }
        });
    });

    let dir = TempDir::new("websocket-scripts");
    let http_path = dir.http_path();
    let content = format!(
        "WEBSOCKET ws://127.0.0.1:{port}/ws\n\
             \n\
             hello\n\
             === wait-for-server\n\
             second\n\
             > {{%\n\
             const messages = [];\n\
             let subscription;\n\
             let apiOk = false;\n\
             subscription = response.body.onEachMessage((message, unsubscribe, output) => {{\n\
               apiOk = typeof unsubscribe === \"function\" && typeof output === \"function\";\n\
               messages.push(message);\n\
               if (messages.length === 1) output(\"third\");\n\
               if (messages.length === 3) unsubscribe();\n\
             }}, () => {{\n\
               client.test(\"ws-idea-api\", () => client.assert(apiOk));\n\
               client.test(\"ws-count\", () => client.assert(messages.length === 3));\n\
               client.test(\"ws-first\", () => client.assert(messages[0] === \"echo: hello\"));\n\
               client.test(\"ws-messages\", () => client.assert(messages.includes(\"echo: second\")));\n\
               client.test(\"ws-send\", () => client.assert(messages.includes(\"echo: third\")));\n\
             }});\n\
             %}}\n"
    );
    let observer = TestStreamObserver::default();
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        stream_observer: Some(crate::StreamObserverHandle::new(observer.clone())),
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.response.status, 101, "{:?}", result.response);
    assert_eq!(result.tests.len(), 5, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    wait_for_stream_closed(&observer).await;
    observer.close_handles();
    let events = observer.events();
    let pairs: Vec<(crate::text_stream::StreamDirection, &str)> = events
        .iter()
        .filter_map(|event| match event {
            crate::text_stream::StreamEvent::Message {
                direction, text, ..
            } => Some((*direction, text.as_str())),
            _ => None,
        })
        .collect();
    use crate::text_stream::StreamDirection;
    assert!(
        pairs.contains(&(StreamDirection::Outgoing, "hello")),
        "{pairs:?}"
    );
    assert!(
        pairs.contains(&(StreamDirection::Outgoing, "second")),
        "{pairs:?}"
    );
    assert!(
        pairs.contains(&(StreamDirection::Outgoing, "third")),
        "{pairs:?}"
    );
    assert!(
        pairs.contains(&(StreamDirection::Incoming, "echo: hello")),
        "{pairs:?}"
    );
    assert!(
        pairs.contains(&(StreamDirection::Incoming, "echo: third")),
        "{pairs:?}"
    );
    let _ = handle.join();
}

#[allow(clippy::result_large_err)] // tungstenite's handshake ErrorResponse is large
fn accept_graphql_subprotocol(
    _request: &tokio_tungstenite::tungstenite::handshake::server::Request,
    mut response: tokio_tungstenite::tungstenite::handshake::server::Response,
) -> std::result::Result<
    tokio_tungstenite::tungstenite::handshake::server::Response,
    tokio_tungstenite::tungstenite::handshake::server::ErrorResponse,
> {
    response.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        "graphql-transport-ws".parse().expect("subprotocol header"),
    );
    Ok(response)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn graphql_websocket_subscription_delivers_payloads() {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::json;
    use tokio_tungstenite::tungstenite::Message;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind graphql server");
    let port = listener.local_addr().expect("local addr").port();
    listener.set_nonblocking(true).expect("nonblocking");
    let handle = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("graphql server runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).expect("tokio listener");
            let (stream, _) = listener.accept().await.expect("accept");
            let mut socket =
                tokio_tungstenite::accept_hdr_async(stream, accept_graphql_subprotocol)
                    .await
                    .expect("ws handshake");
            while let Some(message) = socket.next().await {
                let Ok(Message::Text(text)) = message else {
                    break;
                };
                let value: serde_json::Value =
                    serde_json::from_str(text.as_str()).expect("client frame JSON");
                match value.get("type").and_then(|kind| kind.as_str()) {
                    Some("connection_init") => {
                        let ack = json!({ "type": "connection_ack" }).to_string();
                        let _ = socket.send(Message::text(ack)).await;
                    }
                    Some("subscribe") => {
                        let next = json!({
                            "id": "1",
                            "type": "next",
                            "payload": { "data": { "tick": 1 } },
                        })
                        .to_string();
                        let complete = json!({ "id": "1", "type": "complete" }).to_string();
                        let _ = socket.send(Message::text(next)).await;
                        let _ = socket.send(Message::text(complete)).await;
                        break;
                    }
                    _ => {}
                }
            }
        });
    });

    let dir = TempDir::new("graphql-ws-scripts");
    let http_path = dir.http_path();
    let content = format!(
        "GRAPHQL ws://127.0.0.1:{port}/graphql\n\
             \n\
             subscription {{ tick }}\n\
             > {{%\n\
             const messages = [];\n\
             response.body.onEachMessage((message) => {{\n\
               messages.push(typeof message === \"string\" ? JSON.parse(message) : message);\n\
             }}, () => {{\n\
               client.test(\"graphql-count\", () => client.assert(messages.length === 1));\n\
               client.test(\"graphql-data\", () => client.assert(messages[0].data.tick === 1));\n\
             }});\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 2, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test]
async fn graphql_http_is_normalized_to_post_json() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind graphql http");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 8192];
            let read = stream.read(&mut buf).unwrap_or(0);
            let text = String::from_utf8_lossy(&buf[..read]).into_owned();
            let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
            let response_body = serde_json::json!({
                    "method": text.lines().next().unwrap_or("").split_whitespace().next().unwrap_or(""),
                    "body": serde_json::from_str::<serde_json::Value>(&body).unwrap_or(serde_json::Value::Null),
                })
                .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("graphql-http-scripts");
    let http_path = dir.http_path();
    let content = format!(
        "GRAPHQL http://127.0.0.1:{port}/graphql\n\
             Content-Type: application/json\n\
             \n\
             query {{ ok }}\n\
             {{\n\
               \"name\": \"France\"\n\
             }}\n\
             > {{%\n\
             client.test(\"graphql-method\", () => client.assert(response.body.method === \"POST\"));\n\
             client.test(\"graphql-body\", () => client.assert(response.body.body.query === \"query {{ ok }}\"));\n\
             client.test(\"graphql-variables\", () => client.assert(response.body.body.variables.name === \"France\"));\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 3, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test]
async fn request_proxy_directive_overrides_the_run_proxy() {
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, Ordering};

    // A fake proxy that answers without forwarding, so the body proves
    // whether the request went through it.
    let proxy_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind proxy");
    let proxy_port = proxy_listener.local_addr().expect("proxy addr").port();
    let proxy_used = Arc::new(AtomicBool::new(false));
    let proxy_flag = Arc::clone(&proxy_used);
    let proxy_handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = proxy_listener.accept() {
            let mut buffer = [0u8; 4096];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]);
            if request.starts_with("GET http://") {
                proxy_flag.store(true, Ordering::SeqCst);
            }
            let body = "via proxy";
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        }
    });

    let target_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind target");
    let target_port = target_listener.local_addr().expect("target addr").port();
    let target_handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = target_listener.accept() {
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let body = "direct";
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        }
    });

    let dir = TempDir::new("request-proxy");
    let http_path = dir.http_path();
    let content = format!(
        "### proxied\n\
             # @proxy http://127.0.0.1:{proxy_port}\n\
             GET http://127.0.0.1:{target_port}/a\n\
             \n\
             ### direct\n\
             # @no-proxy\n\
             GET http://127.0.0.1:{target_port}/b\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Manual(format!("http://127.0.0.1:{proxy_port}")),
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_all_str(&content, &http_path, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.results.len(), 2, "{:?}", report.results);
    assert_eq!(report.results[0].response.body_text(), "via proxy");
    assert_eq!(report.results[1].response.body_text(), "direct");
    assert!(
        proxy_used.load(Ordering::SeqCst),
        "the proxied request did not use the proxy"
    );
    let _ = proxy_handle.join();
    let _ = target_handle.join();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn request_uses_an_https_proxy() {
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::TlsAcceptor;

    let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
        .expect("self-signed certificate");
    let cert_der = certified.cert.der().clone();
    let key_der = rustls::pki_types::PrivateKeyDer::from(certified.signing_key);
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der)
        .expect("server certificate");
    let acceptor = TlsAcceptor::from(Arc::new(config));

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind https proxy");
    let port = listener.local_addr().expect("proxy addr").port();
    listener.set_nonblocking(true).expect("nonblocking");
    let handle = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("proxy runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).expect("listener");
            let (stream, _) = listener.accept().await.expect("accept");
            let mut tls = acceptor.accept(stream).await.expect("proxy TLS handshake");
            let mut buffer = [0u8; 4096];
            let read = tls.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            assert!(request.starts_with("GET http://"), "{request}");
            let body = "via https proxy";
            let _ = tls
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await;
            let _ = tls.shutdown().await;
        });
    });

    let dir = TempDir::new("https-proxy");
    let http_path = dir.http_path();
    let content = format!(
        "GET http://target.invalid/resource\n\
             # @proxy https://127.0.0.1:{port}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            insecure: true,
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.results[0].response.body_text(), "via https proxy");
    let _ = handle.join();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn websocket_uses_per_request_proxy() {
    use futures_util::{SinkExt, StreamExt};
    use std::io::{Read, Write};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio_tungstenite::tungstenite::Message;

    let ws_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ws server");
    let ws_port = ws_listener.local_addr().expect("ws addr").port();
    ws_listener.set_nonblocking(true).expect("nonblocking");
    let ws_handle = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("ws runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(ws_listener).expect("listener");
            let (stream, _) = listener.accept().await.expect("accept");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("ws handshake");
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let reply = format!("echo: {}", text.as_str());
                if socket.send(Message::text(reply)).await.is_err() {
                    break;
                }
            }
        });
    });

    let proxy_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind proxy listener");
    let proxy_port = proxy_listener.local_addr().expect("proxy addr").port();
    let proxy_used = Arc::new(AtomicBool::new(false));
    let proxy_flag = Arc::clone(&proxy_used);
    let proxy_handle = std::thread::spawn(move || {
        if let Ok((mut client, _)) = proxy_listener.accept() {
            let mut buffer = [0u8; 4096];
            let read = client.read(&mut buffer).unwrap_or(0);
            let text = String::from_utf8_lossy(&buffer[..read]).into_owned();
            let target = text
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("");
            if let Ok(mut upstream) = std::net::TcpStream::connect(target) {
                proxy_flag.store(true, Ordering::SeqCst);
                let _ = client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n");
                let mut client_read = client.try_clone().expect("client clone");
                let mut upstream_write = upstream.try_clone().expect("upstream clone");
                let forward = std::thread::spawn(move || {
                    let _ = std::io::copy(&mut client_read, &mut upstream_write);
                    let _ = upstream_write.shutdown(std::net::Shutdown::Write);
                });
                let backward = std::thread::spawn(move || {
                    let _ = std::io::copy(&mut upstream, &mut client);
                    let _ = client.shutdown(std::net::Shutdown::Write);
                });
                let _ = forward.join();
                let _ = backward.join();
            }
        }
    });

    let dir = TempDir::new("ws-request-proxy");
    let http_path = dir.http_path();
    let content = format!(
        "WEBSOCKET ws://127.0.0.1:{ws_port}/ws\n\
             # @proxy http://127.0.0.1:{proxy_port}\n\
             \n\
             hello\n\
             > {{%\n\
             const messages = [];\n\
             let subscription;\n\
             subscription = response.body.onEachMessage((message, unsubscribe) => {{\n\
               messages.push(message);\n\
               if (messages.length === 1) unsubscribe();\n\
             }}, () => {{\n\
               client.test(\"ws-proxy\", () => client.assert(messages[0] === \"echo: hello\"));\n\
             }});\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 1, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    assert!(
        proxy_used.load(Ordering::SeqCst),
        "the WebSocket request did not go through the manual proxy"
    );
    let _ = ws_handle.join();
    let _ = proxy_handle.join();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn websocket_uses_https_proxy_with_nested_tls() {
    use futures_util::{SinkExt, StreamExt};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::TlsAcceptor;
    use tokio_tungstenite::tungstenite::Message;

    let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
        .expect("self-signed certificate");
    let cert_der = certified.cert.der().clone();
    let key_der = rustls::pki_types::PrivateKeyDer::from(certified.signing_key);
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der)
        .expect("server certificate");
    let acceptor = TlsAcceptor::from(Arc::new(config));

    let ws_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind wss server");
    let ws_port = ws_listener.local_addr().expect("wss addr").port();
    ws_listener.set_nonblocking(true).expect("nonblocking");
    let ws_acceptor = acceptor.clone();
    let ws_handle = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("wss runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(ws_listener).expect("listener");
            let (stream, _) = listener.accept().await.expect("accept");
            let tls = ws_acceptor.accept(stream).await.expect("wss TLS handshake");
            let mut socket = tokio_tungstenite::accept_async(tls)
                .await
                .expect("wss handshake");
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let reply = format!("echo: {}", text.as_str());
                if socket.send(Message::text(reply)).await.is_err() {
                    break;
                }
            }
        });
    });

    let proxy_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind https proxy");
    let proxy_port = proxy_listener.local_addr().expect("proxy addr").port();
    proxy_listener.set_nonblocking(true).expect("nonblocking");
    let proxy_used = Arc::new(AtomicBool::new(false));
    let proxy_flag = Arc::clone(&proxy_used);
    let proxy_handle = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("proxy runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(proxy_listener).expect("listener");
            let (stream, _) = listener.accept().await.expect("accept");
            let mut tls = acceptor.accept(stream).await.expect("proxy TLS handshake");
            let mut buffer = [0u8; 4096];
            let read = tls.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            let authority = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("")
                .to_string();
            let Ok(mut upstream) = tokio::net::TcpStream::connect(&authority).await else {
                return;
            };
            proxy_flag.store(true, Ordering::SeqCst);
            if tls
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .is_err()
            {
                return;
            }
            let _ = tokio::io::copy_bidirectional(&mut tls, &mut upstream).await;
        });
    });

    let dir = TempDir::new("wss-https-proxy");
    let http_path = dir.http_path();
    let content = format!(
        "WEBSOCKET wss://127.0.0.1:{ws_port}/ws\n\
             # @proxy https://127.0.0.1:{proxy_port}\n\
             \n\
             hello\n\
             > {{%\n\
             const messages = [];\n\
             let subscription;\n\
             subscription = response.body.onEachMessage((message, unsubscribe) => {{\n\
               messages.push(message);\n\
               if (messages.length === 1) unsubscribe();\n\
             }}, () => {{\n\
               client.test(\"wss-https-proxy\", () => client.assert(messages[0] === \"echo: hello\"));\n\
             }});\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            insecure: true,
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 1, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    assert!(
        proxy_used.load(Ordering::SeqCst),
        "the WebSocket request did not use the HTTPS proxy"
    );
    let _ = ws_handle.join();
    let _ = proxy_handle.join();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn websocket_insecure_tls_is_opt_in() {
    use futures_util::{SinkExt, StreamExt};
    use rustls::pki_types::PrivatePkcs8KeyDer;
    use std::sync::Arc;
    use tokio_rustls::TlsAcceptor;
    use tokio_tungstenite::tungstenite::Message;

    let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_string()])
        .expect("self-signed certificate");
    let cert_der = certified.cert.der().clone();
    let key_der = PrivatePkcs8KeyDer::from(certified.signing_key.serialize_der());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], key_der.into())
        .expect("server certificate");
    let acceptor = TlsAcceptor::from(Arc::new(config));

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind wss server");
    let port = listener.local_addr().expect("wss addr").port();
    listener.set_nonblocking(true).expect("nonblocking");
    let handle = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("wss runtime");
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).expect("listener");
            for _ in 0..2 {
                let (stream, _) = listener.accept().await.expect("accept");
                let acceptor = acceptor.clone();
                let Ok(tls) = acceptor.accept(stream).await else {
                    // The strict client rejects the self-signed cert.
                    continue;
                };
                let mut socket = tokio_tungstenite::accept_async(tls)
                    .await
                    .expect("wss handshake");
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let reply = format!("echo: {}", text.as_str());
                    if socket.send(Message::text(reply)).await.is_err() {
                        break;
                    }
                }
            }
        });
    });

    let dir = TempDir::new("wss-insecure");
    let http_path = dir.http_path();
    let content = format!(
        "WEBSOCKET wss://127.0.0.1:{port}/ws\n\
             \n\
             hello\n\
             > {{%\n\
             const messages = [];\n\
             let subscription;\n\
             subscription = response.body.onEachMessage((message, unsubscribe) => {{\n\
               messages.push(message);\n\
               if (messages.length === 1) unsubscribe();\n\
             }}, () => {{\n\
               client.test(\"wss\", () => client.assert(messages[0] === \"echo: hello\"));\n\
             }});\n\
             %}}\n"
    );
    let strict = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            insecure: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let report = run_str(&content, &http_path, None, None, &strict).await;
    assert!(
        report.error.is_some(),
        "a self-signed wss certificate must fail without insecure"
    );

    let insecure = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            insecure: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let report = run_str(&content, &http_path, None, None, &insecure).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 1, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shell_execution_runs_when_enabled() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind shell server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let response = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("shell-enabled");
    let http_path = dir.http_path();
    let cwd = dir.path().to_string_lossy().into_owned();
    let basename = dir
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string();
    let cwd_literal = serde_json::to_string(&cwd).expect("cwd serializes");
    let basename_literal = serde_json::to_string(&basename).expect("basename serializes");

    #[cfg(windows)]
    let sync_body = r#"
const cwdOut = execFileSync("cmd", ["/C", "cd"], { cwd: __CWD__ });
client.test("cwd", () => client.assert(cwdOut.trim().toLowerCase().endsWith(__BASENAME__)));
const envOut = execFileSync("cmd", ["/C", "echo", "%FOO%"], { env: { FOO: "bar" } });
client.test("env", () => client.assert(envOut.trim() === "bar"));
const exit = spawnSync("cmd", ["/C", "exit", "3"]);
client.test("exit", () => client.assert(exit.status === 3));
const child = spawn("cmd", ["/C", "echo", "spawned"]);
let spawned = "";
child.stdout.on("data", (data) => { spawned += String(data); });
child.on("close", (code) => { client.test("spawn-close", () => client.assert(code === 0 && spawned.trim() === "spawned")); });
"#;
    #[cfg(unix)]
    let sync_body = r#"
const cwdOut = execFileSync("sh", ["-c", "pwd"], { cwd: __CWD__ });
client.test("cwd", () => client.assert(cwdOut.trim().endsWith(__BASENAME__)));
const envOut = execFileSync("sh", ["-c", "echo $FOO"], { env: { FOO: "bar" } });
client.test("env", () => client.assert(envOut.trim() === "bar"));
const exit = spawnSync("sh", ["-c", "exit 3"]);
client.test("exit", () => client.assert(exit.status === 3));
const child = spawn("sh", ["-c", "echo spawned"]);
let spawned = "";
child.stdout.on("data", (data) => { spawned += String(data); });
child.on("close", (code) => { client.test("spawn-close", () => client.assert(code === 0 && spawned.trim() === "spawned")); });
"#;
    let sync_body = sync_body
        .replace("__CWD__", &cwd_literal)
        .replace("__BASENAME__", &basename_literal);
    let content = format!(
        "GET http://127.0.0.1:{port}/shell\n\
             > {{%\n\
             const syncOut = execSync(\"echo hello\");\n\
             client.test(\"exec-sync\", () => client.assert(syncOut.trim() === \"hello\"));\n\
             {sync_body}\n\
             exec(\"echo async\", (error, stdout) => {{\n\
               client.test(\"exec-async\", () => client.assert(!error && stdout.trim() === \"async\"));\n\
             }});\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        script_exec_enabled: true,
        script_timeout: Some(std::time::Duration::from_secs(15)),
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 6, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shell_timeout_and_max_buffer_are_enforced() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind shell server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let response = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("shell-limits");
    let http_path = dir.http_path();
    #[cfg(windows)]
    let (slow_command, big_command) = (
        "ping -n 3 127.0.0.1 >NUL",
        "for /L %i in (1,1,200) do @echo x",
    );
    #[cfg(unix)]
    let (slow_command, big_command) = (
        "sleep 2",
        "i=0; while [ $i -lt 200 ]; do echo x; i=$((i+1)); done",
    );
    let slow_literal = serde_json::to_string(slow_command).expect("slow command serializes");
    let big_literal = serde_json::to_string(big_command).expect("big command serializes");
    let content = format!(
        "GET http://127.0.0.1:{port}/shell\n\
             > {{%\n\
             try {{\n\
               execSync({slow_literal}, {{ timeout: 200 }});\n\
               client.test(\"timeout\", () => client.assert(false));\n\
             }} catch (error) {{\n\
               client.test(\"timeout\", () => client.assert(error.killed === true && String(error.message).includes(\"timed out\")));\n\
             }}\n\
             try {{\n\
               execSync({big_literal}, {{ maxBuffer: 10 }});\n\
               client.test(\"max-buffer\", () => client.assert(false));\n\
             }} catch (error) {{\n\
               client.test(\"max-buffer\", () => client.assert(String(error.message).includes(\"maxBuffer\")));\n\
             }}\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        script_exec_enabled: true,
        script_timeout: Some(std::time::Duration::from_secs(10)),
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 2, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test]
async fn common_block_imports_are_visible_to_scripts() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind common server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let text = String::from_utf8_lossy(&buf);
            let url = text
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let body = serde_json::json!({ "url": url }).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("common-block");
    dir.write("helper.js", "export const label = \"fromCommon\";\n");
    let http_path = dir.join("s.http");
    let content = format!(
        "={{%\n\
             import {{ label }} from \"./helper.js\";\n\
             globalThis.__commonLabel = label;\n\
             %}}\n\
             < {{%\n\
             request.variables.set(\"q\", globalThis.__commonLabel);\n\
             %}}\n\
             GET http://127.0.0.1:{port}/echo?q={{{{q}}}}\n\
             > {{%\n\
             client.test(\"common-import\", () => client.assert(globalThis.__commonLabel === \"fromCommon\"));\n\
             client.test(\"common-var\", () => client.assert(response.body.url.includes(\"q=fromCommon\")));\n\
             %}}\n"
    );
    let report = run_str(
        &content,
        &http_path,
        None,
        None,
        &RunOptions {
            exec: exec::ExecOptions {
                proxy: exec::ProxySetting::Direct,
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 2, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    assert_eq!(
        result.request.url,
        format!("http://127.0.0.1:{port}/echo?q=fromCommon")
    );
    let _ = handle.join();
}

#[tokio::test]
async fn external_script_files_run_with_file_variables() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind external server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = r#"{"ok":true}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("external-scripts");
    let http_path = dir.write(
        "s.http",
        &format!(
            "@pet = Bella\n\
                 < pre.js\n\
                 GET http://127.0.0.1:{port}/echo?ext={{{{ext}}}}\n\
                 > post.js\n"
        ),
    );
    dir.write(
        "pre.js",
        "request.variables.set(\"ext\", \"yes\");\nclient.global.set(\"fromExternal\", \"1\");\n",
    );
    dir.write(
            "post.js",
            "client.test(\"status\", () => client.assert(response.status === 200));\n\
             client.test(\"url-ext\", () => client.assert(response.body.ok === true));\n\
             client.test(\"file-var\", () => client.assert(client.variables.file.get(\"pet\") === \"Bella\"));\n\
             client.log(\"external-ok\");\n",
        );
    let report = run_str(
        &std::fs::read_to_string(&http_path).unwrap(),
        &http_path,
        None,
        None,
        &RunOptions {
            exec: exec::ExecOptions {
                proxy: exec::ProxySetting::Direct,
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 3, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    assert!(
        result.logs.iter().any(|log| log.message == "external-ok"),
        "{:?}",
        result.logs
    );
    let _ = handle.join();
}

#[tokio::test]
async fn response_script_exposes_set_cookie_values() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind cookie script server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = "{}";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Set-Cookie: sid=abc; Path=/; HttpOnly; SameSite=Lax\r\n\
                     Set-Cookie: theme=dark; Max-Age=3600\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("cookie-script");
    let http_path = dir.join("s.http");
    let content = format!(
        "GET http://127.0.0.1:{port}/cookies\n\
             > {{%\n\
             const cookies = response.cookies();\n\
             client.test(\"cookie-count\", () => client.assert(cookies.length === 2));\n\
             client.test(\"cookie-name\", () => client.assert(cookies[0].name === \"sid\" && cookies[0].value === \"abc\"));\n\
             client.test(\"cookie-attrs\", () => client.assert(cookies[0].httpOnly === true && cookies[0].sameSite === \"Lax\" && cookies[0].path === \"/\"));\n\
             client.test(\"cookie-filter\", () => client.assert(response.cookiesByName(\"theme\").length === 1 && response.cookiesByName(\"theme\")[0].maxAge === 3600));\n\
             client.test(\"cookie-missing\", () => client.assert(response.cookiesByName(\"nope\").length === 0));\n\
             %}}\n"
    );
    let report = run_str(
        &content,
        &http_path,
        None,
        None,
        &RunOptions {
            exec: exec::ExecOptions {
                proxy: exec::ProxySetting::Direct,
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 5, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    let _ = handle.join();
}

#[tokio::test]
async fn collection_iteration_runs_each_array_element() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind iteration server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let text = String::from_utf8_lossy(&buf);
            let url = text
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let body = serde_json::json!({ "url": url }).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("iteration");
    let http_path = dir.join("s.http");
    let content = format!(
        "@items = [\"a\", \"b\"]\n\
             GET http://127.0.0.1:{port}/echo?item={{{{items}}}}\n\
             > {{%\n\
             client.test(\"iter-index\", () => client.assert(request.iteration() === 0 || request.iteration() === 1));\n\
             client.test(\"template\", () => client.assert(request.templateValue(request.iteration()) === request.url().split(\"item=\")[1]));\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        iteration_variable: Some("items".to_string()),
        ..Default::default()
    };
    let report = run_all_str(&content, &http_path, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.results.len(), 2);
    assert_eq!(
        report.results[0].request.url,
        format!("http://127.0.0.1:{port}/echo?item=a")
    );
    assert_eq!(
        report.results[1].request.url,
        format!("http://127.0.0.1:{port}/echo?item=b")
    );
    assert!(
        report
            .results
            .iter()
            .all(|result| result.tests.len() == 2 && result.tests.iter().all(|test| test.passed))
    );
    let _ = handle.join();
}

#[tokio::test]
async fn in_place_and_global_variables_flow_through_requests() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind var server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut read = Vec::new();
            let mut buf = [0u8; 4096];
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
            let url = text
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let body = serde_json::json!({ "url": url }).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("var-flow");
    let http_path = dir.join("s.http");
    let content = format!(
        "@host = 127.0.0.1:{port}\n\
             @pet = Bella\n\
             < {{%\n\
             request.variables.set(\"q\", \"fromScript\");\n\
             client.global.set(\"g\", \"fromGlobal\");\n\
             %}}\n\
             GET http://{{{{host}}}}/echo?pet={{{{pet}}}}&q={{{{q}}}}\n\
             > {{%\n\
             client.test(\"file-var\", () => client.assert(client.variables.file.get(\"pet\") === \"Bella\"));\n\
             client.global.set(\"next\", \"fromResponse\");\n\
             %}}\n\
             \n\
             ### second\n\
             GET http://{{{{host}}}}/echo?next={{{{next}}}}&g={{{{g}}}}\n\
             > {{%\n\
             client.test(\"global-pre\", () => client.assert(response.body.url.includes(\"g=fromGlobal\")));\n\
             client.test(\"global-response\", () => client.assert(response.body.url.includes(\"next=fromResponse\")));\n\
             %}}\n"
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_all_str(&content, &http_path, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.results.len(), 2);
    assert!(report.results[0].tests.iter().all(|test| test.passed));
    assert!(report.results[1].tests.iter().all(|test| test.passed));
    assert_eq!(
        report.results[0].request.url,
        format!("http://127.0.0.1:{port}/echo?pet=Bella&q=fromScript")
    );
    assert_eq!(
        report.results[1].request.url,
        format!("http://127.0.0.1:{port}/echo?next=fromResponse&g=fromGlobal")
    );
    let _ = handle.join();
}

#[tokio::test]
async fn pre_request_script_feeds_url_and_body_and_sees_globals() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind script server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = r#"{"ok":true}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("pre-scripts");
    let http_path = dir.join("s.http");
    let content = format!(
        "< {{%\n\
             await sleep(1);\n\
             request.variables.set(\"pet\", \"Bella\");\n\
             client.global.set(\"fromPre\", \"yes\");\n\
             %}}\n\
             POST http://127.0.0.1:{port}/pets/{{{{pet}}}}\n\
             Content-Type: application/json\n\
             > {{%\n\
             client.test(\"pre-var-url\", () => client.assert(request.url().endsWith(\"/pets/Bella\")));\n\
             client.test(\"pre-var-body\", () => client.assert(request.body().includes(\"Bella\")));\n\
             client.test(\"pre-global\", () => client.assert(client.global.get(\"fromPre\") === \"yes\"));\n\
             client.test(\"pre-request-var\", () => client.assert(request.variables.get(\"pet\") === \"Bella\"));\n\
             client.test(\"urlsearchparams\", () => client.assert(new URLSearchParams(\"a=1&b=x+y\").get(\"b\") === \"x y\"));\n\
             client.test(\"btoa-atob\", () => client.assert(atob(btoa(\"hi\")) === \"hi\"));\n\
             %}}\n\
             \n\
             {{\"name\":\"{{{{pet}}}}\"}}\n"
    );
    let store = Arc::new(RwLock::new(ScriptGlobals::default()));
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        script_globals: Some(Arc::clone(&store)),
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 6, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    assert_eq!(
        result.request.url,
        format!("http://127.0.0.1:{port}/pets/Bella")
    );
    assert_eq!(result.request.body.as_deref(), Some("{\"name\":\"Bella\"}"));
    assert_eq!(
        store
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .variables
            .get("fromPre")
            .map(String::as_str),
        Some("yes")
    );
    let _ = handle.join();
}

#[tokio::test]
async fn response_script_updates_globals_logs_and_tests() {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind script server");
    let port = listener.local_addr().expect("local addr").port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = r#"{"token":"t-1"}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let dir = TempDir::new("scripts");
    let http_path = dir.join("s.http");
    let content = format!(
        "GET http://127.0.0.1:{port}/json\n\
             > {{%\n\
             client.test(\"status\", () => client.assert(response.status === 200));\n\
             client.test(\"token\", () => client.assert(response.body.token === \"t-1\"));\n\
             client.global.set(\"token\", response.body.token);\n\
             client.log(\"token=\" + client.global.get(\"token\"));\n\
             %}}\n"
    );
    let store = Arc::new(RwLock::new(ScriptGlobals::default()));
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        script_globals: Some(Arc::clone(&store)),
        ..Default::default()
    };

    let report = run_str(&content, &http_path, None, None, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = &report.results[0];
    assert_eq!(result.tests.len(), 2, "{:?}", result.tests);
    assert!(
        result.tests.iter().all(|test| test.passed),
        "{:?}",
        result.tests
    );
    assert!(
        result.logs.iter().any(|log| log.message == "token=t-1"),
        "{:?}",
        result.logs
    );
    assert_eq!(
        store
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .variables
            .get("token")
            .map(String::as_str),
        Some("t-1")
    );
    let _ = handle.join();
}

#[tokio::test]
async fn scripts_fail_closed_when_interceptors_are_disabled() {
    let dir = TempDir::new("disabled-scripts");
    let http_path = dir.join("s.http");
    let content = "GET http://a/\n> {% client.log(1); %}\n";
    let options = RunOptions {
        interceptors: intercept::InterceptorMode::Disabled,
        ..Default::default()
    };
    let report = run_str(content, &http_path, None, None, &options).await;
    match report.error {
        Some(HttpcError::ScriptsDisabled { line, .. }) => assert_eq!(line, 2),
        other => panic!("unexpected outcome: {other:?}"),
    }
}

#[tokio::test]
async fn inline_script_failure_reports_the_http_line() {
    let dir = TempDir::new("script-error");
    let http_path = dir.join("s.http");
    let content = "< {%\nclient.assert(false, \"boom\");\n%}\nGET http://127.0.0.1:9/\n";
    let report = run_str(content, &http_path, None, None, &RunOptions::default()).await;
    match report.error {
        Some(HttpcError::Script { line, message, .. }) => {
            assert_eq!(line, 2, "{message}");
            assert!(message.contains("boom"), "{message}");
        }
        other => panic!("unexpected outcome: {other:?}"),
    }
}

#[tokio::test]
async fn cookies_are_shared_per_run_and_no_cookie_jar_opts_out() {
    let server = CookieServer::spawn();
    let dir = TempDir::new("cookies");
    let http_path = dir.join("c.http");
    let content = format!(
        "GET {set}\n\n\
             ###\n\
             # @no-cookie-jar\n\
             GET {echo}\n\n\
             ###\n\
             GET {echo}\n\n\
             ###\n\
             # @no-cookie-jar\n\
             GET {other}\n\n\
             ###\n\
             GET {echo}\n",
        set = server.url("/set-token"),
        echo = server.url("/echo"),
        other = server.url("/set-other"),
    );
    let options = RunOptions {
        exec: exec::ExecOptions {
            proxy: exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    };

    let report = run_all_str(&content, &http_path, &options).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.results.len(), 5);
    assert_eq!(
        report.results[1].response.body_text(),
        "",
        "@no-cookie-jar reads none of the stored cookies"
    );
    assert!(
        report.results[2].response.body_text().contains("token=abc"),
        "a normal request reads the run's jar"
    );
    let last = report.results[4].response.body_text();
    assert!(
        last.contains("token=abc"),
        "later requests still see the jar: {last}"
    );
    assert!(
        !last.contains("other=1"),
        "@no-cookie-jar wrote nothing to the jar: {last}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
