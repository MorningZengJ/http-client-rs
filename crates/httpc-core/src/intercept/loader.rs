//! Module resolution and loading for interceptor scripts.
//!
//! Import rules (Deno style):
//! - `./relative.ts` / `../x.js` — resolved against the importing
//!   module's path or URL; local `.ts` files are type-stripped.
//! - `https://…` — downloaded through the run's [`HttpFetcher`].
//! - `npm:pkg[/sub][@ver]` — mapped to `https://esm.sh/…?target=es2020`.
//! - bare specifiers are rejected with a hint.
//!
//! Online modules and stripped TS output are cached on disk (when the
//! run configured a cache dir) keyed by content/URL hash; the cache is
//! wiped automatically once per calendar day (`last-cleared` marker)
//! and on demand via [`clear_script_cache`]. Cache I/O failures are
//! non-fatal by design: a broken cache degrades to a cache miss.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::{Ctx, Error as JsError, Module};
use swc_next_type_strip::{Diagnostic, Lang, Options as StripOptions, Severity, SourceType, strip_types};

use crate::intercept::fetcher::{FetchRequest, HttpFetcher, SharedFetcher};

// ---------------------------------------------------------------------------
// Disk cache
// ---------------------------------------------------------------------------

/// Persistent cache root: `<root>/modules` (online sources) and
/// `<root>/ts` (stripped output), plus a `last-cleared` date marker.
pub struct DiskCache {
    root: PathBuf,
}

impl DiskCache {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn modules_dir(&self) -> PathBuf {
        self.root.join("modules")
    }

    fn ts_dir(&self) -> PathBuf {
        self.root.join("ts")
    }

    fn marker(&self) -> PathBuf {
        self.root.join("last-cleared")
    }

    fn today() -> String {
        chrono::Local::now().date_naive().to_string()
    }

    /// Wipe `modules/` + `ts/` and write today's marker.
    pub fn clear(&self) {
        let _ = std::fs::remove_dir_all(self.modules_dir());
        let _ = std::fs::remove_dir_all(self.ts_dir());
        let _ = std::fs::create_dir_all(&self.root);
        let _ = std::fs::write(self.marker(), Self::today());
    }

    /// Once-per-day lazy clear: when the marker is missing or holds a
    /// different date, the cache contents are wiped. Failures leave
    /// the cache as-is (stale but harmless).
    pub fn ensure_fresh(&self) {
        let today = Self::today();
        let marker_ok = std::fs::read_to_string(self.marker())
            .map(|existing| existing.trim() == today)
            .unwrap_or(false);
        if !marker_ok {
            self.clear();
        }
    }

    fn read(&self, dir: &Path, key: &str) -> Option<String> {
        std::fs::read_to_string(dir.join(key)).ok()
    }

    fn write(&self, dir: &Path, key: &str, data: &str) {
        if std::fs::create_dir_all(dir).is_ok() {
            let _ = std::fs::write(dir.join(key), data);
        }
    }

    pub fn get_module(&self, url: &str) -> Option<String> {
        self.read(&self.modules_dir(), &cache_key(url))
    }

    pub fn put_module(&self, url: &str, body: &str) {
        self.write(&self.modules_dir(), &cache_key(url), body);
    }

    pub fn get_stripped(&self, source: &str) -> Option<String> {
        self.read(&self.ts_dir(), &stripped_cache_key(source))
    }

    pub fn put_stripped(&self, source: &str, stripped: &str) {
        self.write(&self.ts_dir(), &stripped_cache_key(source), stripped);
    }
}

/// Cache salt for stripped TypeScript: bump when the stripper version
/// or the options below change, so an upgrade never serves output
/// produced by a different compiler. `CARGO_PKG_VERSION` adds the
/// application release on top.
const STRIP_CACHE_VERSION: &str = "swc_next_type_strip-0.8/options-1";

/// Content-addressing key. `DefaultHasher` is deterministic within a
/// Rust release and intentionally *not* stable across releases — a
/// future toolchain change can only invalidate the cache (re-strip,
/// re-download), never serve wrong content for a colliding key in
/// practice (plus the length suffix disambiguates short inputs).
fn cache_key(data: &str) -> String {
    cache_key_parts(&[data])
}

