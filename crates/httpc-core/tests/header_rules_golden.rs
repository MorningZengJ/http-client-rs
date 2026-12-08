//! Golden directory-header-rule behaviour through the public facade.

mod common;

use httpc_core::facade::editor::{
    VarMap, load_resolution, preview_inherited_headers, resolve_request,
};
use httpc_core::facade::http as parser;

fn request_for(
    content: &str,
    http_path: &std::path::Path,
) -> httpc_core::facade::http::HttpRequest {
    parser::parse_str(content, http_path)
        .unwrap()
        .requests
        .into_iter()
        .next()
        .unwrap()
}

#[test]
fn yaml_headers_apply_and_expose_preview_positions() {
    let dir = common::TempDir::new("headers-yaml");
    dir.write(
        ".headers.yml",
        "headers:\n  X-Client: httpc\nrules:\n  - headers:\n      X-Other: '2'\n",
    );
    let http = dir.write("api.http", "### a\nGET http://x/\n");

    let resolution = load_resolution(&http, None).unwrap();
    let request = request_for("GET http://x/\n", &http);
    let resolved = resolve_request(&request, &resolution.vars, &resolution.headers).unwrap();

    let header = |name: &str| {
        resolved
            .headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(header("X-Client"), Some("httpc"));
    assert_eq!(header("X-Other"), Some("2"));

    let preview =
        preview_inherited_headers("### a\nGET http://x/\n", &http, &resolution.vars, None).unwrap();
    assert_eq!(preview.blocks.len(), 1);
    let headers = &preview.blocks[0].headers;
    assert_eq!(headers.len(), 2);
    assert_eq!(headers[0].name, "X-Client");
    assert_eq!(headers[0].value, "httpc");
    assert_eq!((headers[0].line, headers[0].column), (Some(1), Some(12)));
    assert_eq!(headers[1].name, "X-Other");
    assert_eq!((headers[1].line, headers[1].column), (Some(4), Some(15)));
}

#[test]
fn json_headers_apply_before_a_toml_sibling() {
    let dir = common::TempDir::new("headers-json");
    dir.write(".headers.json", r#"{"headers":{"X-Source":"json"}}"#);
    dir.write(".headers.toml", "[headers]\nX-Source = \"toml\"\n");
    let http = dir.write("api.http", "GET http://x/\n");

    let resolution = load_resolution(&http, None).unwrap();
    let request = request_for("GET http://x/\n", &http);
    let resolved = resolve_request(&request, &resolution.vars, &resolution.headers).unwrap();
    let value = resolved
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("X-Source"))
        .map(|(_, value)| value.as_str());
    assert_eq!(value, Some("json"), "json outranks toml");
}

#[test]
fn nearest_directory_wins_and_templates_resolve() {
    let dir = common::TempDir::new("headers-nearest");
    dir.write(".headers.yml", "headers:\n  X-Layer: far\n");
    let sub = dir.write("sub/.headers.yml", "headers:\n  X-Layer: near\n");
    assert!(sub.exists());
    let http = dir.write("sub/api.http", "GET http://x/\n");

    let resolution = load_resolution(&http, None).unwrap();
    let request = request_for("GET http://x/\n", &http);
    let resolved = resolve_request(&request, &resolution.vars, &resolution.headers).unwrap();
    let value = resolved
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("X-Layer"))
        .map(|(_, value)| value.as_str());
    assert_eq!(value, Some("near"));

    let mut vars = VarMap::new();
    vars.insert("token".into(), "t-42".into());
    let templated = dir.write(
        "sub/.headers.yml",
        "headers:\n  Authorization: 'Bearer {{token}}'\n",
    );
    assert!(templated.exists());
    let resolution = load_resolution(&http, None).unwrap();
    let resolved = resolve_request(&request, &vars, &resolution.headers).unwrap();
    let value = resolved
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("Authorization"))
        .map(|(_, value)| value.as_str());
    assert_eq!(value, Some("Bearer t-42"));
}
