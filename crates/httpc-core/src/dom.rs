//! XML DOM parsing into a neutral JSON tree for the JavaScript DOM
//! facade.
//!
//! The tree is intentionally small: element name, ordered attributes,
//! and children (element/text/comment/processing instruction). The JS
//! side owns mutation and sibling/parent pointers; Rust only parses and
//! validates untrusted XML.

use html5ever::parse_document;
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use sxd_document::dom::{ChildOfElement, ChildOfRoot, Element};
use sxd_document::parser;

/// One node in the neutral tree. `#[serde(tag = "type")]` produces the
/// compact shape the JS `buildDocument` helper consumes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(crate) enum DomNode {
    Document {
        children: Vec<DomNode>,
    },
    Element {
        name: String,
        attributes: Vec<(String, String)>,
        children: Vec<DomNode>,
    },
    Text {
        value: String,
    },
    Comment {
        value: String,
    },
    ProcessingInstruction {
        target: String,
        value: String,
    },
}

/// Parse `xml` into a document tree. Errors are user-facing text.
pub(crate) fn parse_xml(xml: &str) -> Result<DomNode, String> {
    crate::xml::validate(xml)?;
    let package = parser::parse(xml)
        .map_err(|error| format!("response body is not well-formed XML: {error}"))?;
    let document = package.as_document();
    Ok(DomNode::Document {
        children: document
            .root()
            .children()
            .into_iter()
            .map(root_child)
            .collect(),
    })
}

fn root_child(child: ChildOfRoot<'_>) -> DomNode {
    match child {
        ChildOfRoot::Element(element) => element_node(element),
        ChildOfRoot::Comment(comment) => DomNode::Comment {
            value: comment.text().to_string(),
        },
        ChildOfRoot::ProcessingInstruction(pi) => DomNode::ProcessingInstruction {
            target: pi.target().to_string(),
            value: pi.value().unwrap_or_default().to_string(),
        },
    }
}

fn element_child(child: ChildOfElement<'_>) -> DomNode {
    match child {
        ChildOfElement::Element(element) => element_node(element),
        ChildOfElement::Text(text) => DomNode::Text {
            value: text.text().to_string(),
        },
        ChildOfElement::Comment(comment) => DomNode::Comment {
            value: comment.text().to_string(),
        },
        ChildOfElement::ProcessingInstruction(pi) => DomNode::ProcessingInstruction {
            target: pi.target().to_string(),
            value: pi.value().unwrap_or_default().to_string(),
        },
    }
}

fn element_node(element: Element<'_>) -> DomNode {
    DomNode::Element {
        // sxd resolves prefixes to namespace URIs and keeps the local
        // part; the original prefix is not part of its DOM. The facade
        // therefore matches local names, which is the common case.
        name: element.name().local_part().to_string(),
        attributes: element
            .attributes()
            .into_iter()
            .map(|attribute| {
                (
                    attribute.name().local_part().to_string(),
                    attribute.value().to_string(),
                )
            })
            .collect(),
        children: element.children().into_iter().map(element_child).collect(),
    }
}

/// Parse HTML5 into the same neutral tree. `html5ever` inserts the
/// implicit `html`/`head`/`body` scaffolding, decodes entities, and
/// treats script/style as raw text; doctypes are not represented in the
/// DOM facade.
pub(crate) fn parse_html(html: &str) -> Result<DomNode, String> {
    crate::xml::validate_html(html)?;
    let mut bytes = html.as_bytes();
    let dom = parse_document(RcDom::default(), Default::default())
        .from_utf8()
        .read_from(&mut bytes)
        .map_err(|error| format!("response body is not valid HTML: {error}"))?;
    Ok(DomNode::Document {
        children: dom
            .document
            .children
            .borrow()
            .iter()
            .filter_map(html_node)
            .collect(),
    })
}

