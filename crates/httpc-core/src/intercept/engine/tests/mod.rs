//! Engine integration tests: prepare → hooks → errors, all against a
//! mock fetcher (no network; multi-thread runtime required by the
//! loader's blocking-fetch seam).

use super::hosts::execute_fetch;
use super::js_error::{parse_stack, top_position};
use super::*;
use crate::error::HttpcError;
use crate::exec::{ExecOptions, ProxySetting};
use crate::intercept::ScriptFrame;
use crate::intercept::ScriptLog;
use crate::intercept::ScriptPosition;
use crate::intercept::fetcher::{FetchRequest, FetchResponse, HttpFetcher};
use crate::vars::VarMap;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

mod hooks;
mod hosts;
mod loading;
mod tracing;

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
