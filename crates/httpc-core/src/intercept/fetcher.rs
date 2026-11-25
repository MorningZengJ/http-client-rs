//! HTTP fetching for interceptor modules and the in-script `fetch()`.
//!
//! The loader trait is synchronous (QuickJS calls it from inside JS
//! execution), so [`ReqwestFetcher`] blocks the calling worker thread
//! via `block_in_place` + `Handle::block_on` — callers must run on a
//! multi-threaded tokio runtime (the GUI and CLI both do). Tests
//! inject a [`MockFetcher`] and never touch the network.

use std::sync::Arc;

use reqwest::Client;

use crate::error::Result;
use crate::exec::ExecOptions;

/// A request issued from module loading or the JS `fetch()`.
#[derive(Debug, Clone)]
pub struct FetchRequest {
    pub url: String,
    /// Defaults to `GET`.
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

impl FetchRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            method: "GET".into(),
            headers: Vec::new(),
            body: None,
        }
    }
}

/// A completed fetch. HTTP error statuses are **not** errors here —
/// the JS `fetch()` contract resolves with `ok: false`; module loading
/// checks the status itself.
#[derive(Debug, Clone)]
pub struct FetchResponse {
    pub status: u16,
    pub status_text: String,
    /// Final URL after redirects.
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// Blocking HTTP fetch used by both the module loader (sync trait
/// boundary) and the in-script `fetch()`.
pub trait HttpFetcher: Send + Sync {
    fn fetch(&self, request: FetchRequest) -> std::result::Result<FetchResponse, String>;
}

/// reqwest-backed fetcher. The client reuses the run's [`ExecOptions`]
/// (timeout, TLS policy, proxy), so script traffic matches the request
/// that triggered it.
pub struct ReqwestFetcher {
    client: Client,
}

impl ReqwestFetcher {
    pub fn new(options: &ExecOptions) -> Result<Self> {
        Ok(Self {
            client: crate::exec::build_client(options, true)?,
        })
    }
}

/// Render a reqwest error with its full cause chain — a bare
/// `Display` would hide the transport root (TLS, DNS, proxy…).
fn chain_text(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    let mut current = std::error::Error::source(error);
    while let Some(cause) = current {
        let part = cause.to_string();
        if !part.is_empty() && !text.contains(&part) {
            text.push_str(": ");
            text.push_str(&part);
        }
        current = cause.source();
    }
    text
}

impl HttpFetcher for ReqwestFetcher {
    fn fetch(&self, request: FetchRequest) -> std::result::Result<FetchResponse, String> {
        // Synchronous boundary: called from QuickJS module loading or
        // the async `fetch` host closure, both on a worker thread of a
        // multi-thread runtime.
        tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                let method = reqwest::Method::from_bytes(request.method.as_bytes())
                    .map_err(|_| format!("invalid method {:?}", request.method))?;
                let url = reqwest::Url::parse(&request.url)
                    .map_err(|err| format!("invalid url {:?}: {err}", request.url))?;

                let mut builder = self.client.request(method, url);
                for (name, value) in &request.headers {
                    builder = builder.header(name.as_str(), value.as_str());
                }
                if let Some(body) = request.body {
                    builder = builder.body(body);
                }

                let response = builder.send().await.map_err(|err| chain_text(&err))?;
                let status = response.status();
                let final_url = response.url().to_string();
                let headers = response
                    .headers()
                    .iter()
                    .map(|(name, value)| {
                        (
                            name.as_str().to_string(),
                            String::from_utf8_lossy(value.as_bytes()).into_owned(),
                        )
                    })
                    .collect();
                let body = response.text().await.map_err(|err| chain_text(&err))?;
                Ok(FetchResponse {
                    status: status.as_u16(),
                    status_text: status.canonical_reason().unwrap_or("").to_string(),
                    url: final_url,
                    headers,
                    body,
                })
            })
        })
    }
}

/// Shared fetcher handle used by the loader and the JS `fetch()`.
pub type SharedFetcher = Arc<dyn HttpFetcher>;

/// Build the standard fetcher for a run.
pub fn fetcher_for(options: &ExecOptions) -> Result<SharedFetcher> {
    Ok(Arc::new(ReqwestFetcher::new(options)?))
}
