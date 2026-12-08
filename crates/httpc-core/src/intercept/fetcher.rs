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

                let response = builder
                    .send()
                    .await
                    .map_err(|err| crate::error::display_chain(&err))?;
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
                let body = response
                    .text()
                    .await
                    .map_err(|err| crate::error::display_chain(&err))?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exec::{ExecOptions, ProxySetting};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn spawn_server() -> (u16, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fetcher server");
        let port = listener.local_addr().expect("addr").port();
        let handle = std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let mut data = Vec::new();
                loop {
                    let n = stream.read(&mut buf).expect("read");
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(&buf[..n]);
                    if data.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                    if data.len() > 64 * 1024 {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&data);
                let body = if text.contains("payload") {
                    "got-post"
                } else {
                    "ok-get"
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nX-Test: yes\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (port, handle)
    }

    fn fetcher() -> ReqwestFetcher {
        ReqwestFetcher::new(&ExecOptions {
            proxy: ProxySetting::Direct,
            ..Default::default()
        })
        .expect("fetcher")
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn fetch_roundtrips_get_and_post() {
        let (port, handle) = spawn_server();
        let fetcher = fetcher();

        let get = fetcher
            .fetch(FetchRequest::get(format!("http://127.0.0.1:{port}/a")))
            .expect("get");
        assert_eq!(get.status, 200);
        assert_eq!(get.body, "ok-get");
        assert!(
            get.headers
                .iter()
                .any(|(name, value)| name.eq_ignore_ascii_case("x-test") && value == "yes")
        );

        let post = fetcher
            .fetch(FetchRequest {
                url: format!("http://127.0.0.1:{port}/b"),
                method: "POST".into(),
                headers: vec![("Content-Type".into(), "text/plain".into())],
                body: Some("payload".into()),
            })
            .expect("post");
        assert_eq!(post.body, "got-post");

        let _ = handle.join();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn fetch_rejects_invalid_method_and_url() {
        let fetcher = fetcher();

        let method_error = fetcher
            .fetch(FetchRequest {
                url: "http://127.0.0.1/".into(),
                method: "bad method".into(),
                headers: Vec::new(),
                body: None,
            })
            .unwrap_err();
        assert!(method_error.contains("invalid method"), "{method_error}");

        let url_error = fetcher.fetch(FetchRequest::get("not a url")).unwrap_err();
        assert!(url_error.contains("invalid url"), "{url_error}");
    }
}
