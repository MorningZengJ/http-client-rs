//! Webview navigation guard.
//!
//! Production loads only the Tauri app origin; development additionally
//! allows the Vite dev server. External links must go through the opener
//! plugin (the system browser), never top-level webview navigation.

use tauri::{Runtime, Url};

/// Tauri plugin that cancels navigation outside the app's own origins.
pub fn navigation_guard<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("nav-guard")
        .on_navigation(|_webview, url| {
            let allowed = allowed_navigation(url);
            if !allowed {
                log::warn!("blocked webview navigation to {url}");
            }
            allowed
        })
        .build()
}

/// Pure allowlist used by the plugin and unit tests.
pub(crate) fn allowed_navigation(url: &Url) -> bool {
    match url.scheme() {
        "tauri" => url
            .host_str()
            .is_some_and(|host| host.eq_ignore_ascii_case("localhost")),
        "http" | "https" => {
            let host = url.host_str().unwrap_or_default();
            // Windows production origin (and the https variant when a
            // custom protocol uses it).
            if host.eq_ignore_ascii_case("tauri.localhost") {
                return true;
            }
            // Vite dev server: debug builds only.
            cfg!(debug_assertions)
                && url.port() == Some(1420)
                && (host.eq_ignore_ascii_case("localhost")
                    || host == "127.0.0.1"
                    || host == "[::1]"
                    || host == "::1")
        }
        "about" => url.path() == "blank",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn allows_the_app_origins() {
        assert!(allowed_navigation(&url("tauri://localhost/index.html")));
        assert!(allowed_navigation(&url("http://tauri.localhost/")));
        assert!(allowed_navigation(&url("https://tauri.localhost/")));
        assert!(allowed_navigation(&url("about:blank")));
    }

    #[test]
    fn blocks_external_navigation() {
        for text in [
            "https://example.com/",
            "http://evil.tauri.localhost/",
            "tauri://evil/",
            "file:///C:/Windows/",
            "javascript:alert(1)",
        ] {
            assert!(!allowed_navigation(&url(text)), "{text}");
        }
    }

    #[test]
    fn dev_server_is_allowed_only_in_debug() {
        assert_eq!(
            allowed_navigation(&url("http://localhost:1420/")),
            cfg!(debug_assertions)
        );
        assert_eq!(
            allowed_navigation(&url("http://127.0.0.1:1420/")),
            cfg!(debug_assertions)
        );
        assert!(!allowed_navigation(&url("http://localhost:9999/")));
    }
}
