//! Boundary snapshots for hook trace rows.

use serde_json::Value as JsonValue;

use crate::intercept::TraceSummary;

/// Boundary snapshot for a trace row: coordinates and sizes only —
/// never body contents (bodies may be huge or sensitive).
pub(super) fn summarize(value: &JsonValue) -> TraceSummary {
    let object = value.as_object();
    let field = |name: &str| object.and_then(|map| map.get(name));
    let headers = field("headers")
        .and_then(|value| value.as_object())
        .map(|map| map.len())
        .unwrap_or(0);
    let body_bytes = match field("body") {
        Some(JsonValue::String(text)) => text.len(),
        Some(JsonValue::Null) | None => 0,
        // Non-string bodies shouldn't occur in hook args; count the
        // serialized form so the number stays meaningful.
        Some(other) => other.to_string().len(),
    };
    TraceSummary {
        method: field("method")
            .and_then(|value| value.as_str())
            .map(str::to_string),
        url: field("url")
            .and_then(|value| value.as_str())
            .map(str::to_string),
        status: field("status")
            .and_then(|value| value.as_u64())
            .and_then(|number| u16::try_from(number).ok()),
        headers,
        body_bytes,
    }
}
