//! JS failure capture, stack parsing, and the blocking error types the
//! GUI banner / CLI stderr render.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rquickjs::prelude::*;
use rquickjs::{Ctx, Error as JsError};

use crate::error::HttpcError;
use crate::intercept::{ScriptFrame, ScriptPosition};

/// A JS-side failure: `message` + parsed `frames` extracted from the
/// thrown value (via `ctx.catch()`), plus the entry file when the
/// failure happened while importing it (bootstrap records it before
/// rethrowing).
pub(super) struct JsFailure {
    message: String,
    frames: Vec<ScriptFrame>,
    pub(super) entry: Option<PathBuf>,
}

impl JsFailure {
    pub(super) fn from_js(ctx: &Ctx<'_>, error: JsError) -> Self {
        match error {
            JsError::Exception => {
                let thrown = ctx.catch();
                let (message, stack) = match thrown.as_object() {
                    Some(object) => {
                        let message = object
                            .get::<_, std::string::String>("message")
                            .unwrap_or_else(|_| value_to_string(ctx, &thrown));
                        let stack = object
                            .get::<_, std::string::String>("stack")
                            .unwrap_or_default();
                        (message, stack)
                    }
                    None => (value_to_string(ctx, &thrown), std::string::String::new()),
                };
                Self {
                    message,
                    frames: parse_stack(&stack),
                    entry: None,
                }
            }
            other => Self {
                message: other.to_string(),
                frames: Vec::new(),
                entry: None,
            },
        }
    }

    pub(super) fn with_entry(mut self, entry: Option<PathBuf>) -> Self {
        self.entry = entry;
        self
    }
}

/// Best-effort string coercion of an arbitrary thrown value (strings
/// and Errors carry their payload in `String()` / `message`).
fn value_to_string<'js>(ctx: &Ctx<'js>, value: &rquickjs::Value<'js>) -> String {
    <std::string::String as FromJs>::from_js(ctx, value.clone())
        .unwrap_or_else(|_| format!("{value:?}"))
}

/// Parse a QuickJS `.stack` string into frames. Tolerates the
/// conventional `at fn (file:line:col)` and file-only
/// `at file:line:col` shapes, Windows drive-letter colons (numbers
/// are split from the right), and skips lines that are not frames
/// (some engines prepend the error line).
pub(super) fn parse_stack(stack: &str) -> Vec<ScriptFrame> {
    stack.lines().filter_map(parse_frame).collect()
}

fn parse_frame(line: &str) -> Option<ScriptFrame> {
    let rest = line.trim().strip_prefix("at ")?.trim();
    if rest.is_empty() {
        return None;
    }
    // `fn (loc)` vs bare `loc`.
    let (function, loc) = match rest.rfind(" (") {
        Some(index) if rest.ends_with(')') => (
            Some(rest[..index].trim().to_string()),
            &rest[index + 2..rest.len() - 1],
        ),
        _ => (None, rest),
    };
    let (file, column) = split_trailing_number(loc)?;
    let (file, line) = split_trailing_number(file)?;
    Some(ScriptFrame {
        file: file.to_string(),
        line,
        column,
        function,
    })
}

/// Split `":<digits>"` off the right end of `s` — parsing from the
/// right keeps Windows drive-letter colons (`C:\x\y.js:12:5`) intact.
fn split_trailing_number(s: &str) -> Option<(&str, u32)> {
    let (head, tail) = s.rsplit_once(':')?;
    let value: u32 = tail.parse().ok()?;
    if head.is_empty() {
        None
    } else {
        Some((head, value))
    }
}

/// Whether a frame file looks like an interceptor entry (the files
/// the editor can jump to).
fn is_interceptor_file(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    lower.ends_with(".interceptor.js") || lower.ends_with(".interceptor.ts")
}

/// Internal frames the hook dispatch contributes: `<eval>`-style
/// anonymous names, plus `eval_script` — rquickjs's default filename
/// for the eval'd bootstrap/dispatch code.
fn is_internal_frame(file: &str) -> bool {
    file.is_empty() || file.contains('<') || file.contains('>') || file == "eval_script"
}

