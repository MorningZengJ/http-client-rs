//! Directory header-rule files (`.headers.yml|yaml|json|toml`):
//! declarative, interceptor-like request headers for every `.http`
//! request under a path.
//!
//! Lookup walks from the `.http` file's directory up to the filesystem
//! root (same model as environment files). Per directory the first
//! existing file of `.headers.yml`, `.headers.yaml`, `.headers.json`,
//! `.headers.toml` wins — the four names are alternative encodings of
//! one config. Nearer files take priority on conflicts; a file that
//! exists but does not cover the request (no rule matches) contributes
//! nothing, so the upward walk naturally continues.
//!
//! Conflict semantics: a header the `.http` request itself declares
//! always wins unless the winning rule carries `override: true`, which
//! replaces every same-named pair on the request (CSS-cascade style).
//! Header values support `{{variables}}` (incl. dynamic ones), resolved
//! per request against the live variable map.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use regex::Regex;
use serde::Deserialize as DeserializeDerive;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};

use crate::error::{HttpcError, Result};
use crate::header_positions::{self, FilePositions, HeaderPosition};
use crate::parser::HttpRequest;
use crate::paths::discovery_base;
use crate::text::strip_bom;
use crate::vars::{self, VarMap};

/// Directory file names that carry header rules, highest first.
const HEADERS_FILES: [&str; 4] = [
    ".headers.yml",
    ".headers.yaml",
    ".headers.json",
    ".headers.toml",
];

/// True when `name` is one of the directory header-rule file names
/// (ASCII case-insensitive; the lookup itself joins the canonical
/// lowercase spelling).
pub fn is_headers_file(name: &str) -> bool {
    HEADERS_FILES
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
}

/// One compiled rule layer. `headers` from the file's top level and
/// every rule produce one layer each, ordered lowest → highest priority.
#[derive(Debug)]
struct Layer {
    /// Source file, for error messages.
    path: PathBuf,
    /// `None` = any method. Uppercased.
    methods: Option<Vec<String>>,
    /// `None` = any URL. Unanchored search on the resolved URL.
    url: Option<Regex>,
    /// Replace the request's same-named headers instead of filling gaps.
    force_override: bool,
    headers: Vec<(String, String)>,
    /// Lowercase header name → value position in `path`, for editor jumps.
    positions: HashMap<String, HeaderPosition>,
}

/// The winning header for one lowercase name, plus the source file
/// used to attribute substitution/validation errors.
struct Winner<'a> {
    /// Raw spelling from the highest-priority layer that supplied it.
    name: String,
    /// Raw value template from that layer.
    value: String,
    /// Replace same-named request headers instead of filling gaps.
    force_override: bool,
    /// Source file, for error messages.
    path: &'a Path,
    /// Value position in `path`, when the file shape could be located.
    position: Option<HeaderPosition>,
}

/// One header the rules contribute to a request, for editor previews.
/// Values keep their raw templates; `resolve::preview_inherited_headers`
/// substitutes only variables the selected environment defines.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct InheritedHeader {
    pub name: String,
    pub value: String,
    /// This rule replaces the request's same-named headers.
    pub force_override: bool,
    /// Absolute `.headers.*` file that supplied the winning value.
    pub file: String,
    /// 0-based line of the raw value token; `None` when unlocatable.
    pub line: Option<usize>,
    /// 0-based UTF-16 column of the raw value token; `None` when unlocatable.
    pub column: Option<usize>,
}

/// Compiled header rules for one `.http` file. Cheap to build: a few
/// existence checks per ancestor directory per run (no caching, like
/// environment files).
#[derive(Debug, Default)]
pub struct HeaderRules {
    layers: Vec<Layer>,
}

/// A headers map collected as ordered `(name, value)` pairs. Hand-rolled
/// deserialization (instead of `#[serde(flatten)]`, which none of the
/// three format crates support reliably and which conflicts with
/// `deny_unknown_fields`): streams every key — catching duplicate keys
/// even in JSON, where `serde_json::Value` would keep the last silently.
#[derive(Debug, Default)]
struct RawHeaders {
    entries: Vec<(String, Scalar)>,
}

impl<'de> DeserializeDerive<'de> for RawHeaders {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct HeadersVisitor;

        impl<'de> Visitor<'de> for HeadersVisitor {
            type Value = RawHeaders;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a map of header names to values")
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut entries: Vec<(String, Scalar)> = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    if entries.iter().any(|(known, _)| *known == key) {
                        return Err(de::Error::custom(format!("duplicate header {key:?}")));
                    }
                    let value = map.next_value::<Scalar>()?;
                    entries.push((key, value));
                }
                Ok(RawHeaders { entries })
            }
        }

        // Non-map inputs (string, list, …) fall through to the visitor's
        // default "invalid type" errors, naming the actual kind.
        deserializer.deserialize_map(HeadersVisitor)
    }
}

impl RawHeaders {
    /// Validate names/values and produce ordered pairs.
    fn into_pairs(self, path: &Path, where_: &str) -> Result<Vec<(String, String)>> {
        let mut seen: Vec<String> = Vec::new();
        let mut pairs = Vec::with_capacity(self.entries.len());
        for (name, value) in self.entries {
            let name = name.trim().to_string();
            if name.is_empty() {
                return Err(headers_error(path, format!("{where_}: empty header name")));
            }
            if HeaderNameCheck::from_bytes(name.as_bytes()).is_err() {
                return Err(headers_error(
                    path,
                    format!("{where_}: invalid header name {name:?}"),
                ));
            }
            let lower = name.to_ascii_lowercase();
            if seen.contains(&lower) {
                return Err(headers_error(
                    path,
                    format!("{where_}: duplicate header {name:?}"),
                ));
            }
            seen.push(lower);
            let value = value.into_string(path, where_, &name)?;
            if HeaderValueCheck::from_str(&value).is_err() {
                return Err(headers_error(
                    path,
                    format!("{where_}: invalid value for header {name:?}"),
                ));
            }
            pairs.push((name, value));
        }
        Ok(pairs)
    }
}

/// One `rules` entry. `method` accepts a single string or a list;
/// `url` is a regex pattern compiled at load time; both are optional
/// and AND-ed. Values are coerced like environment files: numbers and
/// booleans become text, `null` becomes the empty string.
#[derive(Debug, DeserializeDerive)]
#[serde(deny_unknown_fields)]
struct RawRule {
    #[serde(default)]
    method: Option<MethodMatcher>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default, rename = "override")]
    force_override: bool,
    #[serde(default)]
    headers: RawHeaders,
}

/// `method: POST` or `method: [POST, PUT]`.
#[derive(Debug, DeserializeDerive)]
#[serde(untagged)]
enum MethodMatcher {
    One(String),
    Many(Vec<String>),
}

/// String, number, boolean or null — coerced to text like environment
/// files (`json_scalar_to_string`). Mappings and sequences are captured
/// as [`Scalar::Structured`] and rejected in `into_pairs`, where the
/// header name is known. Hand-rolled via `deserialize_any` so all three
/// format crates behave identically.
#[derive(Debug)]
enum Scalar {
    Text(String),
    Number(String),
    Flag(bool),
    Nothing,
    /// A mapping or sequence where a scalar was expected. The error is
    /// raised later so it can name the offending header.
    Structured(StructuredKind),
}

/// The kind of structured value, kept solely for the error message.
#[derive(Debug, Clone, Copy)]
enum StructuredKind {
    Mapping,
    Sequence,
}

impl StructuredKind {
    fn describe(self) -> &'static str {
        match self {
            Self::Mapping => "a mapping",
            Self::Sequence => "a list",
        }
    }
}

