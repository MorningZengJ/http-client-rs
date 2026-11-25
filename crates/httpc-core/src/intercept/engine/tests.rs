//! Engine integration tests: prepare → hooks → errors, all against a
//! mock fetcher (no network; multi-thread runtime required by the
//! loader's blocking-fetch seam).

use super::*;
use crate::intercept::fetcher::{FetchResponse, HttpFetcher};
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
    InterceptorSet::prepare_with_fetcher(&http_path(dir), options, mock).await
}

/// `expect_err` without the `Debug` bound (`InterceptorSet` holds a
/// runtime and has no `Debug`).
fn expect_blocked(outcome: Result<Option<InterceptorSet>>) -> HttpcError {
    match outcome {
        Err(err) => err,
        Ok(_) => panic!("expected a blocking interceptor error"),
    }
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
    let extracted = crate::evaluate_source("json.token", &hooked).expect("extract");
    assert_eq!(extracted, "ABC");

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
