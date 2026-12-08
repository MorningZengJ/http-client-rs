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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_accepts_plain_and_empty_xml() {
        assert!(validate("").is_ok());
        assert!(validate("<root><item>1</item></root>").is_ok());
    }

    #[test]
    fn validate_rejects_dtd_and_entity_declarations_case_insensitively() {
        assert!(validate("<!DOCTYPE root><root/>").is_err());
        assert!(validate("<!doctype root><root/>").is_err());
        assert!(validate("<!ENTITY x \"y\"><root/>").is_err());
    }

    #[test]
    fn validate_rejects_oversized_documents() {
        let oversized = "x".repeat(MAX_XML_BYTES + 1);
        let error = validate(&oversized).unwrap_err();
        assert!(error.contains("too large for XML"), "{error}");

        let error = validate_html(&oversized).unwrap_err();
        assert!(error.contains("too large for HTML"), "{error}");
    }

    #[test]
    fn validate_html_only_enforces_the_size_cap() {
        assert!(validate_html("<!doctype html><html></html>").is_ok());
    }

    #[test]
    fn contains_ascii_case_insensitive_matches_any_case() {
        assert!(contains_ascii_case_insensitive(
            "a <!DOCTYPE x",
            "<!doctype"
        ));
        assert!(contains_ascii_case_insensitive(
            "A <!DoCtYpE X",
            "<!DOCTYPE"
        ));
        assert!(!contains_ascii_case_insensitive("<!doctype", "<!entity"));
    }
}
