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
use crate::test_support::{MockFetcher, TempDir, http_path};
use crate::vars::VarMap;
use std::time::Duration;

mod hooks;
mod hosts;
mod loading;
mod tracing;

fn write(dir: &Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, content).unwrap();
    path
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
        version: None,
        timeout: None,
        connection_timeout: None,
        proxy: None,
        pre_scripts: Vec::new(),
        response_scripts: Vec::new(),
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
    InterceptorSet::prepare_with_fetcher(&http_path(dir), options, mock, vars, false).await
}

/// `expect_err` without the `Debug` bound (`InterceptorSet` holds a
/// runtime and has no `Debug`).
fn expect_blocked(outcome: Result<Option<InterceptorSet>>) -> HttpcError {
    match outcome {
        Err(err) => err,
        Ok(_) => panic!("expected a blocking interceptor error"),
    }
}

/// Unwrap a successful [`crate::chain::RunReport`] into its single result.
fn expect_run(report: crate::chain::RunReport) -> crate::RunResult {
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
