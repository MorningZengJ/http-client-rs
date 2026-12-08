//! Hook lifecycle traces and pending-buffer draining.

use super::*;
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn traces_capture_hook_lifecycle_when_enabled() {
    let dir = TempDir::new("trace-ok");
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
    let dir = TempDir::new("trace-off");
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
    let dir = TempDir::new("trace-err");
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_run_keeps_pending_console_lines() {
    let dir = TempDir::new("fail-logs");
    write(
        &dir,
        "bad.interceptor.js",
        "export function onRequest() {\n    console.log(\"before the throw\");\n    throw new Error(\"boom\");\n}\n",
    );
    let mut opts = options();
    opts.trace_scripts = true;
    let path = dir.join("api.http");
    let report = crate::chain::run_str("GET http://target.test/\n", &path, None, None, &opts).await;

    let error = report.error.expect("interceptor failure");
    let text = error.to_string();
    assert!(text.contains("boom"), "{text}");
    let HttpcError::Interceptor {
        phase, position, ..
    } = &error
    else {
        panic!("interceptor variant: {error:?}");
    };
    assert_eq!(phase.as_deref(), Some("onRequest"));
    assert_eq!(position.map(|p| p.line), Some(3), "throw sits on line 3");
    assert!(report.results.is_empty(), "no result for a failed run");
    assert_eq!(report.pending_logs.len(), 1, "{:?}", report.pending_logs);
    assert_eq!(report.pending_logs[0].message, "before the throw");
    assert!(
        report.pending_traces.iter().any(|t| t.phase == "onRequest"),
        "failed hook trace rides along: {:?}",
        report.pending_traces
    );

    let _ = std::fs::remove_dir_all(&dir);
}
