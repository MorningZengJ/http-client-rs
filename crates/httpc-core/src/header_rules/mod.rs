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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use indexmap::IndexMap;
use regex::Regex;
use reqwest::header::{HeaderName as HeaderNameCheck, HeaderValue as HeaderValueCheck};

use crate::context::{SourceStamp, StampState};
use crate::error::{HttpcError, Result};
use crate::header_positions::{self, FilePositions};
use crate::parser::HttpRequest;
use crate::paths::discovery_base;
use crate::text::strip_bom;
use crate::vars::{self, VarMap};

mod formats;
mod layer;
mod raw;

pub(crate) use formats::*;
pub(crate) use layer::*;
pub(crate) use raw::*;

#[cfg(test)]
mod tests;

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

/// Load the header rules visible to the `.http` file at `http_path`
/// (its directory plus every ancestor, nearest wins). No files → empty
/// rules; every request passes through unchanged.
///
/// Includes source positions for editor jumps. Run-only callers that
/// never preview should use [`load_without_positions`]: locating values
/// is the expensive part of loading.
pub fn load(http_path: &Path) -> Result<HeaderRules> {
    load_inner(http_path, true)
}

/// Like [`load`], but skips the source-position scan. Use this on every
/// request-execution path; positions are only consumed by
/// [`HeaderRules::preview`].
pub fn load_without_positions(http_path: &Path) -> Result<HeaderRules> {
    load_inner(http_path, false)
}

fn load_inner(http_path: &Path, want_positions: bool) -> Result<HeaderRules> {
    let base = discovery_base(http_path);
    let mut dirs = base.dirs;
    // Nearest → farthest, so nearer directories append later and win.
    dirs.reverse();
    let (rules, _, _) = load_dirs(dirs, want_positions, false)?;
    Ok(rules)
}

/// Header rules plus the metadata that makes them safely cacheable.
///
/// The editor re-resolves the same file on every keystroke; the stamps
/// let a caller revalidate with metadata alone instead of re-reading
/// every `.headers.*` candidate.
#[derive(Debug)]
pub struct HeaderRulesSnapshot {
    /// Compiled rules (including source positions for editor jumps).
    pub rules: Arc<HeaderRules>,
    /// Every candidate `.headers.*` file inspected during the load,
    /// including names that did not exist.
    pub sources: Vec<SourceStamp>,
    /// False when a candidate's metadata could not be read. Callers must
    /// not cache the snapshot: the next call may succeed.
    pub cacheable: bool,
}

/// Load the rules visible to `http_path` together with a stamp for every
/// candidate `.headers.*` file. Positions are always included: this is
/// the editor path, where previews need jump targets.
pub fn snapshot(http_path: &Path) -> Result<HeaderRulesSnapshot> {
    let base = discovery_base(http_path);
    let mut dirs = base.dirs;
    dirs.reverse();
    let (rules, sources, cacheable) = load_dirs(dirs, true, true)?;
    Ok(HeaderRulesSnapshot {
        rules: Arc::new(rules),
        sources,
        cacheable,
    })
}

/// Load one rules file per directory, farthest first, collecting the
/// stamps that make the result cacheable.
///
/// `collect_stamps` is false on execution paths: they never cache, and
/// probing every candidate would add metadata syscalls per run.
fn load_dirs(
    dirs: Vec<PathBuf>,
    want_positions: bool,
    collect_stamps: bool,
) -> Result<(HeaderRules, Vec<SourceStamp>, bool)> {
    let mut rules = HeaderRules::default();
    let mut sources = Vec::new();
    let mut cacheable = true;
    for dir in dirs {
        let scan = scan_headers_dir(&dir, collect_stamps);
        cacheable &= scan.cacheable;
        sources.extend(scan.stamps);
        let Some(path) = scan.file else {
            continue;
        };
        let text = std::fs::read_to_string(&path).map_err(|source| HttpcError::Io {
            path: path.clone(),
            source,
        })?;
        let raw = parse_file(&path, strip_bom(&text))?;
        // Positions scan the raw text so line 0 columns include the BOM,
        // exactly like the editor's buffer.
        let positions = if want_positions {
            header_positions::locate(&path, &text)
        } else {
            FilePositions::default()
        };
        rules.push_file(path, raw, positions)?;
    }
    Ok((rules, sources, cacheable))
}

