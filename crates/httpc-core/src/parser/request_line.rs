use super::HttpVersion;

/// Split a request line into method, URL, and an optional protocol
/// version token. A leading all-alphabetic token followed by more
/// content is treated as the method; otherwise the whole line is the
/// URL and the method defaults to `GET`.
pub(crate) fn parse_request_line(
    line: &str,
) -> std::result::Result<(String, String, Option<HttpVersion>), String> {
    let (line, version) = split_protocol_suffix(line.trim())?;
    let parsed = match line.split_once(char::is_whitespace) {
        Some((first, rest))
            if !first.is_empty()
                && first.chars().all(|c| c.is_ascii_alphabetic())
                && !rest.trim().is_empty() =>
        {
            (first.to_ascii_uppercase(), rest.trim().to_string())
        }
        _ => ("GET".to_string(), line.to_string()),
    };
    Ok((parsed.0, parsed.1, version))
}

/// Split a trailing protocol token. Longest match first, so
/// `HTTP/2 (Prior Knowledge)` wins over `HTTP/2`. Only a space-separated
/// trailing token is considered; URL path segments are untouched.
pub(crate) fn split_protocol_suffix(
    line: &str,
) -> std::result::Result<(&str, Option<HttpVersion>), String> {
    const SUFFIXES: &[(&str, HttpVersion)] = &[
        (
            " HTTP/2 (Prior Knowledge)",
            HttpVersion::Http2PriorKnowledge,
        ),
        (" HTTP/3", HttpVersion::Http3),
        (" HTTP/2", HttpVersion::Http2),
        (" HTTP/1.1", HttpVersion::Http11),
        (" HTTP/1.0", HttpVersion::Http10),
    ];
    for (suffix, version) in SUFFIXES {
        if let Some(stripped) = strip_ascii_suffix(line, suffix) {
            return Ok((stripped.trim_end(), Some(*version)));
        }
    }
    // A trailing `HTTP/...`-looking token that we do not recognize is a
    // typo, not part of the URL. This matches the error users need.
    if let Some((_, token)) = line.rsplit_once(char::is_whitespace)
        && token.to_ascii_uppercase().starts_with("HTTP/")
    {
        return Err(format!("unsupported HTTP version token `{token}`"));
    }
    Ok((line, None))
}

pub(crate) fn strip_ascii_suffix<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let start = text.len().checked_sub(suffix.len())?;
    if !text.is_char_boundary(start) {
        return None;
    }
    if text[start..].eq_ignore_ascii_case(suffix) {
        Some(&text[..start])
    } else {
        None
    }
}