impl<'de> DeserializeDerive<'de> for Scalar {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct ScalarVisitor;

        impl<'de> Visitor<'de> for ScalarVisitor {
            type Value = Scalar;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a string, number, boolean or null")
            }

            fn visit_str<E: de::Error>(self, text: &str) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Text(text.to_string()))
            }

            fn visit_string<E: de::Error>(self, text: String) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Text(text))
            }

            fn visit_u64<E: de::Error>(self, n: u64) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Number(n.to_string()))
            }

            fn visit_i64<E: de::Error>(self, n: i64) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Number(n.to_string()))
            }

            fn visit_u128<E: de::Error>(self, n: u128) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Number(n.to_string()))
            }

            fn visit_i128<E: de::Error>(self, n: i128) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Number(n.to_string()))
            }

            fn visit_f64<E: de::Error>(self, n: f64) -> std::result::Result<Scalar, E> {
                // serde_json's Number gives the shortest round-trip
                // text; NaN/∞ (JSON-illegal but possible from other
                // formats) fall back to plain Display.
                let text = match serde_json::Number::from_f64(n) {
                    Some(number) => number.to_string(),
                    None => n.to_string(),
                };
                Ok(Scalar::Number(text))
            }

            fn visit_bool<E: de::Error>(self, flag: bool) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Flag(flag))
            }

            fn visit_unit<E: de::Error>(self) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Nothing)
            }

            fn visit_none<E: de::Error>(self) -> std::result::Result<Scalar, E> {
                Ok(Scalar::Nothing)
            }

            /// Consume the mapping and report it later with the header
            /// name attached (a YAML value like `{{var}}` lands here).
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                while map
                    .next_entry::<de::IgnoredAny, de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(Scalar::Structured(StructuredKind::Mapping))
            }

            /// Consume the sequence and report it later with the header
            /// name attached.
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                while seq.next_element::<de::IgnoredAny>()?.is_some() {}
                Ok(Scalar::Structured(StructuredKind::Sequence))
            }

            fn visit_some<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> std::result::Result<Scalar, D::Error> {
                deserializer.deserialize_any(ScalarVisitor)
            }
        }

        deserializer.deserialize_any(ScalarVisitor)
    }
}

impl Scalar {
    fn into_string(self, path: &Path, where_: &str, name: &str) -> Result<String> {
        let text = match self {
            Scalar::Text(text) => text,
            Scalar::Number(text) => text,
            Scalar::Flag(flag) => flag.to_string(),
            Scalar::Nothing => String::new(),
            Scalar::Structured(kind) => {
                return Err(headers_error(
                    path,
                    format!(
                        "{where_}: header {name:?} is {}, not a string; \
                         header values must be plain strings - quote template \
                         values, e.g. '{{{{token}}}}'",
                        kind.describe()
                    ),
                ));
            }
        };
        if !text.contains('\n') {
            return Ok(text);
        }
        // Multi-line values are almost always a quoting mistake and
        // would fail HeaderValue validation anyway — reject with a
        // message that names the location.
        Err(headers_error(
            path,
            format!("{where_}: header values must be single-line"),
        ))
    }
}

/// The whole file: top-level headers plus conditional rules.
#[derive(Debug, DeserializeDerive)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default)]
    headers: RawHeaders,
    #[serde(default)]
    rules: Vec<RawRule>,
}

/// Build a [`HttpcError::HeadersFile`] with the file's canonical spelling.
fn headers_error(path: &Path, message: impl Into<String>) -> HttpcError {
    HttpcError::HeadersFile {
        path: path.to_path_buf(),
        message: message.into(),
    }
}

/// Load-time name/value validation against the real HTTP grammar, so a
/// bad file fails the run with a message naming the file instead of a
/// transport error mid-flight.
use reqwest::header::{HeaderName as HeaderNameCheck, HeaderValue as HeaderValueCheck};

/// Load the header rules visible to the `.http` file at `http_path`
/// (its directory plus every ancestor, nearest wins). No files → empty
/// rules; every request passes through unchanged.
pub fn load(http_path: &Path) -> Result<HeaderRules> {
    let base = discovery_base(http_path);
    let mut dirs = base.dirs;
    // Nearest → farthest, so nearer directories append later and win.
    dirs.reverse();

    let mut rules = HeaderRules::default();
    for dir in dirs {
        let Some(name) = headers_file_name(&dir) else {
            continue;
        };
        let path = dir.join(name);
        let text = std::fs::read_to_string(&path).map_err(|source| HttpcError::Io {
            path: path.clone(),
            source,
        })?;
        let raw = parse_file(&path, strip_bom(&text))?;
        // Positions scan the raw text so line 0 columns include the BOM,
        // exactly like the editor's buffer.
        let positions = header_positions::locate(&path, &text);
        rules.push_file(path, raw, positions)?;
    }
    Ok(rules)
}

/// Header-rule file present in `dir`, honoring the documented
/// `yml > yaml > json > toml` priority. Within one priority an exact-case
/// name wins over a case-variant.
fn headers_file_name(dir: &Path) -> Option<String> {
    let entries = std::fs::read_dir(dir).ok()?;
    pick_headers_file(entries.flatten().filter_map(|entry| {
        // `is_file()` follows symlinks, matching the pre-existing
        // `path.is_file()` lookup behavior.
        entry
            .path()
            .is_file()
            .then(|| entry.file_name().to_string_lossy().into_owned())
    }))
}

fn pick_headers_file(entries: impl Iterator<Item = String>) -> Option<String> {
    let entries: Vec<String> = entries.collect();
    for known in HEADERS_FILES {
        if let Some(exact) = entries.iter().find(|name| name.as_str() == known) {
            return Some(exact.clone());
        }
        if let Some(variant) = entries.iter().find(|name| name.eq_ignore_ascii_case(known)) {
            return Some(variant.clone());
        }
    }
    None
}

impl HeaderRules {
    /// Compile one file into ordered layers (top-level headers first,
    /// then each rule in file order).
    fn push_file(&mut self, path: PathBuf, raw: RawFile, positions: FilePositions) -> Result<()> {
        let FilePositions {
            top: top_positions,
            rules: mut rule_positions,
        } = positions;
        let top = raw.headers.into_pairs(&path, "headers")?;
        if !top.is_empty() {
            self.layers.push(Layer {
                path: path.clone(),
                methods: None,
                url: None,
                force_override: false,
                headers: top,
                positions: top_positions,
            });
        }
        for (index, rule) in raw.rules.into_iter().enumerate() {
            let where_ = format!("rule {index}");
            let headers = rule.headers.into_pairs(&path, &where_)?;
            let positions = if index < rule_positions.len() {
                std::mem::take(&mut rule_positions[index])
            } else {
                HashMap::new()
            };
            let methods = match rule.method {
                None => None,
                Some(MethodMatcher::One(method)) => {
                    Some(vec![uppercase_method(&path, &where_, method)?])
                }
                Some(MethodMatcher::Many(methods)) => Some(
                    methods
                        .into_iter()
                        .map(|method| uppercase_method(&path, &where_, method))
                        .collect::<Result<Vec<_>>>()?,
                ),
            };
            let url = match rule.url {
                None => None,
                Some(pattern) => Some(Regex::new(&pattern).map_err(|error| {
                    headers_error(&path, format!("{where_}: invalid url regex: {error}"))
                })?),
            };
            if headers.is_empty() {
                // A rule with no headers is dead weight but not an
                // error — matching nothing contributes nothing.
                continue;
            }
            self.layers.push(Layer {
                path: path.clone(),
                methods,
                url,
                force_override: rule.force_override,
                headers,
                positions,
            });
        }
        Ok(())
    }

