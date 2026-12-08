//! End-to-end chain behaviour over a local HTTP server.
//!
//! Covers the contract Phase 1/2 refactors must preserve: extraction
//! flows forward inside `run_all`, extracted values persist to the
//! session file, `>>` save targets and auto-save write the response,
//! and selector failures surface as structured errors.

mod common;

use std::time::Duration;

use httpc_core::facade::run::{RunOptions, run_all_str, run_str};

#[tokio::test]
async fn run_all_extracts_forward_and_persists_the_session() {
    let server = common::TestServer::start(vec![
        common::http_response(200, "application/json", r#"{"origin":"abc"}"#),
        common::http_response(200, "application/json", r#"{"ok":true}"#),
    ]);
    let dir = common::TempDir::new("chain-extract");
    let http = dir.write("api.http", "");
    let content = format!(
        "### first\nGET {base}/one\n> origin = json.origin\n\n### second\nGET {base}/two?from={{{{origin}}}}\n",
        base = server.base_url
    );

    let report = run_all_str(&content, &http, &RunOptions::default()).await;

    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.results.len(), 2);
    assert!(report.results[1].request.url.contains("from=abc"));
    assert_eq!(server.request_count(), 2);

    let session = std::fs::read_to_string(dir.path().join(".httpc-session.json")).unwrap();
    let session: serde_json::Value = serde_json::from_str(&session).unwrap();
    assert_eq!(session[""]["origin"], "abc");
}

#[tokio::test]
async fn save_targets_write_the_response_body() {
    let server =
        common::TestServer::start(vec![common::http_response(200, "text/plain", "saved-body")]);
    let dir = common::TempDir::new("chain-save");
    let http = dir.write("api.http", "");
    let content = format!("GET {}/x\n>> out/response.txt\n", server.base_url);

    let report = run_str(&content, &http, None, None, &RunOptions::default()).await;

    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.results.len(), 1);
    assert!(report.results[0].saved[0].written);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("out/response.txt")).unwrap(),
        "saved-body"
    );
}

#[tokio::test]
async fn auto_save_writes_the_response_next_to_the_file() {
    let server = common::TestServer::start(vec![common::http_response(
        200,
        "application/json",
        r#"{"ok":true}"#,
    )]);
    let dir = common::TempDir::new("chain-auto-save");
    let http = dir.write("api.http", "");
    let content = format!("GET {}/x\n", server.base_url);
    let output = dir.path().join("captures");
    let options = RunOptions {
        auto_save: true,
        auto_save_dir: Some(output.clone()),
        ..RunOptions::default()
    };

    let report = run_str(&content, &http, None, None, &options).await;

    assert!(report.error.is_none(), "{:?}", report.error);
    let saved = report.results[0].auto_saved.as_ref().expect("auto-saved");
    assert!(saved.written);
    assert_eq!(saved.path.parent(), Some(output.as_path()));
    assert_eq!(
        std::fs::read_to_string(&saved.path).unwrap(),
        r#"{"ok":true}"#
    );
}

#[tokio::test]
async fn missing_selector_returns_a_structured_error_without_requests() {
    let dir = common::TempDir::new("chain-selector");
    let http = dir.write("api.http", "### present\nGET http://127.0.0.1:9/\n");
    let report = run_str(
        "### present\nGET http://127.0.0.1:9/\n",
        &http,
        Some("missing"),
        None,
        &RunOptions::default(),
    )
    .await;

    assert!(report.results.is_empty());
    let error = report.error.expect("selector error");
    assert!(
        httpc_core::facade::error::display_chain(&error).contains("missing"),
        "{}",
        httpc_core::facade::error::display_chain(&error)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn file_reading_does_not_block_the_async_timer() {
    let dir = common::TempDir::new("chain-async-io");
    let http = dir.write(
        "api.http",
        &format!(
            "GET {}/x\n",
            common::TestServer::start(vec![common::http_response(200, "text/plain", "ok")])
                .base_url
        ),
    );
    let tick = tokio::time::sleep(Duration::from_millis(10));
    let options = RunOptions::default();
    let run = httpc_core::facade::run::run_file(&http, None, None, &options);
    let (_, report) =
        tokio::time::timeout(Duration::from_secs(10), async { tokio::join!(tick, run) })
            .await
            .expect("run_file must not block the timer");
    assert!(report.error.is_none(), "{:?}", report.error);
}
