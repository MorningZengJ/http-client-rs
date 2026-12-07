//! XPath 1.0 evaluation against an XML response body.
//!
//! `sxd-xpath` is deliberately isolated here: it is small, pure Rust,
//! and resolves no external entities. A future replacement (for example
//! an actively maintained XPath 3 engine) only has to keep
//! [`evaluate`] and [`XPathResult`] intact.

use sxd_document::parser;
use sxd_xpath::Value;

/// A scalar or node-set XPath result.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum XPathResult {
    /// Node string values in document order.
    Nodes(Vec<String>),
    String(String),
    Boolean(bool),
    Number(f64),
}

impl XPathResult {
    /// JSON shape used by the `xpath()` script helper.
    pub(crate) fn to_json(&self) -> serde_json::Value {
        match self {
            XPathResult::Nodes(nodes) => serde_json::Value::Array(
                nodes
                    .iter()
                    .map(|node| serde_json::Value::String(node.clone()))
                    .collect(),
            ),
            XPathResult::String(value) => serde_json::Value::String(value.clone()),
            XPathResult::Boolean(value) => serde_json::Value::Bool(*value),
            XPathResult::Number(value) => serde_json::json!(value),
        }
    }
}

/// Evaluate `expression` against `xml`. Errors are user-facing text.
pub(crate) fn evaluate(xml: &str, expression: &str) -> Result<XPathResult, String> {
    crate::xml::validate(xml)?;
    let package = parser::parse(xml)
        .map_err(|error| format!("response body is not well-formed XML: {error}"))?;
    let document = package.as_document();
    let value = sxd_xpath::evaluate_xpath(&document, expression)
        .map_err(|error| format!("XPath expression {expression:?} failed: {error}"))?;
    Ok(match value {
        Value::Nodeset(nodes) => XPathResult::Nodes(
            nodes
                .document_order()
                .into_iter()
                .map(|node| node.string_value())
                .collect(),
        ),
        Value::String(value) => XPathResult::String(value),
        Value::Boolean(value) => XPathResult::Boolean(value),
        Value::Number(value) => XPathResult::Number(value),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<root><item id="1">A</item><item id="2">B</item></root>"#;

    #[test]
    fn selects_nodes_in_document_order() {
        assert_eq!(
            evaluate(XML, "//item").unwrap(),
            XPathResult::Nodes(vec!["A".into(), "B".into()])
        );
        assert_eq!(
            evaluate(XML, "//item/@id").unwrap(),
            XPathResult::Nodes(vec!["1".into(), "2".into()])
        );
    }

    #[test]
    fn supports_scalar_results() {
        assert_eq!(
            evaluate(XML, "count(//item)").unwrap(),
            XPathResult::Number(2.0)
        );
        assert_eq!(
            evaluate(XML, "boolean(//missing)").unwrap(),
            XPathResult::Boolean(false)
        );
        assert_eq!(
            evaluate(XML, "string(//item[1])").unwrap(),
            XPathResult::String("A".into())
        );
    }

    #[test]
    fn no_match_is_an_empty_nodeset() {
        assert_eq!(
            evaluate(XML, "//missing").unwrap(),
            XPathResult::Nodes(Vec::new())
        );
    }

    #[test]
    fn malformed_xml_and_bad_expressions_are_explained() {
        let error = evaluate("<root>", "//item").unwrap_err();
        assert!(error.contains("not well-formed XML"), "{error}");
        let error = evaluate(XML, "//[").unwrap_err();
        assert!(error.contains("failed"), "{error}");
    }

    #[test]
    fn dtd_and_entities_are_rejected() {
        let error = evaluate(
            r#"<!DOCTYPE root [<!ENTITY x "boom">]><root>&x;</root>"#,
            "/root",
        )
        .unwrap_err();
        assert!(error.contains("DTD"), "{error}");
    }

    #[test]
    fn json_shape_matches_the_script_helper() {
        assert_eq!(
            XPathResult::Nodes(vec!["a".into(), "b".into()]).to_json(),
            serde_json::json!(["a", "b"])
        );
        assert_eq!(
            XPathResult::Boolean(true).to_json(),
            serde_json::json!(true)
        );
        assert_eq!(XPathResult::Number(2.0).to_json(), serde_json::json!(2.0));
    }
}