    /// Apply the rules to one resolved request. Matching happens on the
    /// request's final method and URL (post `{{variable}}` substitution).
    pub fn apply(&self, request: HttpRequest, vars: &VarMap) -> Result<HttpRequest> {
        if self.layers.is_empty() {
            return Ok(request);
        }
        let winners = self.winners(&request);
        if winners.is_empty() {
            return Ok(request);
        }

        let declared = declared_names(&request);
        // One pass over the request headers: a force-override winner
        // removes every same-named pair; everything else survives in
        // its original position.
        let mut headers = Vec::with_capacity(request.headers.len() + winners.len());
        for (name, value) in request.headers {
            let replaced = winners
                .get(&name.to_ascii_lowercase())
                .is_some_and(|winner| winner.force_override);
            if !replaced {
                headers.push((name, value));
            }
        }

        let available = vars::available_vars(vars);
        for (lower, winner) in winners {
            if declared.contains(&lower) && !winner.force_override {
                // The request's own header wins; the file only fills gaps.
                continue;
            }
            // Substitute, then re-validate: the resolved value must be a
            // legal header value even though the raw template was.
            let name = vars::substitute(&winner.name, vars)
                .map_err(|error| subst_failure(winner.path, &winner.name, error, &available))?;
            let value = vars::substitute(&winner.value, vars)
                .map_err(|subst| subst_failure(winner.path, &winner.value, subst, &available))?;
            if HeaderNameCheck::from_bytes(name.as_bytes()).is_err() {
                return Err(headers_error(
                    winner.path,
                    format!(
                        "header {:?}: invalid substituted name {name:?}",
                        winner.name
                    ),
                ));
            }
            if HeaderValueCheck::from_str(&value).is_err() {
                return Err(headers_error(
                    winner.path,
                    format!(
                        "header {:?}: substituted value is not a valid header value",
                        winner.name
                    ),
                ));
            }
            headers.push((name, value));
        }

        Ok(HttpRequest { headers, ..request })
    }

    /// Lowercase name → winning header, in first-seen order. `insert`
    /// keeps an existing entry's position, so a higher-priority layer
    /// overwrites the value in place (the documented cascade). Shared by
    /// [`Self::apply`] and [`Self::preview`] so both see the same cascade.
    fn winners<'a>(&'a self, request: &HttpRequest) -> IndexMap<String, Winner<'a>> {
        let mut winners: IndexMap<String, Winner<'a>> = IndexMap::new();
        for layer in &self.layers {
            if !layer_matches(layer, request) {
                continue;
            }
            for (name, value) in &layer.headers {
                let lower = name.to_ascii_lowercase();
                winners.insert(
                    lower.clone(),
                    Winner {
                        name: name.clone(),
                        value: value.clone(),
                        force_override: layer.force_override,
                        path: &layer.path,
                        position: layer.positions.get(&lower).copied(),
                    },
                );
            }
        }
        winners
    }

    /// The headers these rules contribute to `request`, for editor
    /// previews. Selection matches [`Self::apply`]: the request's own
    /// header wins unless the winning rule has `override: true`.
    ///
    /// Values are returned as templates. When `display_vars` is provided
    /// (an environment is selected), `{{variable}}` placeholders defined
    /// there are substituted for display; unknown and `$` dynamic names
    /// stay verbatim so the preview is stable across refreshes.
    pub fn preview(
        &self,
        request: &HttpRequest,
        display_vars: Option<&VarMap>,
    ) -> Vec<InheritedHeader> {
        if self.layers.is_empty() {
            return Vec::new();
        }
        let winners = self.winners(request);
        if winners.is_empty() {
            return Vec::new();
        }
        let declared = declared_names(request);
        let display = |text: &str| match display_vars {
            Some(vars) => vars::substitute_known(text, vars),
            None => text.to_string(),
        };
        winners
            .into_iter()
            .filter(|(lower, winner)| winner.force_override || !declared.contains(lower))
            .map(|(_, winner)| InheritedHeader {
                name: display(&winner.name),
                value: display(&winner.value),
                force_override: winner.force_override,
                file: winner.path.to_string_lossy().into_owned(),
                line: winner.position.map(|position| position.line),
                column: winner.position.map(|position| position.column),
            })
            .collect()
    }
}

/// Lowercased names the request itself declares.
fn declared_names(request: &HttpRequest) -> HashSet<String> {
    request
        .headers
        .iter()
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect()
}

/// Method/URL gate for one layer.
fn layer_matches(layer: &Layer, request: &HttpRequest) -> bool {
    let method_ok = layer.methods.as_ref().is_none_or(|methods| {
        methods
            .iter()
            .any(|method| method.eq_ignore_ascii_case(&request.method))
    });
    let url_ok = layer
        .url
        .as_ref()
        .is_none_or(|url| url.is_match(&request.url));
    method_ok && url_ok
}

/// Trim, uppercase and validate a `method` entry.
fn uppercase_method(path: &Path, where_: &str, method: String) -> Result<String> {
    let method = method.trim().to_ascii_uppercase();
    if method.is_empty() {
        return Err(headers_error(
            path,
            format!("{where_}: method must be a non-empty string"),
        ));
    }
    Ok(method)
}

/// Variable failure while injecting: name the file, the offending
/// template and the available variables.
fn subst_failure(
    path: &Path,
    template: &str,
    error: vars::SubstError,
    available: &str,
) -> HttpcError {
    let detail = match error {
        vars::SubstError::Undefined(name) => {
            format!("undefined variable: {{{{{name}}}}} (available: {available})")
        }
        vars::SubstError::InvalidDynamic { name, message } => {
            format!("invalid dynamic variable {{{{{name}}}}}: {message}")
        }
    };
    headers_error(path, format!("header {template:?}: {detail}"))
}

// ---------------------------------------------------------------------------
// Format-specific parsing (the only places the format crates appear)
// ---------------------------------------------------------------------------

/// Parse `.headers.json`.
fn parse_json(path: &Path, text: &str) -> Result<RawFile> {
    serde_json::from_str(text)
        .map_err(|error| headers_error(path, format!("JSON parse error: {error}")))
}

/// Static schema reminder appended to YAML *syntax* errors. It never
/// echoes source lines, which may contain secrets.
const YAML_SCHEMA_HINT: &str = "header-rule YAML uses `rules:` with `headers:` maps (or a top-level \
     `headers:` map); `method`, `url`, `override` and `headers` must align, \
     header entries go under `headers:`, and template values must be quoted, \
     e.g. '{{token}}'";

/// Parse `.headers.yml|yaml` via serde-saphyr (pure Rust). Options
/// tuned for header values: `strict_booleans` keeps YAML 1.1 spellings
/// (`yes`/`no`/`on`/`off`) as strings instead of coercing them to
/// booleans, and duplicate keys are rejected (the default policy).
/// `.without_snippet()` keeps the error single-line with line/column
/// instead of the default multi-line snippet; syntax errors get a static
/// schema hint.
fn parse_yaml(path: &Path, text: &str) -> Result<RawFile> {
    let options = serde_saphyr::options! {
        strict_booleans: true,
    };
    serde_saphyr::from_str_with_options(text, options).map_err(|error| {
        let mut message = format!("YAML parse error: {}", error.without_snippet());
        if is_yaml_syntax_error(&error) {
            message.push_str("; hint: ");
            message.push_str(YAML_SCHEMA_HINT);
        }
        headers_error(path, message)
    })
}

/// True when serde-saphyr's error came from the underlying YAML parser
/// (syntax/indentation) rather than the typed deserialization layer.
/// Uses the public error enum, so it does not match on message text.
fn is_yaml_syntax_error(error: &serde_saphyr::Error) -> bool {
    matches!(
        error.without_snippet(),
        serde_saphyr::Error::ExternalMessage { source, .. }
            if matches!(
                source.as_ref(),
                serde_saphyr::ExternalMessageSource::Parser(_)
            )
    )
}

