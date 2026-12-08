use std::sync::OnceLock;

use crate::exec::ExecResponse;
use crate::text::json_scalar_to_string;

/// Lazily decoded views over one response body.
///
/// A request may carry several `> name = source` rules, and handler
/// payloads also need the text body. Decoding UTF-8 (and parsing JSON)
/// once per response instead of once per rule avoids copying the whole
/// body repeatedly for large responses.
pub(crate) struct ResponseView<'a> {
    response: &'a ExecResponse,
    text: OnceLock<String>,
    json: OnceLock<std::result::Result<serde_json::Value, String>>,
}

impl<'a> ResponseView<'a> {
    pub(crate) fn new(response: &'a ExecResponse) -> Self {
        Self {
            response,
            text: OnceLock::new(),
            json: OnceLock::new(),
        }
    }

    /// Body decoded as UTF-8 (lossy), computed once.
    pub(crate) fn text(&self) -> &str {
        self.text.get_or_init(|| self.response.body_text())
    }

    /// Body parsed as JSON, computed once. The error string is the same
    /// one a single `json.` extraction reports.
    pub(crate) fn json(&self) -> std::result::Result<&serde_json::Value, String> {
        match self.json.get_or_init(|| {
            serde_json::from_slice(&self.response.body)
                .map_err(|err| format!("response body is not JSON: {err}"))
        }) {
            Ok(value) => Ok(value),
            Err(message) => Err(message.clone()),
        }
    }

    fn response(&self) -> &ExecResponse {
        self.response
    }
}

/// Evaluate an extraction source against a response. The error string is
/// shown to the user as the failure reason.
///
/// Convenience wrapper for one-off callers; prefer [`evaluate_source_view`]
/// when several sources share a response.
#[cfg(test)]
pub(crate) fn evaluate_source(
    source: &str,
    response: &ExecResponse,
) -> std::result::Result<String, String> {
    evaluate_source_view(source, &ResponseView::new(response))
}

/// [`evaluate_source`] against a shared view.
pub(crate) fn evaluate_source_view(
    source: &str,
    view: &ResponseView<'_>,
) -> std::result::Result<String, String> {
    let response = view.response();
    if source == "body" {
        return Ok(view.text().to_string());
    }
    if let Some(header_name) = source.strip_prefix("header.") {
        return response
            .header(header_name)
            .map(str::to_string)
            .ok_or_else(|| format!("response has no header {header_name:?}"));
    }
    if let Some(json_path) = source.strip_prefix("json.") {
        let root = view.json()?;
        let mut current = root;
        for segment in json_path.split('.') {
            current = if let Some(object) = current.as_object() {
                object
                    .get(segment)
                    .ok_or_else(|| format!("JSON has no field {segment:?}"))?
            } else if let Some(array) = current.as_array() {
                let index: usize = segment
                    .parse()
                    .map_err(|_| format!("{segment:?} is not an array index"))?;
                array
                    .get(index)
                    .ok_or_else(|| format!("array index {index} out of bounds"))?
            } else {
                return Err(format!("cannot descend into {segment:?} of a JSON scalar"));
            };
        }
        return Ok(json_scalar_to_string(current));
    }
    if let Some(expression) = source.strip_prefix("xpath.") {
        let xml = std::str::from_utf8(&response.body)
            .map_err(|_| "response body is not valid UTF-8 XML".to_string())?;
        return match crate::xpath::evaluate(xml, expression)? {
            crate::xpath::XPathResult::Nodes(nodes) if nodes.is_empty() => {
                Err(format!("XPath expression {expression:?} matched no nodes"))
            }
            crate::xpath::XPathResult::Nodes(nodes) => Ok(nodes[0].clone()),
            crate::xpath::XPathResult::String(value) => Ok(value),
            crate::xpath::XPathResult::Boolean(value) => Ok(value.to_string()),
            crate::xpath::XPathResult::Number(value) => Ok(value.to_string()),
        };
    }
    Err(
        "source must be `body`, `header.<name>`, `json.<path>`, or `xpath.<expression>`"
            .to_string(),
    )
}
