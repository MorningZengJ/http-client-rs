//! Execute resolved HTTP requests via reqwest.

use std::time::{Duration, Instant};

use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Client, Method, redirect};
use serde_json::Value;

use crate::error::{HttpcError, Result};
use crate::parser::HttpRequest;

/// Options controlling how a request is sent.
#[derive(Debug, Clone)]
pub struct ExecOptions {
    /// Overall request timeout. Defaults to 30 seconds.
    pub timeout: Option<Duration>,
    /// Accept invalid TLS certificates (self-signed internal hosts).
    pub insecure: bool,
    /// Follow HTTP redirects. Defaults to `true`.
    pub follow_redirects: bool,
}

impl Default for ExecOptions {
    fn default() -> Self {
        Self {
            timeout: Some(Duration::from_secs(30)),
            insecure: false,
            follow_redirects: true,
        }
    }
}

/// A completed HTTP response.
#[derive(Debug, Clone)]
pub struct ExecResponse {
    /// Status code (e.g. `200`).
    pub status: u16,
    /// Reason phrase (e.g. `OK`); empty when the server sent none.
    pub reason: String,
    /// Final URL after redirects.
    pub url: String,
    /// Response headers in arrival order.
    pub headers: Vec<(String, String)>,
    /// Raw response body bytes (decompressed when gzip was used).
    pub body: Vec<u8>,
    /// Time from sending the request to fully reading the body.
    pub elapsed: Duration,
}

impl ExecResponse {
    /// Body decoded as UTF-8 (lossy).
    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// Body re-serialized as pretty-printed JSON when it parses as JSON.
    pub fn pretty_body(&self) -> Option<String> {
        let value: Value = serde_json::from_slice(&self.body).ok()?;
        serde_json::to_string_pretty(&value).ok()
    }
}

/// Send a fully resolved request (no remaining `{{variables}}`).
pub async fn execute(request: &HttpRequest, options: &ExecOptions) -> Result<ExecResponse> {
    let method = Method::from_bytes(request.method.as_bytes())
        .map_err(|_| HttpcError::InvalidMethod(request.method.clone()))?;
    let url = reqwest::Url::parse(&request.url)
        .map_err(|err| HttpcError::InvalidUrl(request.url.clone(), err.to_string()))?;

    let mut client_builder = Client::builder();
    if let Some(timeout) = options.timeout {
        client_builder = client_builder.timeout(timeout);
    }
    if options.insecure {
        client_builder = client_builder.danger_accept_invalid_certs(true);
    }
    // Global option or per-request `# @no-redirect` directive.
    if !options.follow_redirects || request.flags.no_redirect {
        client_builder = client_builder.redirect(redirect::Policy::none());
    }
    let client = client_builder.build()?;

    let mut builder = client.request(method, url);
    for (name, value) in &request.headers {
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| HttpcError::InvalidHeaderName(name.clone()))?;
        let header_value = HeaderValue::from_str(value)
            .map_err(|err| HttpcError::InvalidHeaderValue(name.clone(), err.to_string()))?;
        builder = builder.header(header_name, header_value);
    }
    if let Some(body) = &request.body {
        builder = builder.body(body.clone());
    }

    let started = Instant::now();
    let response = builder.send().await?;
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
    let body = response.bytes().await?.to_vec();
    let elapsed = started.elapsed();

    Ok(ExecResponse {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").to_string(),
        url: final_url,
        headers,
        body,
        elapsed,
    })
}
