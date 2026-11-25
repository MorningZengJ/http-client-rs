//! Directory-level request/response interceptors.
//!
//! A `.http` file's own directory may contain any number of
//! `*.interceptor.js` / `*.interceptor.ts` files. Every such file
//! applies to every request run from that directory (same-directory
//! scope only — no ancestor walk):
//!
//! ```js
//! export function order() { return 10; }                  // optional
//! export async function onRequest(request) { … }          // optional
//! export async function onResponse(response, request) { … } // optional
//! ```
//!
//! Files execute in ascending `order()` (missing export defaults to
//! `0`, ties break by file name). Scripts may import modules Deno
//! style — `./relative.ts`, `https://…`, `npm:pkg` (esm.sh) — and use
//! a global async `fetch()`. Any script error or timeout **blocks the
//! request** with the file name and JS stack attached (see
//! [`HttpcError::Interceptor`](crate::HttpcError::Interceptor)).

pub mod api;
pub mod discover;
mod engine;
pub mod fetcher;
pub mod loader;

pub use engine::InterceptorSet;

/// Whether directory interceptors run for a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InterceptorMode {
    /// Discover, load, and apply `*.interceptor.js|ts` files.
    #[default]
    Enabled,
    /// Skip discovery and loading entirely (no file is even parsed).
    Disabled,
}