fn stripped_cache_key(source: &str) -> String {
    cache_key_parts(&[env!("CARGO_PKG_VERSION"), STRIP_CACHE_VERSION, source])
}

fn cache_key_parts(parts: &[&str]) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    let mut len = 0usize;
    for part in parts {
        part.hash(&mut hasher);
        len += part.len();
    }
    format!("{:016x}-{}", hasher.finish(), len)
}

/// Public entry point for the GUI "clear cache" button: wipes the
/// script cache rooted at `root` (no-op when it does not exist).
pub fn clear_script_cache(root: &Path) -> std::io::Result<()> {
    DiskCache::new(root.to_path_buf()).clear();
    Ok(())
}

// ---------------------------------------------------------------------------
// TypeScript stripping
// ---------------------------------------------------------------------------

/// Strip erasable TypeScript syntax. The output keeps the input's
/// line layout (erasures become spaces), so JS stack frames still
/// point at the original `.ts` lines.
fn strip_ts(source: &str) -> std::result::Result<String, String> {
    let result = strip_types(
        source,
        StripOptions {
            source_type: SourceType::Unambiguous,
            lang: Lang::Ts,
        },
    );
    if let Some(diagnostic) = result
        .diagnostics
        .iter()
        .find(|d| d.severity == Severity::Error)
    {
        return Err(format_strip_diagnostic(source, diagnostic));
    }
    Ok(result.code.into_owned())
}

fn format_strip_diagnostic(source: &str, diagnostic: &Diagnostic) -> String {
    let mut message = format!(
        "TypeScript strip failed at line {}: {}",
        line_of_offset(source, diagnostic.span.start),
        diagnostic.message
    );
    if let Some(help) = &diagnostic.help {
        message.push_str(&format!(" ({help})"));
    }
    message
}

/// `Span` offsets are UTF-16 code-unit positions (the stripper
/// preserves UTF-16 layout); count newlines in that prefix.
fn line_of_offset(source: &str, offset: u32) -> usize {
    let mut units = 0u32;
    let mut line = 1usize;
    for ch in source.chars() {
        if units >= offset {
            break;
        }
        if ch == '\n' {
            line += 1;
        }
        units += ch.len_utf16() as u32;
    }
    line
}

// ---------------------------------------------------------------------------
// Path helpers
// ---------------------------------------------------------------------------

fn is_http_url(spec: &str) -> bool {
    spec.starts_with("https://") || spec.starts_with("http://")
}

/// Lexical `.` / `..` normalization so `./sub/../x.ts` and `./x.ts`
/// are the same module name (a double load would run top-level code
/// twice).
fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    // Above the root (or into a bare prefix): keep the
                    // parent component rather than dropping it silently.
                    out.push(Component::ParentDir);
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

// ---------------------------------------------------------------------------
// Resolver
// ---------------------------------------------------------------------------

/// Maps import specifiers to module names (file paths or https URLs).
/// Pure so it can be unit-tested without a QuickJS context.
pub(crate) fn resolve_specifier(base: &str, name: &str) -> rquickjs::Result<String> {
    if let Some(rest) = name.strip_prefix("npm:") {
        if rest.is_empty() {
            return Err(JsError::new_resolving_message(base, name, "empty npm: specifier"));
        }
        // esm.sh serves plain ESM; `target=es2020` keeps output
        // within QuickJS-NG's parseable syntax.
        return Ok(format!("https://esm.sh/{rest}?target=es2020"));
    }
    if is_http_url(name) {
        return Ok(name.to_string());
    }
    if name.starts_with("./") || name.starts_with("../") {
        if let Some(base_url) = parse_http_url(base) {
            let joined = base_url
                .join(name)
                .map_err(|err| JsError::new_resolving_message(base, name, err.to_string()))?;
            return Ok(joined.to_string());
        }
        let base_path = Path::new(base);
        let dir = base_path.parent().unwrap_or_else(|| Path::new("."));
        return Ok(normalize_path(&dir.join(name)).to_string_lossy().into_owned());
    }
    // Origin-relative against https modules (`/v135/mod.mjs`).
    if name.starts_with('/')
        && let Some(base_url) = parse_http_url(base)
    {
        let joined = base_url
            .join(name)
            .map_err(|err| JsError::new_resolving_message(base, name, err.to_string()))?;
        return Ok(joined.to_string());
    }
    if Path::new(name).is_absolute() {
        return Ok(name.to_string());
    }
    Err(JsError::new_resolving_message(
        base,
        name,
        format!(
            "bare import {name:?} is not supported; use npm:{name}, https://… or ./relative"
        ),
    ))
}