fn html_node(node: &Handle) -> Option<DomNode> {
    match &node.data {
        NodeData::Document => Some(DomNode::Document {
            children: node
                .children
                .borrow()
                .iter()
                .filter_map(html_node)
                .collect(),
        }),
        NodeData::Doctype { .. } => None,
        NodeData::Text { contents } => Some(DomNode::Text {
            value: contents.borrow().to_string(),
        }),
        NodeData::Comment { contents } => Some(DomNode::Comment {
            value: contents.to_string(),
        }),
        NodeData::Element { name, attrs, .. } => Some(DomNode::Element {
            name: name.local.to_string(),
            attributes: attrs
                .borrow()
                .iter()
                .map(|attribute| {
                    (
                        attribute.name.local.to_string(),
                        attribute.value.to_string(),
                    )
                })
                .collect(),
            children: node
                .children
                .borrow()
                .iter()
                .filter_map(html_node)
                .collect(),
        }),
        NodeData::ProcessingInstruction { target, contents } => {
            Some(DomNode::ProcessingInstruction {
                target: target.to_string(),
                value: contents.to_string(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(xml: &str) -> DomNode {
        parse_xml(xml).expect("valid XML")
    }

    #[test]
    fn parses_elements_attributes_and_text() {
        let tree = document(r#"<root id="1"><item>A</item><item>B</item></root>"#);
        let DomNode::Document { children } = tree else {
            panic!("expected document");
        };
        let DomNode::Element {
            name,
            attributes,
            children,
        } = &children[0]
        else {
            panic!("expected element");
        };
        assert_eq!(name, "root");
        assert_eq!(attributes, &vec![("id".to_string(), "1".to_string())]);
        assert_eq!(children.len(), 2);
        assert_eq!(
            children[0],
            DomNode::Element {
                name: "item".to_string(),
                attributes: vec![],
                children: vec![DomNode::Text {
                    value: "A".to_string()
                }],
            }
        );
    }

    #[test]
    fn preserves_comments() {
        let tree = document("<root><!-- hi --></root>");
        let DomNode::Document { children } = tree else {
            panic!("expected document");
        };
        let DomNode::Element { children, .. } = &children[0] else {
            panic!("expected element");
        };
        assert_eq!(
            children[0],
            DomNode::Comment {
                value: " hi ".to_string()
            }
        );
    }

    #[test]
    fn rejects_dtd_entities_and_malformed_xml() {
        let error = parse_xml("<!DOCTYPE root><root/>").unwrap_err();
        assert!(error.contains("DTD"), "{error}");
        let error = parse_xml("<root>").unwrap_err();
        assert!(error.contains("not well-formed XML"), "{error}");
    }

    #[test]
    fn parses_html_with_implicit_structure_and_entities() {
        let tree = parse_html("<!doctype html><p class=\"a\">A &amp; B</p>").unwrap();
        let DomNode::Document { children } = tree else {
            panic!("expected document");
        };
        assert_eq!(children.len(), 1);
        let DomNode::Element {
            name,
            children: html_children,
            ..
        } = &children[0]
        else {
            panic!("expected html element");
        };
        assert_eq!(name, "html");

        let body = html_children
            .iter()
            .find_map(|child| match child {
                DomNode::Element { name, children, .. } if name == "body" => Some(children),
                _ => None,
            })
            .expect("implicit body");
        let paragraph = body
            .iter()
            .find_map(|child| match child {
                DomNode::Element {
                    name,
                    attributes,
                    children,
                } if name == "p" => Some((attributes, children)),
                _ => None,
            })
            .expect("paragraph");
        assert_eq!(paragraph.0, &vec![("class".to_string(), "a".to_string())]);
        assert_eq!(
            paragraph.1,
            &vec![DomNode::Text {
                value: "A & B".to_string()
            }]
        );
    }

    fn find_element<'a>(nodes: &'a [DomNode], name: &str) -> Option<&'a [DomNode]> {
        for node in nodes {
            if let DomNode::Element {
                name: node_name,
                children,
                ..
            } = node
            {
                if node_name == name {
                    return Some(children);
                }
                if let Some(found) = find_element(children, name) {
                    return Some(found);
                }
            }
        }
        None
    }

    #[test]
    fn html_raw_text_and_malformed_markup_are_tolerated() {
        let tree = parse_html("<script>if (a < b) {}</script><p>open").unwrap();
        let DomNode::Document { children } = tree else {
            panic!("expected document");
        };
        let script = find_element(&children, "script").expect("script element");
        assert_eq!(
            script,
            &[DomNode::Text {
                value: "if (a < b) {}".to_string()
            }]
        );
        assert!(find_element(&children, "p").is_some());
    }
}