/// One directory's header-rule candidates.
struct HeaderDirScan {
    /// Winning file (documented `yml > yaml > json > toml` priority).
    file: Option<PathBuf>,
    /// Stamps for every matching candidate plus canonical names that are
    /// absent, so creating or replacing any encoding invalidates.
    stamps: Vec<SourceStamp>,
    /// False when the directory or a candidate could not be inspected.
    cacheable: bool,
}

fn scan_headers_dir(dir: &Path, collect_stamps: bool) -> HeaderDirScan {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        // `headers_file_name` historically treated an unreadable
        // directory as "no rules file"; keep that, but never cache it.
        Err(_) => {
            return HeaderDirScan {
                file: None,
                stamps: Vec::new(),
                cacheable: !collect_stamps,
            };
        }
    };
    let mut names: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if is_headers_file(&name) && entry.path().is_file() {
            names.push(name);
        }
    }
    let file = pick_headers_file(names.iter().cloned()).map(|name| dir.join(name));
    if !collect_stamps {
        return HeaderDirScan {
            file,
            stamps: Vec::new(),
            cacheable: true,
        };
    }

    let mut stamps = Vec::with_capacity(names.len() + HEADERS_FILES.len());
    let mut cacheable = true;
    let mut push = |path: PathBuf| {
        let stamp = SourceStamp::probe(&path);
        if matches!(stamp.state, StampState::Unverifiable) {
            cacheable = false;
        }
        stamps.push(stamp);
    };
    for name in &names {
        push(dir.join(name));
    }
    for known in HEADERS_FILES {
        if !names.iter().any(|name| name.eq_ignore_ascii_case(known)) {
            push(dir.join(known));
        }
    }
    HeaderDirScan {
        file,
        stamps,
        cacheable,
    }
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

        for (lower, winner) in winners {
            if declared.contains(&lower) && !winner.force_override {
                // The request's own header wins; the file only fills gaps.
                continue;
            }
            // Substitute, then re-validate: the resolved value must be a
            // legal header value even though the raw template was.
            let name = vars::substitute(&winner.name, vars)
                .map_err(|error| subst_failure(winner.path, &winner.name, error, vars))?;
            let value = vars::substitute(&winner.value, vars)
                .map_err(|subst| subst_failure(winner.path, &winner.value, subst, vars))?;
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
    ///
    /// Two passes over the matched headers: the first records which
    /// occurrence wins (the nearest layer) without cloning anything but
    /// the lowercase key; the second clones only the winning name/value.
    /// Header-rule files can repeat a name across layers, and cloning
    /// every occurrence was the expensive part of a per-keystroke preview.
    fn winners<'a>(&'a self, request: &HttpRequest) -> IndexMap<String, Winner<'a>> {
        let mut slots: IndexMap<String, usize> = IndexMap::new();
        let mut flat: Vec<(&Layer, &String, &String)> = Vec::new();
        for layer in &self.layers {
            if !layer_matches(layer, request) {
                continue;
            }
            for (name, value) in &layer.headers {
                // `insert` keeps the first-seen position and replaces the
                // occurrence, so the last (nearest) layer wins.
                slots.insert(name.to_ascii_lowercase(), flat.len());
                flat.push((layer, name, value));
            }
        }

        let mut winners = IndexMap::with_capacity(slots.len());
        for (lower, index) in slots {
            let (layer, name, value) = flat[index];
            let position = layer.positions.get(&lower).copied();
            winners.insert(
                lower,
                Winner {
                    name: name.clone(),
                    value: value.clone(),
                    force_override: layer.force_override,
                    path: &layer.path,
                    position,
                },
            );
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