/// Parse `.headers.toml`. The crate's Display is a multi-line
/// rustc-style snippet; flatten it to the project's single-line style,
/// keeping location and reason.
fn parse_toml(path: &Path, text: &str) -> Result<RawFile> {
    toml::from_str(text).map_err(|error| {
        headers_error(
            path,
            format!("TOML parse error: {}", flatten_error(&error.to_string())),
        )
    })
}

/// Collapse a multi-line parser error into one line: keep non-empty
/// lines that are neither snippet rows (starting with `|`) nor source
/// echoes, joined with ": ".
fn flatten_error(display: &str) -> String {
    display
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with('|')
                && !line.starts_with("...")
                && !line.starts_with('^')
        })
        .collect::<Vec<_>>()
        .join(": ")
}

/// Dispatch on the file extension (case-insensitive; `load` only joins
/// the canonical lowercase names).
fn parse_file(path: &Path, text: &str) -> Result<RawFile> {
    let lower = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match lower.as_str() {
        "json" => parse_json(path, text),
        "toml" => parse_toml(path, text),
        // `load` only reaches here for yml/yaml names.
        _ => parse_yaml(path, text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Isolated scratch directory, cleaned up on drop (env.rs style).
    struct TempWorkspace {
        root: PathBuf,
    }

    impl TempWorkspace {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "httpc-headers-test-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        fn write(&self, relative: &str, content: &str) -> PathBuf {
            let path = self.root.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, content).unwrap();
            path
        }

        fn http(&self, relative: &str) -> PathBuf {
            self.write(relative, "### a\nGET http://x/\n")
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn request(method: &str, url: &str) -> HttpRequest {
        HttpRequest {
            name: None,
            method: method.into(),
            url: url.into(),
            headers: vec![],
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

    fn header<'a>(req: &'a HttpRequest, name: &str) -> Option<&'a str> {
        req.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn vars(pairs: &[(&str, &str)]) -> VarMap {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    // -- Parsing ------------------------------------------------------------

    #[test]
    fn all_four_formats_parse_identically() {
        let ws = TempWorkspace::new("formats");
        let yml = ws.write(
            ".headers.yml",
            "rules:\n  - method: [POST, PUT]\n    headers:\n      X-A: '1'\n      X-B: 2\n",
        );
        let yaml = ws.write(
            ".headers.yaml",
            "rules:\n  - method: POST\n    headers:\n      X-A: '1'\n",
        );
        let json = ws.write(
            ".headers.json",
            r#"{"rules":[{"method":"POST","headers":{"X-A":"1"}}]}"#,
        );
        let toml = ws.write(
            ".headers.toml",
            "[[rules]]\nmethod = \"POST\"\n[rules.headers]\nX-A = '1'\n",
        );
        for path in [yml.clone(), yaml, json, toml] {
            let text = fs::read_to_string(&path).unwrap();
            let raw = parse_file(&path, strip_bom(&text)).unwrap();
            assert_eq!(raw.rules.len(), 1, "{}", path.display());
        }
        // Extra: the yml file carries a two-method list.
        let raw = parse_file(&yml, strip_bom(&fs::read_to_string(&yml).unwrap())).unwrap();
        match raw.rules[0].method.as_ref().unwrap() {
            MethodMatcher::Many(list) => assert_eq!(list, &["POST", "PUT"]),
            other => panic!("expected a method list, got {other:?}"),
        }
    }

    #[test]
    fn top_level_headers_parse_in_every_format() {
        let ws = TempWorkspace::new("toplevel");
        let cases: [(&str, &str); 4] = [
            (".headers.yml", "headers:\n  X-A: '1'\n"),
            (".headers.yaml", "headers:\n  X-A: '1'\n"),
            (".headers.json", r#"{"headers":{"X-A":"1"}}"#),
            (".headers.toml", "[headers]\nX-A = '1'\n"),
        ];
        for (name, text) in cases {
            let path = ws.write(name, text);
            let raw = parse_file(&path, text).unwrap();
            let pairs = raw.headers.into_pairs(&path, "headers").unwrap();
            assert_eq!(pairs, vec![("X-A".into(), "1".into())], "{name}");
        }
    }

    #[test]
    fn scalars_are_coerced_like_env_files() {
        let ws = TempWorkspace::new("scalars");
        let path = ws.write(
            ".headers.json",
            r#"{"headers":{"port":8080,"debug":true,"empty":null}}"#,
        );
        let raw = parse_file(
            &path,
            r#"{"headers":{"port":8080,"debug":true,"empty":null}}"#,
        )
        .unwrap();
        let pairs = raw.headers.into_pairs(&path, "headers").unwrap();
        assert_eq!(
            pairs,
            vec![
                ("port".into(), "8080".into()),
                ("debug".into(), "true".into()),
                ("empty".into(), "".into()),
            ]
        );
    }

    #[test]
    fn array_value_is_rejected() {
        let ws = TempWorkspace::new("array");
        let path = ws.write(".headers.json", r#"{"headers":{"X-A":["1","2"]}}"#);
        let text = fs::read_to_string(&path).unwrap();
        let raw = parse_file(&path, &text).unwrap();
        let error = raw
            .headers
            .into_pairs(&path, "headers")
            .unwrap_err()
            .to_string();
        assert!(error.contains(".headers.json"), "{error}");
        assert!(error.contains("X-A"), "{error}");
        assert!(error.contains("list"), "{error}");
    }

    #[test]
    fn unquoted_yaml_template_names_header_and_suggests_quotes() {
        let ws = TempWorkspace::new("yaml-unquoted");
        ws.write(".headers.yml", "headers:\n  msisdn: {{msisdn}}\n");
        let error = load(&ws.http("api.http")).unwrap_err().to_string();
        assert!(error.contains(".headers.yml"), "{error}");
        assert!(error.contains("msisdn"), "{error}");
        assert!(error.contains("mapping"), "{error}");
        assert!(error.contains("quote"), "{error}");
        assert!(error.contains("{{token}}"), "{error}");
        // Data errors get the targeted message, not the syntax hint.
        assert!(!error.contains("hint:"), "{error}");
    }

    #[test]
    fn unquoted_template_error_does_not_echo_the_value() {
        let ws = TempWorkspace::new("yaml-secret");
        ws.write(".headers.yml", "headers:\n  Authorization: {{secret}}\n");
        let error = load(&ws.http("api.http")).unwrap_err().to_string();
        assert!(error.contains("Authorization"), "{error}");
        assert!(!error.contains("{{secret}}"), "{error}");
    }

    #[test]
    fn list_value_is_rejected_with_header_name() {
        let ws = TempWorkspace::new("yaml-list");
        ws.write(".headers.yml", "headers:\n  X-A:\n    - one\n    - two\n");
        let error = load(&ws.http("api.http")).unwrap_err().to_string();
        assert!(error.contains("X-A"), "{error}");
        assert!(error.contains("list"), "{error}");
        assert!(error.contains("quote"), "{error}");
    }

    #[test]
    fn malformed_rules_block_mapping_gets_schema_hint() {
        let ws = TempWorkspace::new("yaml-hint");
        let text = "rules:\n  - method: [POST, PUT, PATCH]\n      Content-Type: application/json\n";
        ws.write(".headers.yml", text);
        let error = load(&ws.http("api.http")).unwrap_err().to_string();
        assert!(error.contains(".headers.yml"), "{error}");
        assert!(error.contains("YAML parse error"), "{error}");
        assert!(error.contains("line"), "{error}");
        assert!(error.contains("column"), "{error}");
        assert!(error.contains("hint:"), "{error}");
        assert!(error.contains("quote"), "{error}");
        // The hint must not echo source lines that may contain secrets.
        assert!(!error.contains("Content-Type"), "{error}");
        assert!(!error.contains("application/json"), "{error}");
    }

    #[test]
    fn corrected_migu_shape_parses() {
        let ws = TempWorkspace::new("migu-shape");
        ws.write(
            ".headers.yml",
            "rules:\n  - method: [POST, PUT, PATCH]\n    headers:\n      Content-Type: application/json\n  - headers:\n      Cookie: abc123\n      Trust-Headers: msisdn\n      msisdn: '{{msisdn}}'\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("POST", "http://x/"), &vars(&[("msisdn", "123")]))
            .unwrap();
        assert!(
            out.headers
                .contains(&("Content-Type".to_string(), "application/json".to_string()))
        );
        assert!(
            out.headers
                .contains(&("Cookie".to_string(), "abc123".to_string()))
        );
        assert!(
            out.headers
                .contains(&("Trust-Headers".to_string(), "msisdn".to_string()))
        );
        assert!(
            out.headers
                .contains(&("msisdn".to_string(), "123".to_string()))
        );
    }

    #[test]
    fn bom_is_tolerated() {
        let ws = TempWorkspace::new("bom");
        let path = ws.write(".headers.json", "\u{feff}{\"headers\":{\"X-A\":\"1\"}}");
        let text = fs::read_to_string(&path).unwrap();
        parse_file(&path, strip_bom(&text)).unwrap();
    }

    #[test]
    fn unknown_fields_are_rejected_at_both_levels() {
        let ws = TempWorkspace::new("unknown");
        let file = ws.write(".headers.json", r#"{"bogus":1}"#);
        let text = fs::read_to_string(&file).unwrap();
        let error = parse_file(&file, &text).unwrap_err();
        assert!(error.to_string().contains(".headers.json"), "{error}");

        let rule = ws.write(
            ".headers.json",
            r#"{"rules":[{"headers":{"X-A":"1"},"bogus":2}]}"#,
        );
        let text = fs::read_to_string(&rule).unwrap();
        let error = parse_file(&rule, &text).unwrap_err();
        assert!(error.to_string().contains(".headers.json"), "{error}");
    }

    // -- Validation and error paths -----------------------------------------

    #[test]
    fn invalid_header_name_and_value_name_the_file() {
        let ws = TempWorkspace::new("invalid");
        let path = ws.write(".headers.json", r#"{"headers":{"Bad Name":"1"}}"#);
        let raw = parse_file(&path, r#"{"headers":{"Bad Name":"1"}}"#).unwrap();
        let error = raw.headers.into_pairs(&path, "headers").unwrap_err();
        assert!(error.to_string().contains(".headers.json"), "{error}");
        assert!(error.to_string().contains("invalid header name"), "{error}");

        let path = ws.write(".headers.json", r#"{"headers":{"X-A":"line1\nline2"}}"#);
        let raw = parse_file(&path, r#"{"headers":{"X-A":"line1\nline2"}}"#).unwrap();
        let error = raw.headers.into_pairs(&path, "headers").unwrap_err();
        assert!(
            error.to_string().contains("single-line")
                || error.to_string().contains("invalid value"),
            "{error}"
        );
    }

    #[test]
    fn invalid_regex_names_the_rule() {
        let ws = TempWorkspace::new("regex");
        ws.write(
            ".headers.json",
            r#"{"rules":[{"url":"[","headers":{"X-A":"1"}}]}"#,
        );
        // Regex compilation happens in push_file; exercise it through load.
        let http = ws.http("api.http");
        let error = load(&http).unwrap_err();
        assert!(error.to_string().contains(".headers.json"), "{error}");
        assert!(error.to_string().contains("invalid url regex"), "{error}");
    }

    #[test]
    fn empty_method_is_rejected() {
        let ws = TempWorkspace::new("emptymethod");
        ws.write(
            ".headers.json",
            r#"{"rules":[{"method":"  ","headers":{"X-A":"1"}}]}"#,
        );
        let http = ws.http("api.http");
        let error = load(&http).unwrap_err();
        assert!(
            error.to_string().contains("method must be a non-empty"),
            "{error}"
        );
    }

    #[test]
    fn duplicate_header_in_one_map_is_rejected() {
        // Hand-rolled RawHeaders deserialization streams every key, so
        // even JSON (which normally keeps the last duplicate silently)
        // rejects them at parse time.
        let ws = TempWorkspace::new("dup");
        ws.write(".headers.json", r#"{"headers":{"X-A":"1","x-a":"2"}}"#);
        let http = ws.http("api.http");
        let error = load(&http).unwrap_err().to_string();
        assert!(error.contains(".headers.json"), "{error}");
        assert!(error.contains("duplicate header"), "{error}");
    }

    #[test]
    fn toml_error_is_single_line_with_location() {
        let ws = TempWorkspace::new("tomlbroke");
        ws.write(".headers.toml", "rules = 3\n");
        let http = ws.http("api.http");
        let error = load(&http).unwrap_err().to_string();
        assert!(!error.contains('\n'), "single line: {error}");
        assert!(error.contains(".headers.toml"), "{error}");
        assert!(error.contains("line"), "{error}");
    }

    #[test]
    fn yaml_error_is_single_line_with_location() {
        let ws = TempWorkspace::new("yamlbroke");
        ws.write(".headers.yml", "rules:\n  - [unclosed\n");
        let http = ws.http("api.http");
        let error = load(&http).unwrap_err().to_string();
        assert!(!error.contains('\n'), "single line: {error}");
        assert!(error.contains(".headers.yml"), "{error}");
    }

    // -- Lookup and precedence ----------------------------------------------

    #[test]
    fn no_files_means_no_change() {
        let ws = TempWorkspace::new("empty");
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert!(out.headers.is_empty());
    }

    #[test]
    fn nearer_file_overrides_far_file_but_other_headers_survive() {
        let ws = TempWorkspace::new("nearfar");
        ws.write(
            ".headers.yml",
            "headers:\n  X-Shared: far\n  X-Far-Only: keep\n",
        );
        ws.write("sub/.headers.yml", "headers:\n  X-Shared: near\n");
        let http = ws.http("sub/api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-Shared"), Some("near"));
        assert_eq!(header(&out, "X-Far-Only"), Some("keep"));
    }

    #[test]
    fn nearer_file_without_matching_rule_does_not_block_upward() {
        let ws = TempWorkspace::new("passthrough");
        // Far rule matches GET; near rule only matches PUT.
        ws.write(
            ".headers.yml",
            "rules:\n  - method: GET\n    headers:\n      X-Top: yes\n",
        );
        ws.write(
            "sub/.headers.yml",
            "rules:\n  - method: PUT\n    headers:\n      X-Near: nope\n",
        );
        let http = ws.http("sub/api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-Top"), Some("yes"), "far file still applies");
        assert_eq!(header(&out, "X-Near"), None);
    }

    #[test]
    fn one_file_per_directory_yml_beats_toml() {
        let ws = TempWorkspace::new("onefile");
        ws.write(".headers.yml", "headers:\n  X-From: yml\n");
        ws.write(".headers.toml", "[headers]\nX-From = 'toml'\n");
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-From"), Some("yml"));
    }

    #[test]
    fn later_rules_beat_earlier_ones_in_one_file() {
        let ws = TempWorkspace::new("ruleorder");
        ws.write(
            ".headers.yml",
            "rules:\n  - headers:\n      X-V: first\n  - headers:\n      X-V: second\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-V"), Some("second"));
    }

    #[test]
    fn names_are_case_insensitive_across_layers() {
        let ws = TempWorkspace::new("case");
        ws.write(".headers.yml", "headers:\n  x-shared: lower\n");
        ws.write("sub/.headers.toml", "[headers]\nX-Shared = 'upper'\n");
        let http = ws.http("sub/api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-SHARED"), Some("upper"));
    }

    // -- Matching ------------------------------------------------------------

    #[test]
    fn method_string_list_and_case_insensitivity() {
        let ws = TempWorkspace::new("methods");
        ws.write(
            ".headers.yml",
            "rules:\n  - method: post\n    headers:\n      X-M: one\n  - method: [PUT, PATCH]\n    headers:\n      X-M: two\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("POST", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-M"), Some("one"));
        let out = rules
            .apply(request("patch", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-M"), Some("two"));
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-M"), None);
    }

    #[test]
    fn url_regex_is_unanchored_search_on_resolved_url() {
        let ws = TempWorkspace::new("urlregex");
        ws.write(
            ".headers.yml",
            "rules:\n  - url: '^https://api\\.example\\.com/v1/'\n    headers:\n      X-U: yes\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(
                request("GET", "https://api.example.com/v1/users"),
                &vars(&[]),
            )
            .unwrap();
        assert_eq!(header(&out, "X-U"), Some("yes"));
        let out = rules
            .apply(
                request("GET", "https://api.example.com/v2/users"),
                &vars(&[]),
            )
            .unwrap();
        assert_eq!(header(&out, "X-U"), None);
    }

    #[test]
    fn method_and_url_are_anded() {
        let ws = TempWorkspace::new("and");
        ws.write(
            ".headers.yml",
            "rules:\n  - method: POST\n    url: 'example'\n    headers:\n      X-A: yes\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "https://example.com/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-A"), None);
        let out = rules
            .apply(request("POST", "https://other.com/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-A"), None);
        let out = rules
            .apply(request("POST", "https://example.com/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-A"), Some("yes"));
    }

    #[test]
    fn matching_happens_after_variable_substitution() {
        let ws = TempWorkspace::new("resolved");
        ws.write(
            ".headers.yml",
            "rules:\n  - url: '/tokened/'\n    headers:\n      X-R: yes\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        // The caller substitutes before apply; here the request arrives
        // already resolved, matching the chain's call order.
        let out = rules
            .apply(request("GET", "http://x/tokened/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-R"), Some("yes"));
    }

    // -- Conflicts and variables ---------------------------------------------

    #[test]
    fn request_header_wins_by_default_and_file_still_fills_gaps() {
        let ws = TempWorkspace::new("conflict");
        ws.write(
            ".headers.yml",
            "headers:\n  Authorization: 'Bearer file'\n  X-Other: '1'\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let mut req = request("GET", "http://x/");
        req.headers
            .push(("Authorization".into(), "Bearer own".into()));
        let out = rules.apply(req, &vars(&[])).unwrap();
        assert_eq!(header(&out, "Authorization"), Some("Bearer own"));
        assert_eq!(header(&out, "X-Other"), Some("1"));
        assert_eq!(out.headers.len(), 2);
    }

    #[test]
    fn override_replaces_every_same_named_pair() {
        let ws = TempWorkspace::new("override");
        ws.write(
            ".headers.yml",
            "rules:\n  - override: true\n    headers:\n      Authorization: 'Bearer file'\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let mut req = request("GET", "http://x/");
        req.headers
            .push(("authorization".into(), "Bearer own-a".into()));
        req.headers
            .push(("Authorization".into(), "Bearer own-b".into()));
        let out = rules.apply(req, &vars(&[])).unwrap();
        let auths: Vec<_> = out
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"))
            .collect();
        assert_eq!(auths.len(), 1, "duplicates replaced: {:?}", out.headers);
        assert_eq!(auths[0].1, "Bearer file");
    }

    #[test]
    fn preview_skips_declared_headers_unless_override() {
        let ws = TempWorkspace::new("preview-declared");
        ws.write(
            ".headers.yml",
            "headers:\n  X-File: 'f'\n  X-Own: 'file'\nrules:\n  - override: true\n    headers:\n      X-Own: 'forced'\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let mut req = request("GET", "http://x/");
        req.headers.push(("X-Own".into(), "own".into()));

        let preview = rules.preview(&req, None);
        assert_eq!(preview.len(), 2, "{preview:?}");
        assert_eq!(preview[0].name, "X-File");
        assert!(!preview[0].force_override);
        assert_eq!(preview[1].name, "X-Own");
        assert_eq!(preview[1].value, "forced");
        assert!(preview[1].force_override, "override entries stay visible");
    }

    #[test]
    fn preview_keeps_templates_without_display_vars_and_resolves_known_ones() {
        let ws = TempWorkspace::new("preview-vars");
        ws.write(
            ".headers.yml",
            "headers:\n  X-Token: 'Bearer {{token}}'\n  X-Id: '{{$uuid}}'\n  X-Missing: '{{missing}}'\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let req = request("GET", "http://x/");

        let raw = rules.preview(&req, None);
        assert_eq!(raw[0].value, "Bearer {{token}}");
        assert_eq!(raw[1].value, "{{$uuid}}");
        assert_eq!(raw[2].value, "{{missing}}");
        // Positions point at the raw templates, independent of display
        // substitution.
        assert_eq!((raw[0].line, raw[0].column), (Some(1), Some(11)));
        assert_eq!((raw[1].line, raw[1].column), (Some(2), Some(8)));
        assert_eq!((raw[2].line, raw[2].column), (Some(3), Some(13)));

        let token = vars(&[("token", "t-42")]);
        let resolved = rules.preview(&req, Some(&token));
        assert_eq!(resolved[0].value, "Bearer t-42");
        assert_eq!(resolved[1].value, "{{$uuid}}", "dynamic stays raw");
        assert_eq!(resolved[2].value, "{{missing}}", "unknown stays raw");
    }

    #[test]
    fn preview_reports_source_file_and_value_position() {
        let ws = TempWorkspace::new("preview-positions");
        let yaml = ws.write(
            ".headers.yml",
            "headers:\n  X-Client: httpc\nrules:\n  - headers:\n      X-Other: '2'\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let preview = rules.preview(&request("GET", "http://x/"), None);

        assert_eq!(preview.len(), 2);
        assert_eq!(preview[0].file, yaml.to_string_lossy());
        assert_eq!(preview[0].line, Some(1));
        assert_eq!(preview[0].column, Some(12));
        assert_eq!(preview[1].file, yaml.to_string_lossy());
        assert_eq!(preview[1].line, Some(4));
        assert_eq!(preview[1].column, Some(15));
    }

    #[test]
    fn preview_positions_follow_the_winning_layer() {
        let ws = TempWorkspace::new("preview-position-cascade");
        ws.write(".headers.yml", "headers:\n  X-A: far\n");
        let near = ws.write("sub/.headers.yml", "headers:\n  X-A: near\n");
        let http = ws.write("sub/api.http", "### a\nGET http://x/\n");
        let rules = load(&http).unwrap();

        let preview = rules.preview(&request("GET", "http://x/"), None);
        assert_eq!(preview.len(), 1);
        assert_eq!(
            preview[0].file.replace('\\', "/"),
            near.to_string_lossy().replace('\\', "/")
        );
        assert_eq!(preview[0].line, Some(1));
        assert_eq!(preview[0].column, Some(7));
    }

    #[test]
    fn preview_positions_follow_later_rules_in_one_file() {
        let ws = TempWorkspace::new("preview-position-rules");
        let yaml = ws.write(
            ".headers.yml",
            "rules:\n  - headers:\n      X-V: first\n  - headers:\n      X-V: second\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();

        let preview = rules.preview(&request("GET", "http://x/"), None);
        assert_eq!(preview.len(), 1);
        assert_eq!(preview[0].file, yaml.to_string_lossy());
        assert_eq!(preview[0].line, Some(4));
        assert_eq!(preview[0].column, Some(11));
    }

    #[test]
    fn preview_keeps_nearest_winner_and_order() {
        let ws = TempWorkspace::new("preview-cascade");
        ws.write(".headers.yml", "headers:\n  X-A: far-a\n  X-B: far-b\n");
        let http = ws.write("sub/api.http", "### a\nGET http://x/\n");
        ws.write(
            "sub/.headers.yml",
            "headers:\n  X-B: near-b\n  X-C: near-c\n",
        );
        let rules = load(&http).unwrap();
        let preview = rules.preview(&request("GET", "http://x/"), None);
        let pairs: Vec<_> = preview
            .iter()
            .map(|header| (header.name.as_str(), header.value.as_str()))
            .collect();
        assert_eq!(
            pairs,
            vec![("X-A", "far-a"), ("X-B", "near-b"), ("X-C", "near-c")]
        );
    }

    #[test]
    fn preview_matches_method_and_url_like_apply() {
        let ws = TempWorkspace::new("preview-match");
        ws.write(
            ".headers.yml",
            "rules:\n  - method: POST\n    url: '/api/'\n    headers:\n      X-Api: '1'\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        assert!(
            rules
                .preview(&request("GET", "http://x/api/"), None)
                .is_empty()
        );
        assert_eq!(
            rules.preview(&request("POST", "http://x/api/"), None).len(),
            1
        );
    }

    #[test]
    fn variables_substitute_and_dynamics_are_fresh_per_request() {
        let ws = TempWorkspace::new("vars");
        ws.write(
            ".headers.yml",
            "headers:\n  Authorization: 'Bearer {{token}}'\n  X-Id: '{{$uuid}}'\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[("token", "t-42")]))
            .unwrap();
        assert_eq!(header(&out, "Authorization"), Some("Bearer t-42"));
        let first = header(&out, "X-Id").unwrap().to_string();
        assert_eq!(first.len(), 36, "uuid v4");
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[("token", "t-42")]))
            .unwrap();
        assert_ne!(
            header(&out, "X-Id"),
            Some(first.as_str()),
            "fresh per request"
        );
    }

    #[test]
    fn undefined_variable_fails_naming_file_and_template() {
        let ws = TempWorkspace::new("undef");
        ws.write(
            ".headers.yml",
            "headers:\n  Authorization: 'Bearer {{token}}'\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let error = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap_err();
        let text = error.to_string();
        assert!(text.contains(".headers.yml"), "{text}");
        assert!(text.contains("{{token}}"), "{text}");
        assert!(text.contains("available:"), "{text}");
    }

    #[test]
    fn substituted_newline_value_fails() {
        let ws = TempWorkspace::new("newline");
        ws.write(".headers.yml", "headers:\n  X-A: '{{value}}'\n");
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let error = rules
            .apply(request("GET", "http://x/"), &vars(&[("value", "a\nb")]))
            .unwrap_err();
        assert!(
            error.to_string().contains("not a valid header value"),
            "{error}"
        );
    }

    // -- Lookup mechanics ----------------------------------------------------

    #[test]
    fn relative_http_path_sees_ancestors_above_cwd() {
        let ws = TempWorkspace::new("relative");
        ws.write(".headers.yml", "headers:\n  X-Above: yes\n");
        // Build a path relative to the CWD pointing into the temp dir.
        let cwd = std::env::current_dir().unwrap();
        let http_abs = ws.root.join("deep/api.http");
        let relative = http_abs
            .strip_prefix(&cwd)
            .map(|rest| rest.to_path_buf())
            .unwrap_or_else(|_| http_abs.clone());
        fs::create_dir_all(ws.root.join("deep")).unwrap();
        fs::write(&relative, "### a\nGET http://x/\n").unwrap();
        let rules = load(&relative).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(header(&out, "X-Above"), Some("yes"));
    }

    #[test]
    fn walk_stops_at_nothing_but_keeps_working_without_files() {
        // A directory chain that runs to the filesystem root must not
        // error even when nothing matches anywhere.
        let ws = TempWorkspace::new("rootwalk");
        let http = ws.http("a/b/c/d/api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert!(out.headers.is_empty());
    }

    #[test]
    fn is_headers_file_matches_case_insensitively() {
        assert!(is_headers_file(".headers.yml"));
        assert!(is_headers_file(".HEADERS.YML"));
        assert!(is_headers_file(".Headers.Json"));
        assert!(!is_headers_file("headers.yml"));
        assert!(!is_headers_file(".headers.json.bak"));
        assert!(!is_headers_file("api.http"));
    }

    #[test]
    fn pick_headers_file_honors_priority_and_exact_case() {
        fn names(list: &[&str]) -> std::vec::IntoIter<String> {
            list.iter()
                .map(|name| (*name).to_string())
                .collect::<Vec<_>>()
                .into_iter()
        }
        assert_eq!(
            pick_headers_file(names(&[".headers.json", ".headers.yml"])),
            Some(".headers.yml".to_string())
        );
        assert_eq!(
            pick_headers_file(names(&[".HEADERS.YML"])),
            Some(".HEADERS.YML".to_string())
        );
        // Priority wins across formats; exact case only breaks ties
        // within one priority.
        assert_eq!(
            pick_headers_file(names(&[".HEADERS.YML", ".headers.json"])),
            Some(".HEADERS.YML".to_string())
        );
        assert_eq!(
            pick_headers_file(names(&[".HEADERS.YML", ".headers.yml"])),
            Some(".headers.yml".to_string())
        );
        assert_eq!(pick_headers_file(names(&["api.http"])), None);
    }

    #[test]
    fn load_reads_the_actual_case_variant_name() {
        let ws = TempWorkspace::new("upper-headers");
        ws.write(
            ".HEADERS.YML",
            "rules:\n  - headers:\n      X-Client: httpc\n",
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(
            out.headers,
            vec![("X-Client".to_string(), "httpc".to_string())]
        );
    }

    // -- The GUI's "New header rules" templates ------------------------------
    //
    // Verbatim copies of `headersTemplate()` in
    // `gui/src/editor/fileLanguage.ts`. A freshly created file must be
    // valid and already inject its header, so a template change that
    // breaks the schema fails here instead of in the user's editor.

    #[test]
    fn gui_yaml_template_parses_and_injects() {
        let ws = TempWorkspace::new("tmpl-yml");
        ws.write(
            ".headers.yml",
            r#"# Directory header rules: apply to every .http in this directory and
# below (looked up to the filesystem root; nearer directories win).
# Only one .headers.* file is used per directory (yml > yaml > json > toml).
# Headers the .http file declares win; `override: true` replaces them.

rules:
  # - method: [POST, PUT, PATCH]   # optional; string or list
  #   url: '^https://api\.example\.com/'  # optional; regex on the final URL
  #   override: false
  #   headers:
  #     Authorization: 'Bearer {{token}}'
  - headers:
      X-Client: httpc
"#,
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(
            out.headers,
            vec![("X-Client".to_string(), "httpc".to_string())]
        );
    }

    #[test]
    fn gui_json_template_parses_and_injects() {
        let ws = TempWorkspace::new("tmpl-json");
        ws.write(
            ".headers.json",
            r#"{
  "rules": [
    {
      "headers": {
        "X-Client": "httpc"
      }
    }
  ]
}
"#,
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(
            out.headers,
            vec![("X-Client".to_string(), "httpc".to_string())]
        );
    }

    #[test]
    fn gui_toml_template_parses_and_injects() {
        let ws = TempWorkspace::new("tmpl-toml");
        ws.write(
            ".headers.toml",
            r#"# Directory header rules: apply to every .http in this directory and
# below (looked up to the filesystem root; nearer directories win).
# Only one .headers.* file is used per directory (yml > yaml > json > toml).
# Headers the .http file declares win; `override = true` replaces them.

# [[rules]]
# method = ["POST", "PUT", "PATCH"]   # optional; string or list
# url = '^https://api\.example\.com/'  # optional; regex on the final URL
# override = false
# [rules.headers]
# Authorization = 'Bearer {{token}}'

[[rules]]
[rules.headers]
X-Client = "httpc"
"#,
        );
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let out = rules
            .apply(request("GET", "http://x/"), &vars(&[]))
            .unwrap();
        assert_eq!(
            out.headers,
            vec![("X-Client".to_string(), "httpc".to_string())]
        );
    }

    #[test]
    fn gui_templates_expose_jump_positions() {
        let cases = [
            (
                ".headers.yml",
                "rules:\n  # - headers:\n  #     X-Fake: nope\n  - headers:\n      X-Client: httpc\n",
            ),
            (
                ".headers.json",
                "{\n  \"rules\": [\n    {\n      \"headers\": {\n        \"X-Client\": \"httpc\"\n      }\n    }\n  ]\n}\n",
            ),
            (
                ".headers.toml",
                "[[rules]]\n[rules.headers]\nX-Client = \"httpc\"\n",
            ),
        ];
        for (name, text) in cases {
            let ws = TempWorkspace::new(&format!("tmpl-positions-{name}"));
            ws.write(name, text);
            let http = ws.http("api.http");
            let rules = load(&http).unwrap();
            let preview = rules.preview(&request("GET", "http://x/"), None);

            assert_eq!(preview.len(), 1, "{name}");
            assert_eq!(
                preview[0].file,
                ws.root.join(name).to_string_lossy(),
                "{name}"
            );
            assert!(preview[0].line.is_some(), "{name}: {preview:?}");
            assert!(preview[0].column.is_some(), "{name}: {preview:?}");
        }
    }

    // -- End to end through the public run pipeline ---------------------------

    /// Loopback server that echoes every request's headers back as the
    /// body, one `name: value` per line, so tests can assert what really
    /// went on the wire. `Drop` sends a `/__stop` sentinel and joins.
    struct EchoServer {
        port: u16,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl EchoServer {
        fn spawn() -> Self {
            use std::io::{Read, Write};
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind echo server");
            let port = listener.local_addr().expect("local addr").port();
            let handle = std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { break };
                    let mut buf = [0u8; 8192];
                    let mut read = Vec::new();
                    loop {
                        match stream.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                read.extend_from_slice(&buf[..n]);
                                // Requests in these tests carry no body.
                                if read.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let text = String::from_utf8_lossy(&read).into_owned();
                    let head = text.split("\r\n\r\n").next().unwrap_or("");
                    if head.starts_with("GET /__stop") {
                        let _ = stream.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        break;
                    }
                    // Drop the request line; echo the header lines verbatim.
                    let body = head.lines().skip(1).collect::<Vec<_>>().join("\n");
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes());
                }
            });
            Self {
                port,
                handle: Some(handle),
            }
        }

        fn url(&self, path: &str) -> String {
            format!("http://127.0.0.1:{}{}", self.port, path)
        }
    }

    impl Drop for EchoServer {
        fn drop(&mut self) {
            use std::io::{Read, Write};
            if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", self.port)) {
                let _ = stream.write_all(b"GET /__stop HTTP/1.1\r\nHost: t\r\n\r\n");
                let mut buf = [0u8; 256];
                let _ = stream.read(&mut buf);
            }
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    /// Run options that keep loopback traffic off environment proxies.
    fn local_options() -> crate::RunOptions {
        crate::RunOptions {
            exec: crate::exec::ExecOptions {
                proxy: crate::exec::ProxySetting::Direct,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// Value of header `name` as echoed by [`EchoServer`] in `body`.
    fn echoed<'a>(body: &'a str, name: &str) -> Option<&'a str> {
        body.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_str_sends_injected_headers() {
        let ws = TempWorkspace::new("e2e-single");
        let server = EchoServer::spawn();
        ws.write(
            ".headers.yml",
            "rules:\n  - method: GET\n    url: '/thing'\n    headers:\n      X-From-File: 'yes'\n",
        );
        let http = ws.write(
            "api.http",
            &format!("### a\nGET {}\n", server.url("/thing")),
        );
        let content = fs::read_to_string(&http).unwrap();
        let report = crate::run_str(&content, &http, None, None, &local_options()).await;
        assert!(report.error.is_none(), "{:?}", report.error);
        let result = report.results.into_iter().next().expect("one result");
        assert_eq!(
            header(&result.request, "X-From-File"),
            Some("yes"),
            "result carries the injected header"
        );
        let body = result.response.body_text();
        assert_eq!(
            echoed(&body, "X-From-File"),
            Some("yes"),
            "server received the header"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_str_keeps_request_own_header_over_file() {
        let ws = TempWorkspace::new("e2e-own");
        let server = EchoServer::spawn();
        ws.write(".headers.yml", "headers:\n  Authorization: 'Bearer file'\n");
        let http = ws.write(
            "api.http",
            &format!(
                "### a\nGET {}\nAuthorization: Bearer own\n",
                server.url("/x")
            ),
        );
        let content = fs::read_to_string(&http).unwrap();
        let report = crate::run_str(&content, &http, None, None, &local_options()).await;
        assert!(report.error.is_none(), "{:?}", report.error);
        let body = report.results[0].response.body_text();
        assert_eq!(
            echoed(&body, "Authorization"),
            Some("Bearer own"),
            "the request's own header is on the wire"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_all_applies_rules_per_request() {
        let ws = TempWorkspace::new("e2e-chain");
        let server = EchoServer::spawn();
        ws.write(
            ".headers.yml",
            "headers:\n  X-Trace: 'fixed'\nrules:\n  - method: POST\n    headers:\n      X-Post-Only: '1'\n",
        );
        let http = ws.write(
            "main.http",
            &format!(
                "### first\nPOST {}\n\n### second\nGET {}\n",
                server.url("/one"),
                server.url("/two")
            ),
        );
        let report = crate::run_all(&http, &local_options()).await;
        assert!(report.error.is_none(), "{:?}", report.error);
        assert_eq!(report.results.len(), 2);
        let first = report.results[0].response.body_text();
        let second = report.results[1].response.body_text();
        // Unconditional header reaches every request.
        assert_eq!(echoed(&first, "X-Trace"), Some("fixed"));
        assert_eq!(echoed(&second, "X-Trace"), Some("fixed"));
        // The method-scoped rule only matches the POST.
        assert_eq!(echoed(&first, "X-Post-Only"), Some("1"));
        assert_eq!(echoed(&second, "X-Post-Only"), None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn broken_ancestor_file_fails_the_run() {
        let ws = TempWorkspace::new("e2e-broken");
        let server = EchoServer::spawn();
        ws.write(".headers.toml", "rules = 3\n");
        let http = ws.write(
            "sub/api.http",
            &format!("### a\nGET {}\n", server.url("/x")),
        );
        let content = fs::read_to_string(&http).unwrap();
        let report = crate::run_str(&content, &http, None, None, &local_options()).await;
        let error = report.error.expect("broken file must fail the run");
        let text = error.to_string();
        assert!(text.contains(".headers.toml"), "{text}");
        assert!(!text.contains('\n'), "single line: {text}");
    }
}