/// Module-name resolution for interceptor scripts (see
/// [`resolve_specifier`]; the trait wrapper keeps QuickJS's signature).
pub(crate) struct InterceptorResolver;

impl Resolver for InterceptorResolver {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        resolve_specifier(base, name)
    }
}

fn parse_http_url(spec: &str) -> Option<url::Url> {
    if is_http_url(spec) {
        url::Url::parse(spec).ok()
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Loader
// ---------------------------------------------------------------------------

/// Reads local files (stripping `.ts`) and downloads `https://`
/// modules through the run's fetcher, with the disk cache in between.
pub(crate) struct InterceptorLoader {
    fetcher: SharedFetcher,
    cache: Option<DiskCache>,
}

impl InterceptorLoader {
    pub fn new(fetcher: Arc<dyn HttpFetcher>, cache: Option<DiskCache>) -> Self {
        Self { fetcher, cache }
    }

    fn load_remote(&self, url: &str) -> std::result::Result<String, String> {
        if let Some(cached) = self.cache.as_ref().and_then(|c| c.get_module(url)) {
            return Ok(cached);
        }
        let response = self
            .fetcher
            .fetch(FetchRequest::get(url))
            .map_err(|err| format!("download {url}: {err}"))?;
        if !(200..300).contains(&response.status) {
            return Err(format!("download {url}: HTTP {}", response.status));
        }
        if let Some(cache) = &self.cache {
            cache.put_module(url, &response.body);
        }
        Ok(response.body)
    }

    fn load_local(&self, path: &Path) -> std::result::Result<String, String> {
        let bytes = std::fs::read(path)
            .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
        let source = String::from_utf8(bytes)
            .map_err(|err| format!("{} is not valid UTF-8: {err}", path.display()))?;
        // Tolerate a BOM (editors write one on Windows).
        let source = crate::text::strip_bom(&source).to_string();

        let is_ts = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("ts"))
            .unwrap_or(false);
        if !is_ts {
            return Ok(source);
        }
        if let Some(stripped) = self.cache.as_ref().and_then(|c| c.get_stripped(&source)) {
            return Ok(stripped);
        }
        let stripped = strip_ts(&source).map_err(|err| format!("{}: {err}", path.display()))?;
        if let Some(cache) = &self.cache {
            cache.put_stripped(&source, &stripped);
        }
        Ok(stripped)
    }
}

impl Loader for InterceptorLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js>> {
        let source = if is_http_url(name) {
            self.load_remote(name)
        } else {
            self.load_local(Path::new(name))
        }
        .map_err(|message| JsError::new_loading_message(name, message))?;
        Module::declare(ctx.clone(), name, source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intercept::fetcher::{FetchRequest, FetchResponse, HttpFetcher};
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Canned fetcher that records every request (count per URL) —
    /// exercises the cache without touching the network.
    #[derive(Default)]
    pub struct MockFetcher {
        pub responses: Mutex<HashMap<String, String>>,
        pub calls: Mutex<Vec<String>>,
    }

    impl MockFetcher {
        pub fn with(modules: &[(&str, &str)]) -> Self {
            let mut responses = HashMap::new();
            for (url, body) in modules {
                responses.insert((*url).to_string(), (*body).to_string());
            }
            Self {
                responses: Mutex::new(responses),
                calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl HttpFetcher for MockFetcher {
        fn fetch(
            &self,
            request: FetchRequest,
        ) -> std::result::Result<FetchResponse, String> {
            self.calls.lock().unwrap().push(request.url.clone());
            match self.responses.lock().unwrap().get(&request.url) {
                Some(body) => Ok(FetchResponse {
                    status: 200,
                    status_text: "OK".into(),
                    url: request.url,
                    headers: vec![],
                    body: body.clone(),
                }),
                None => Err(format!("mock has no {}", request.url)),
            }
        }
    }

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "httpc-loader-test-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn npm_specifiers_map_to_esm_sh() {
        assert_eq!(
            resolve_specifier("C:\\dir\\a.interceptor.js", "npm:zod").unwrap(),
            "https://esm.sh/zod?target=es2020"
        );
        assert_eq!(
            resolve_specifier("C:\\dir\\a.interceptor.js", "npm:zod@4.0.0").unwrap(),
            "https://esm.sh/zod@4.0.0?target=es2020"
        );
        assert_eq!(
            resolve_specifier("C:\\dir\\a.interceptor.js", "npm:pkg/sub").unwrap(),
            "https://esm.sh/pkg/sub?target=es2020"
        );

        // https passes through; relative joins the importer
        // (component-wise comparison: Windows renders `/` as `\`).
        assert_eq!(
            resolve_specifier("C:\\dir\\a.interceptor.js", "https://x.test/m.js").unwrap(),
            "https://x.test/m.js"
        );
        assert_eq!(
            PathBuf::from(resolve_specifier("/repo/api.http", "./lib/h.ts").unwrap()),
            PathBuf::from("/repo/lib/h.ts")
        );
        assert_eq!(
            PathBuf::from(resolve_specifier("/repo/deep/api.http", "./sub/../h.js").unwrap()),
            PathBuf::from("/repo/deep/h.js"),
            ".. pops only the segment it names"
        );
        // Relative against an https base resolves against that URL.
        assert_eq!(
            resolve_specifier("https://esm.sh/v135/zod@4.0.0/es2020/zod.mjs", "./chunk.js")
                .unwrap(),
            "https://esm.sh/v135/zod@4.0.0/es2020/chunk.js"
        );
        // Origin-relative against https modules.
        assert_eq!(
            resolve_specifier("https://x.test/a/m.js", "/abs.js").unwrap(),
            "https://x.test/abs.js"
        );
        // Rooted-but-not-absolute paths (`\x` on Windows) are rejected
        // with the bare-import hint; on Unix `/x` is a real absolute
        // path and passes through below.
        if cfg!(windows) {
            assert!(resolve_specifier("/repo/api.http", "/abs.js").is_err());
        } else {
            assert_eq!(
                resolve_specifier("/repo/api.http", "/abs.js").unwrap(),
                "/abs.js"
            );
        }

        // Bare specifiers rejected with an actionable hint.
        let err = resolve_specifier("/repo/api.http", "lodash").expect_err("bare must fail");
        let text = err.to_string();
        assert!(text.contains("bare import"), "{text}");
        assert!(text.contains("npm:lodash"), "{text}");

        // Platform-absolute paths pass through untouched (bootstrap
        // imports depend on this).
        let absolute = std::path::absolute(".").unwrap().join("entry.interceptor.js");
        assert_eq!(
            PathBuf::from(
                resolve_specifier("", &absolute.to_string_lossy()).expect("absolute passes")
            ),
            absolute
        );
    }

    #[test]
    fn strip_preserves_lines_and_reports_unerasable_syntax() {
        let source = "interface X { a: string }\nexport const v: number = 1;\nthrow new Error('boom');\n";
        let stripped = strip_ts(source).expect("erasable syntax strips");
        let input_lines = source.lines().count();
        let output_lines = stripped.lines().count();
        assert_eq!(input_lines, output_lines, "line layout preserved");
        assert!(!stripped.contains("interface"), "types erased");
        assert!(stripped.contains("throw new Error('boom');"), "code kept");

        // enums are not erasable → blocking error with a line number.
        let bad = "// c\nenum Color { Red }\n";
        let err = strip_ts(bad).expect_err("enum must be rejected");
        assert!(err.contains("line 2"), "line reported: {err}");
        assert!(err.contains("TypeScript strip failed"), "{err}");
    }

    #[test]
    fn path_normalization_collapses_dot_dot() {
        assert_eq!(
            normalize_path(Path::new("/a/b/../c/./d")),
            PathBuf::from("/a/c/d")
        );
        assert_eq!(
            normalize_path(Path::new("sub/../../x")),
            PathBuf::from("../x")
        );
    }

    #[test]
    fn cache_roundtrip_and_daily_clear() {
        let root = temp_dir("cache");
        let cache = DiskCache::new(root.clone());

        cache.ensure_fresh();
        cache.put_module("https://x.test/m.js", "export const a = 1;");
        cache.put_stripped("const x: number = 1;", "const x = 1;");
        assert_eq!(
            cache.get_module("https://x.test/m.js").as_deref(),
            Some("export const a = 1;")
        );
        assert_eq!(
            cache.get_stripped("const x: number = 1;").as_deref(),
            Some("const x = 1;")
        );

        // Same-day second use must keep entries.
        cache.ensure_fresh();
        assert!(cache.get_module("https://x.test/m.js").is_some());

        // Marker from yesterday → wipe.
        std::fs::write(root.join("last-cleared"), "2000-01-01").unwrap();
        cache.ensure_fresh();
        assert!(cache.get_module("https://x.test/m.js").is_none());
        assert!(cache.get_stripped("const x: number = 1;").is_none());
        assert_eq!(
            std::fs::read_to_string(root.join("last-cleared"))
                .unwrap()
                .trim(),
            DiskCache::today(),
            "marker refreshed"
        );

        // Manual clear also empties contents.
        cache.put_module("https://x.test/m.js", "body");
        clear_script_cache(&root).unwrap();
        assert!(cache.get_module("https://x.test/m.js").is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stripped_output_is_served_from_cache_when_present() {
        let root = temp_dir("stripcache");
        let path = root.join("x.interceptor.ts");
        let source = "const x: number = 1;\n";
        std::fs::write(&path, source).unwrap();

        // Pre-seed the cache: load_local must return this entry without
        // running the stripper (proves the read path is consulted first).
        let cache = DiskCache::new(root.join("cache"));
        cache.put_stripped(source, "// SENTINEL — served without re-stripping\n");
        let fetcher: SharedFetcher = Arc::new(MockFetcher::default());
        let loader = InterceptorLoader::new(fetcher, Some(cache));

        let out = loader.load_local(&path).expect("loads");
        assert!(out.contains("SENTINEL"), "cache hit served: {out}");

        // Without a seed the stripper runs and fills the cache.
        let cache = DiskCache::new(root.join("cache2"));
        let fetcher: SharedFetcher = Arc::new(MockFetcher::default());
        let loader = InterceptorLoader::new(fetcher, Some(cache));
        let stripped = loader.load_local(&path).expect("strips");
        assert!(!stripped.contains(": number"), "types erased: {stripped}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stripped_cache_key_includes_the_strip_version_salt() {
        let source = "const x: number = 1;";
        assert_ne!(
            stripped_cache_key(source),
            cache_key(source),
            "stripped output must not collide with a raw-content key"
        );

        // A pre-salt entry (content-only key) is ignored after upgrade.
        let root = temp_dir("stripsalt");
        std::fs::create_dir_all(root.join("ts")).unwrap();
        std::fs::write(root.join("ts").join(cache_key(source)), "// old").unwrap();
        let cache = DiskCache::new(root.clone());
        assert_eq!(cache.get_stripped(source), None);
        cache.put_stripped(source, "const x = 1;");
        assert_eq!(cache.get_stripped(source).as_deref(), Some("const x = 1;"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn module_cache_avoids_second_download() {
        let root = temp_dir("modcache");
        let mock = Arc::new(MockFetcher::with(&[(
            "https://x.test/m.js",
            "export const a = 1;",
        )]));
        let fetcher: SharedFetcher = mock.clone();
        let loader = InterceptorLoader::new(fetcher, Some(DiskCache::new(root.clone())));

        let first = loader.load_remote("https://x.test/m.js").unwrap();
        assert_eq!(first, "export const a = 1;");
        assert_eq!(mock.calls.lock().unwrap().len(), 1);

        // Second load of the same URL is served from the disk cache —
        // the fetcher is not asked again.
        let second = loader.load_remote("https://x.test/m.js").unwrap();
        assert_eq!(second, first);
        assert_eq!(
            mock.calls.lock().unwrap().len(),
            1,
            "cached module skips the network"
        );

        // Different URLs hash to different keys.
        assert_ne!(cache_key("https://a/m.js"), cache_key("https://b/m.js"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
