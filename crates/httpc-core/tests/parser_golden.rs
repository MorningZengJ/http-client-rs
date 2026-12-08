//! Golden parser behaviour over the committed `fixtures/` files.
//!
//! These tests are intentionally written against the public `parser`
//! surface only, so they stay valid while `parser.rs` is split into
//! submodules in Phase 1.

mod common;

use httpc_core::facade::http as parser;

#[test]
fn features_fixture_parses_requests_directives_and_file_bodies() {
    let file = parser::parse_file(common::fixture("features.http")).unwrap();

    assert_eq!(file.requests.len(), 4, "{:#?}", file.requests);
    let first = &file.requests[0];
    assert_eq!(first.name.as_deref(), Some("GET ip and extract origin"));
    assert_eq!(first.method, "GET");
    assert_eq!(first.extract.len(), 1);
    assert_eq!(first.extract[0].name, "origin");
    assert_eq!(first.extract[0].source, "json.origin");

    let form = &file.requests[1];
    assert_eq!(form.method, "POST");
    assert!(
        form.body.as_deref().unwrap_or("").contains("id = 999"),
        "{:?}",
        form.body
    );

    let from_file = &file.requests[2];
    assert_eq!(from_file.method, "POST");
    assert!(
        from_file
            .body
            .as_deref()
            .unwrap_or("")
            .contains("\"file-reference\""),
        "payload.json should be expanded into the body: {:?}",
        from_file.body
    );

    let last = &file.requests[3];
    assert_eq!(last.save_targets.len(), 1);
    assert!(last.url.contains("{{origin}}"));
}

#[test]
fn scripts_fixture_keeps_common_block_and_handler_lines() {
    let file = parser::parse_file(common::fixture("idea-scripts.http")).unwrap();

    assert!(file.common_script.is_some(), "common block must be parsed");
    assert_eq!(file.requests.len(), 2);
    let first = &file.requests[0];
    assert_eq!(first.pre_scripts.len(), 1);
    assert_eq!(first.response_scripts.len(), 1);
    assert_eq!(
        first.name.as_deref(),
        Some("Pre-request and response scripts")
    );
    // The opener line is 1-based and points at the `< {%` line.
    match &first.pre_scripts[0] {
        parser::ScriptSource::Inline { line, .. } => assert_eq!(*line, 7),
        other => panic!("expected an inline pre-script, got {other:?}"),
    }
    match &first.response_scripts[0] {
        parser::ScriptSource::Inline { line, .. } => assert_eq!(*line, 12),
        other => panic!("expected an inline response script, got {other:?}"),
    }
}

#[test]
fn select_prefers_name_then_index_then_first() {
    let file = parser::parse_file(common::fixture("features.http")).unwrap();

    let named = file
        .select(Some("GET ip and extract origin"), None)
        .unwrap();
    assert_eq!(named.line, 2);
    let indexed = file.select(None, Some(2)).unwrap();
    assert_eq!(indexed.method, "POST");
    let first = file.select(None, None).unwrap();
    assert_eq!(first.name.as_deref(), Some("GET ip and extract origin"));
    assert!(file.select(Some("missing"), None).is_err());
}