/// The frame to report as the failure position: the topmost frame in
/// the failing interceptor file (or any `*.interceptor.*` file —
/// stacks cross module boundaries), else the topmost non-internal
/// frame, else `None`.
pub(super) fn top_position(frames: &[ScriptFrame], file: &Path) -> Option<ScriptPosition> {
    let file = file.to_string_lossy();
    frames
        .iter()
        .find(|frame| frame.file == file.as_ref() || is_interceptor_file(&frame.file))
        .or_else(|| frames.iter().find(|frame| !is_internal_frame(&frame.file)))
        .map(|frame| ScriptPosition {
            line: frame.line,
            column: frame.column,
        })
}

/// Build the blocking error the GUI banner / CLI stderr will show.
/// For Rust-side failures (bad hook return types, engine init) — a JS
/// failure goes through [`js_interceptor_error`] so its stack survives
/// as structured fields.
pub(super) fn interceptor_error(file: &Path, phase: &str, detail: impl AsRef<str>) -> HttpcError {
    let detail = detail.as_ref();
    let message = if detail.is_empty() {
        phase.to_string()
    } else {
        format!("{phase}: {detail}")
    };
    HttpcError::Interceptor {
        file: file.to_path_buf(),
        message,
        phase: Some(phase.to_string()),
        position: None,
        stack: Vec::new(),
    }
}

/// A JS throw: structured phase plus the parsed stack, with the
/// topmost interceptor frame promoted to `position`. `message` keeps
/// the `"{phase}: {detail}"` shape the raw text used to embed.
pub(super) fn js_interceptor_error(file: &Path, phase: &str, failure: &JsFailure) -> HttpcError {
    let message = if failure.message.is_empty() {
        phase.to_string()
    } else {
        format!("{phase}: {}", failure.message)
    };
    HttpcError::Interceptor {
        file: file.to_path_buf(),
        message,
        phase: Some(phase.to_string()),
        position: top_position(&failure.frames, file),
        stack: failure.frames.clone(),
    }
}

pub(super) fn timeout_error(file: &Path, phase: &str, budget: Duration) -> HttpcError {
    HttpcError::Interceptor {
        file: file.to_path_buf(),
        message: format!("{phase} timed out after {}s", budget.as_secs()),
        phase: Some(phase.to_string()),
        position: None,
        stack: Vec::new(),
    }
}

/// Remap a JS stack from an inline eval to the `.http` file. The eval
/// filename is the `.http` path, so frames already carry it; their line
/// numbers are wrapper-relative and gain the script opener's offset.
pub(super) fn js_script_error(
    file: &Path,
    phase: &str,
    failure: &JsFailure,
    line_offset: usize,
) -> HttpcError {
    let file_text = file.to_string_lossy();
    let mut frames = failure.frames.clone();
    for frame in &mut frames {
        if frame.file == file_text {
            frame.line = frame.line.saturating_add(line_offset as u32);
        }
    }
    let position = frames
        .iter()
        .find(|frame| frame.file == file_text)
        .map(|frame| ScriptPosition {
            line: frame.line,
            column: frame.column,
        });
    let line = position
        .as_ref()
        .map(|position| position.line as usize)
        .unwrap_or(line_offset.saturating_add(1));
    let message = if failure.message.is_empty() {
        phase.to_string()
    } else {
        format!("{phase}: {}", failure.message)
    };
    HttpcError::Script {
        path: file.to_path_buf(),
        line,
        phase: phase.to_string(),
        message,
        position,
        stack: frames,
    }
}

/// Inline-script wall-clock timeout, attributed to the opener line.
pub(super) fn script_timeout_error(
    file: &Path,
    phase: &str,
    line: usize,
    budget: Duration,
) -> HttpcError {
    HttpcError::Script {
        path: file.to_path_buf(),
        line,
        phase: phase.to_string(),
        message: format!("{phase} timed out after {}s", budget.as_secs()),
        position: None,
        stack: Vec::new(),
    }
}
