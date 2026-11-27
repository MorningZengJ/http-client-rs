//! Small shared helpers for text, JSON, and line-ending normalization.
//!
//! Dependency-light so the parser, environment loader, analyzer, and
//! interceptor engine can all use them without pulling in unrelated
//! logic.

use std::borrow::Cow;

use serde_json::Value;

/// Index just past the `}` matching the `{` at `open - 1` (string- and
/// escape-aware); the end of the text when unbalanced.
///
/// `open` is the index **just after** the opening `{`, matching how both
/// the environment loader and the editor-navigation module call it.
pub(crate) fn json_block_end(text: &str, open: usize) -> usize {
    let mut depth = 1usize;
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in text[open..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return open + i;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// Stringify a JSON value for use as a variable value: strings as-is,
/// numbers/bools via their natural text, `null` as an empty string, and
/// objects/arrays as compact JSON (uncommon, but kept lossless).
pub(crate) fn json_scalar_to_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Strip a leading UTF-8 BOM (Windows editors add one); otherwise the
/// input unchanged.
pub(crate) fn strip_bom(content: &str) -> &str {
    content.strip_prefix('\u{feff}').unwrap_or(content)
}

/// Normalize CRLF/CR line endings to `\n`. Borrows the input when there
/// is no `\r`, so LF-only files avoid a full copy.
pub(crate) fn normalize_line_endings(content: &str) -> Cow<'_, str> {
    if content.contains('\r') {
        Cow::Owned(content.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_scalars_stringify_predictably() {
        assert_eq!(json_scalar_to_string(&serde_json::json!("x")), "x");
        assert_eq!(json_scalar_to_string(&serde_json::json!(5)), "5");
        assert_eq!(json_scalar_to_string(&serde_json::json!(true)), "true");
        assert_eq!(json_scalar_to_string(&serde_json::json!(null)), "");
        assert_eq!(
            json_scalar_to_string(&serde_json::json!({"a":1})),
            r#"{"a":1}"#
        );
    }
}

