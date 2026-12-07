//! Shared XML input validation for XPath and DOM parsing.

/// Refuse pathologically large XML before parsing it synchronously.
pub(crate) const MAX_XML_BYTES: usize = 16 * 1024 * 1024;

/// Reject DTD/entity declarations and oversized documents. `sxd` already
/// refuses unknown entities and never resolves external ones; rejecting
/// the syntax outright blocks entity-expansion payloads and keeps both
/// XML consumers on the same limits.
pub(crate) fn validate(xml: &str) -> Result<(), String> {
    if xml.len() > MAX_XML_BYTES {
        return Err(format!(
            "response body is too large for XML ({} bytes; limit {} bytes)",
            xml.len(),
            MAX_XML_BYTES
        ));
    }
    if contains_ascii_case_insensitive(xml, "<!doctype")
        || contains_ascii_case_insensitive(xml, "<!entity")
    {
        return Err("XML DTD/entity declarations are not supported".to_string());
    }
    Ok(())
}

/// Reject oversized HTML. The HTML5 parser is lenient and does not
/// resolve external entities, so only the size cap applies.
pub(crate) fn validate_html(html: &str) -> Result<(), String> {
    if html.len() > MAX_XML_BYTES {
        return Err(format!(
            "response body is too large for HTML ({} bytes; limit {} bytes)",
            html.len(),
            MAX_XML_BYTES
        ));
    }
    Ok(())
}

/// ASCII case-insensitive substring check without allocating a lowered
/// copy of a potentially large response body.
fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    let needle = needle.as_bytes();
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}
