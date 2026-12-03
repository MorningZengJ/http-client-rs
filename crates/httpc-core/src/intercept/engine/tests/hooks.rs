//! Hook mutation semantics and standalone script previews.

use super::*;
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mutation_replacement_and_primitive_returns() {
    let dir = TempDir::new("mutate");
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
async fn no_exports_is_a_silent_passthrough() {
    let dir = TempDir::new("noop");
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
async fn response_hooks_feed_extraction_sources() {
    let dir = TempDir::new("respextract");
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
    let dir = TempDir::new("bodyobj");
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preview_runs_hooks_without_sending_the_request() {
    let dir = TempDir::new("preview-ok");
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
    let dir = TempDir::new("preview-err");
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
    let dir = TempDir::new("preview-res");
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
    let dir = TempDir::new("preview-policy");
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
