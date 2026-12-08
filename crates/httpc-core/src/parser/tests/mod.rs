use std::time::Duration;

use super::*;
use crate::test_support::TempDir;

fn parse(content: &str) -> HttpFile {
    parse_str(content, "test.http").expect("parse should succeed")
}

#[test]
fn parses_multiple_named_requests() {
    let file = parse(
        "### first one\n\
             POST http://a/x\n\
             Content-Type: application/json\n\
             \n\
             {\"a\":1}\n\
             \n\
             ### second\n\
             GET http://b/y\n",
    );
    assert_eq!(file.requests.len(), 2);
    assert_eq!(file.requests[0].name.as_deref(), Some("first one"));
    assert_eq!(file.requests[0].method, "POST");
    assert_eq!(file.requests[0].url, "http://a/x");
    assert_eq!(
        file.requests[0].headers,
        vec![("Content-Type".to_string(), "application/json".to_string())]
    );
    assert_eq!(file.requests[0].body.as_deref(), Some("{\"a\":1}"));
    assert_eq!(file.requests[1].name.as_deref(), Some("second"));
    assert_eq!(file.requests[1].method, "GET");
    assert_eq!(file.requests[1].body, None);
}

#[test]
fn parses_leading_unnamed_request() {
    let file = parse("GET http://a/\n### named\nGET http://b/\n");
    assert_eq!(file.requests.len(), 2);
    assert_eq!(file.requests[0].name, None);
    assert_eq!(file.requests[1].name.as_deref(), Some("named"));
}

#[test]
fn blocks_report_last_header_line() {
    let blocks = parse_str_blocks(
        "### one\n\
             POST http://a/x\n\
             # comment\n\
             X-A: 1\n\
             >> out.json\n\
             X-B: 2\n\
             \n\
             {\"a\":1}\n\
             ### two\n\
             GET http://b/\n",
        "test.http",
    )
    .unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].header_end_line, 6);
    assert_eq!(blocks[1].header_end_line, 10);
}

#[test]
fn blocks_without_headers_anchor_at_request_line() {
    let blocks =
        parse_str_blocks("### one\n# before\nGET http://a/\n\nbody\n", "test.http").unwrap();
    assert_eq!(blocks[0].header_end_line, 3);
}

#[test]
fn blocks_anchor_before_blank_line() {
    let blocks = parse_str_blocks("POST http://a/\nX-A: 1\nX-B: 2\n\nbody\n", "test.http").unwrap();
    assert_eq!(blocks[0].header_end_line, 3);
}

#[test]
fn parse_str_blocks_skips_body_file_reads() {
    // A preview must not fail because a body `< file` reference cannot
    // be read: it never needs the body.
    let blocks = parse_str_blocks(
        "POST http://a/\nContent-Type: text/plain\n\n< ./definitely-missing.txt\n",
        "test.http",
    )
    .unwrap();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].request.body, None);
}

#[test]
fn handles_crlf_and_bom() {
    let file = parse("\u{feff}### r\nPOST http://a/\r\nX-Test: 1\r\n\r\nbody\r\n");
    assert_eq!(file.requests.len(), 1);
    assert_eq!(file.requests[0].method, "POST");
    assert_eq!(file.requests[0].headers[0].1, "1");
    // Body keeps LF-only line endings; trailing structural blank lines
    // are dropped.
    assert_eq!(file.requests[0].body.as_deref(), Some("body"));
}

#[test]
fn comments_before_body_stripped_but_inside_body_kept() {
    let file = parse(
        "### c\n\
             # hash comment\n\
             // slash comment\n\
             GET http://a/\n\
             # another\n\
             X-A: 1\n\
             \n\
             // leading comment stripped\n\
             body line\n\
             // kept inside body\n",
    );
    let req = &file.requests[0];
    assert_eq!(req.headers, vec![("X-A".to_string(), "1".to_string())]);
    assert_eq!(req.body.as_deref(), Some("body line\n// kept inside body"));
}

#[test]
fn parses_save_directives_anywhere() {
    let file = parse(
        "GET http://a/\n\
             Accept: application/json\n\
             >> out.json\n\
             \n\
             // comment\n\
             >>! forced.json\n\
             <> alias-out.json\n",
    );
    let req = &file.requests[0];
    assert_eq!(
        req.save_targets,
        vec![
            SaveTarget {
                path: "out.json".into(),
                force: false
            },
            SaveTarget {
                path: "forced.json".into(),
                force: true
            },
        ],
        "a <> line is a response reference, never a save target"
    );
    assert_eq!(req.body, None, ">>/<> lines are never body content");
    assert_eq!(req.headers.len(), 1);
}

#[test]
fn response_reference_lines_are_consumed_not_saved() {
    // `<>` before the request line, in the header section, at the
    // start of the body and mid-body: eaten everywhere, never a save
    // target, never body content.
    let file = parse(
        "<> before-req.json\n\
             GET http://a/\n\
             Accept: application/json\n\
             <> in-headers.json\n\
             \n\
             <> body-start.json\n\
             body line\n\
             <> mid-body.json\n",
    );
    let req = &file.requests[0];
    assert!(
        req.save_targets.is_empty(),
        "response references are not save targets: {:?}",
        req.save_targets
    );
    assert_eq!(req.body.as_deref(), Some("body line"));
    assert_eq!(req.headers.len(), 1);

    // A bare `<>` with no path keeps its old behaviour (not consumed).
    let bare = parse("GET http://a/\n\n<>\n");
    assert_eq!(bare.requests[0].body.as_deref(), Some("<>"));
}

#[test]
fn response_reference_paths_lists_distinct_bare_paths() {
    let content = "<> before.json\n\
                       GET http://a/\n\
                       <>   spaced.json  \n\
                       <> before.json\n\
                       <>\n\
                       <>   \n\
                       > token = body\n\
                       >> save.json\n\
                       < body.json\n";
    assert_eq!(
        response_reference_paths(content),
        vec!["before.json", "spaced.json"],
        "trimmed, deduped, and independent from >> / < / > lines"
    );
    assert!(response_reference_paths("GET http://a/\n").is_empty());
}

#[test]
fn parses_extract_directives() {
    let file = parse(
        "GET http://a/\n\
             > token = json.data.token\n\
             \n\
             body\n\
             > raw = body\n",
    );
    let req = &file.requests[0];
    assert_eq!(
        req.extract,
        vec![
            ExtractRule {
                name: "token".into(),
                source: "json.data.token".into()
            },
            ExtractRule {
                name: "raw".into(),
                source: "body".into()
            },
        ]
    );
    assert_eq!(req.body.as_deref(), Some("body"));
}

#[test]
fn parses_inline_pre_and_response_scripts() {
    let file = parse(
        "< {% request.variables.set(\"pet\", \"Bella\") %}\n\
             POST http://a/pets/{{pet}}\n\
             Content-Type: application/json\n\
             > {%\n\
             client.test(\"ok\", () => client.assert(response.status === 200));\n\
             %}\n\
             \n\
             {\"name\":\"Bella\"}\n",
    );
    let request = &file.requests[0];
    assert_eq!(request.pre_scripts.len(), 1);
    assert_eq!(request.response_scripts.len(), 1);
    assert_eq!(request.body.as_deref(), Some("{\"name\":\"Bella\"}"));

    match &request.pre_scripts[0] {
        ScriptSource::Inline { source, line } => {
            assert_eq!(*line, 1);
            assert!(source.contains("request.variables.set"), "{source:?}");
        }
        other => panic!("expected inline pre-script, got {other:?}"),
    }
    match &request.response_scripts[0] {
        ScriptSource::Inline { source, line } => {
            assert_eq!(*line, 4);
            assert!(source.contains("client.test"), "{source:?}");
            assert!(!source.contains("%}"), "closing marker must be stripped");
        }
        other => panic!("expected inline response script, got {other:?}"),
    }
}

#[test]
fn hash_separator_inside_script_does_not_split_the_block() {
    let file = parse(
        "GET http://a/\n\
             > {%\n\
             ### still javascript\n\
             const x = 1;\n\
             %}\n\
             ### next\n\
             GET http://b/\n",
    );
    assert_eq!(file.requests.len(), 2);
    assert_eq!(file.requests[0].response_scripts.len(), 1);
}

#[test]
fn misplaced_scripts_are_rejected() {
    match parse_str("> {%\nclient.log(1);\n%}\nGET http://a/\n", "t.http").unwrap_err() {
        HttpcError::Parse { line, message, .. } => {
            assert_eq!(line, 1);
            assert!(message.contains("after the request line"), "{message}");
        }
        other => panic!("unexpected error: {other}"),
    }
    match parse_str("GET http://a/\n< {%\nclient.log(1);\n%}\n", "t.http").unwrap_err() {
        HttpcError::Parse { line, message, .. } => {
            assert_eq!(line, 2);
            assert!(message.contains("before the request line"), "{message}");
        }
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn unterminated_script_reports_opening_line() {
    let err = parse_str("GET http://a/\n> {%\nclient.log(1);\n", "t.http").unwrap_err();
    match err {
        HttpcError::Parse { line, message, .. } => {
            assert_eq!(line, 2);
            assert!(message.contains("missing `%}`"), "{message}");
        }
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn script_line_ranges_cover_openers_and_closers() {
    let content = "GET http://a/\n> {%\nclient.log(1);\n%}\n### next\nGET http://b/\n";
    assert_eq!(script_line_ranges(content), vec![(1, 3)]);

    let same_line = "GET http://a/\n> {% client.log(1); %}\n";
    assert_eq!(script_line_ranges(same_line), vec![(1, 1)]);

    // Unterminated: the range runs to EOF so scanners stay out of JS.
    let unterminated = "GET http://a/\n> {%\nclient.log(1);\n";
    assert_eq!(script_line_ranges(unterminated), vec![(1, 2)]);

    // File-level common block: its JS must also be excluded from
    // `.http` diagnostics/completions.
    let common = "={%\nimport { x } from './m.js';\n%}\nGET http://a/\n";
    assert_eq!(script_line_ranges(common), vec![(0, 2)]);
}

#[test]
fn common_script_fast_path_borrows_without_a_block() {
    let path = Path::new("api.http");
    let (text, script) = extract_common_script("GET http://a/\n", path).unwrap();
    assert!(
        matches!(text, std::borrow::Cow::Borrowed(_)),
        "no common block must not copy the buffer"
    );
    assert!(script.is_none());

    // CRLF still normalizes; the common block is blanked line-for-line
    // so request line numbers stay stable.
    let (text, script) =
        extract_common_script("={%\r\nclient.log(1);\r\n%}\r\nGET http://a/\r\n", path).unwrap();
    assert_eq!(text.as_ref(), "\n\n\nGET http://a/\n");
    assert!(script.is_some());
}

#[test]
fn response_references_inside_scripts_are_ignored() {
    let content = "GET http://a/\n\
             > {%\n\
             const fake = \"<> inside.txt\";\n\
             %}\n\
             <> real.txt\n";
    assert_eq!(response_reference_paths(content), vec!["real.txt"]);
}

#[test]
fn file_reference_in_header_section_is_rejected() {
    let err = parse_str("POST http://a/\n< ./data.txt\n", "t.http").unwrap_err();
    match err {
        HttpcError::Unsupported { feature, .. } => {
            assert!(feature.contains("file body reference"));
        }
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn whole_body_file_reference_is_expanded() {
    let dir = TempDir::new("parser");
    dir.write("payload.json", "{\"from\":\"file\"}");
    let http = dir.write(
        "test.http",
        "POST http://a/\nContent-Type: application/json\n\n< ./payload.json\n",
    );
    let file = parse_file(&http).unwrap();
    assert_eq!(
        file.requests[0].body.as_deref(),
        Some("{\"from\":\"file\"}")
    );
}

#[test]
fn js_body_file_reference_is_not_a_pre_script() {
    let dir = TempDir::new("parser-js-body");
    dir.write("payload.js", "console.log('body')");
    let http = dir.write("t.http", "POST http://a/\n\n< ./payload.js\n");
    let file = parse_file(&http).unwrap();
    assert!(file.requests[0].pre_scripts.is_empty());
    assert_eq!(
        file.requests[0].body.as_deref(),
        Some("console.log('body')")
    );
}

#[test]
fn line_level_file_reference_is_spliced() {
    let dir = TempDir::new("parser");
    dir.write("part.txt", "line-from-file\nsecond\n");
    let http = dir.write(
        "test.http",
        "POST http://a/\n\nbefore\n< ./part.txt\nafter\n",
    );
    let file = parse_file(&http).unwrap();
    assert_eq!(
        file.requests[0].body.as_deref(),
        Some("before\nline-from-file\nsecond\nafter")
    );
}

#[test]
fn missing_file_reference_reports_line() {
    let dir = TempDir::new("parser");
    let http = dir.write("test.http", "POST http://a/\n\n< ./missing.txt\n");
    match parse_file(&http) {
        Err(HttpcError::Parse { line, message, .. }) => {
            assert_eq!(line, 3, "reference sits on line 3");
            assert!(message.contains("missing.txt"), "message: {message}");
        }
        other => panic!("unexpected result: {other:?}"),
    }
}

#[test]
fn file_reference_inside_the_access_policy_is_allowed() {
    let dir = TempDir::new("parser");
    dir.write("payload.json", "{\"from\":\"file\"}");
    let http = dir.write(
        "test.http",
        "POST http://a/\nContent-Type: application/json\n\n< ./payload.json\n",
    );
    let policy = FileAccessPolicy {
        read_roots: vec![dir.0.clone()],
        write_roots: Vec::new(),
    };

    let file = parse_file_with(&http, Some(&policy)).unwrap();
    assert_eq!(
        file.requests[0].body.as_deref(),
        Some("{\"from\":\"file\"}")
    );
}

#[test]
fn file_reference_outside_the_access_policy_is_rejected() {
    let dir = TempDir::new("parser");
    let outside = TempDir::new("parser");
    let secret = outside.write("secret.txt", "top-secret");
    let content = format!("POST http://a/\n\n< {}\n", secret.display());
    let http = dir.write("test.http", &content);
    let policy = FileAccessPolicy {
        read_roots: vec![dir.0.clone()],
        write_roots: Vec::new(),
    };

    match parse_file_with(&http, Some(&policy)) {
        Err(HttpcError::Parse { line, message, .. }) => {
            assert_eq!(line, 3, "reference sits on line 3");
            assert!(
                message.contains("outside the workspace"),
                "message: {message}"
            );
        }
        other => panic!("expected a policy error, got {other:?}"),
    }
}

#[test]
fn xml_like_lines_are_not_file_references() {
    let dir = TempDir::new("parser");
    let http = dir.write(
        "test.http",
        "POST http://a/\nContent-Type: application/xml\n\n<root><child>x</child></root>\n",
    );
    let file = parse_file(&http).unwrap();
    assert_eq!(
        file.requests[0].body.as_deref(),
        Some("<root><child>x</child></root>")
    );
}

#[test]
fn parses_hash_directive_flags() {
    let file = parse(
        "### disabled redirects\n\
             # @no-redirect\n\
             # @no-cookie-jar\n\
             // @no-auto-encoding\n\
             # @no-log\n\
             GET http://a/\n",
    );
    let flags = file.requests[0].flags;
    assert!(flags.no_redirect);
    assert!(flags.no_cookie_jar);
    assert!(flags.no_auto_encoding);
    assert!(flags.no_log);
}

#[test]
fn parses_inline_and_file_common_blocks() {
    let file = parse("={%\nimport { x } from './m.js';\n%}\nGET http://a/\n");
    match file.common_script.as_ref().expect("common block") {
        ScriptSource::Inline { source, line } => {
            assert_eq!(*line, 1);
            assert!(source.contains("import { x }"), "{source:?}");
        }
        other => panic!("expected inline common block, got {other:?}"),
    }
    assert_eq!(file.requests.len(), 1);

    let file = parse("= common.js\nGET http://a/\n");
    match file.common_script.as_ref().expect("file common block") {
        ScriptSource::File { path, line } => {
            assert_eq!(path, "common.js");
            assert_eq!(*line, 1);
        }
        other => panic!("expected file common block, got {other:?}"),
    }
}

#[test]
fn parses_external_script_files() {
    let file = parse(
        "< scripts/pre.js\n\
             GET http://a/\n\
             > scripts/post.js\n",
    );
    assert_eq!(file.requests[0].pre_scripts.len(), 1);
    assert_eq!(file.requests[0].response_scripts.len(), 1);
    assert!(matches!(
        &file.requests[0].pre_scripts[0],
        ScriptSource::File { path, line: 1 } if path == "scripts/pre.js"
    ));
    assert!(matches!(
        &file.requests[0].response_scripts[0],
        ScriptSource::File { path, line: 3 } if path == "scripts/post.js"
    ));
    // `> token = script.js` is an extraction rule, not a file script.
    let file = parse("GET http://a/\n> token = script.js\n");
    assert_eq!(file.requests[0].extract[0].source, "script.js");
}

#[test]
fn parses_in_place_file_variables() {
    let file = parse(
        "@host = example.org\n\
             @token=abc\n\
             GET {{host}}/x\n\
             ###\n\
             GET {{host}}/y\n",
    );
    assert_eq!(
        file.file_variables,
        vec![
            ("host".to_string(), "example.org".to_string()),
            ("token".to_string(), "abc".to_string()),
        ]
    );
    assert_eq!(file.requests.len(), 2);
    assert_eq!(file.requests[0].url, "{{host}}/x");
}

#[test]
fn in_place_variables_before_the_first_heading_survive() {
    let file = parse(
        "={%\nconst marker = 1;\n%}\n\
             \n\
             @items = [\"a\", \"b\"]\n\
             \n\
             ### first\n\
             GET http://a/{{items}}\n",
    );
    assert_eq!(
        file.file_variables,
        vec![("items".to_string(), "[\"a\", \"b\"]".to_string())]
    );
    assert_eq!(file.requests.len(), 1);
    assert_eq!(file.requests[0].url, "http://a/{{items}}");
}

#[test]
fn parses_timeout_directives_with_units() {
    let file = parse(
        "GET http://a/\n\
             # @timeout 600\n\
             // @connection-timeout 2 m\n",
    );
    assert_eq!(file.requests[0].timeout, Some(Duration::from_secs(600)));
    assert_eq!(
        file.requests[0].connection_timeout,
        Some(Duration::from_secs(120))
    );

    let file = parse("GET http://a/\n# @timeout 100 ms\n");
    assert_eq!(file.requests[0].timeout, Some(Duration::from_millis(100)));

    let file = parse("GET http://a/\n# @timeout=5s\n");
    assert_eq!(file.requests[0].timeout, Some(Duration::from_secs(5)));
}

#[test]
fn rejects_malformed_timeout_directives() {
    for (content, needle) in [
        ("GET http://a/\n# @timeout\n", "requires a duration"),
        ("GET http://a/\n# @timeout 0\n", "greater than zero"),
        ("GET http://a/\n# @timeout 1.5s\n", "unknown time unit"),
        ("GET http://a/\n# @timeout 2h\n", "unknown time unit"),
        ("GET http://a/\n# @no-redirect 1\n", "takes no value"),
    ] {
        match parse_str(content, "t.http").unwrap_err() {
            HttpcError::Parse { line, message, .. } => {
                assert_eq!(line, 2, "{content:?}");
                assert!(message.contains(needle), "{message:?}");
            }
            other => panic!("unexpected error for {content:?}: {other}"),
        }
    }
}

#[test]
fn parses_proxy_directives() {
    let file = parse("GET http://a/\n# @proxy http://127.0.0.1:8080\n");
    assert_eq!(
        file.requests[0].proxy,
        Some(RequestProxy::Manual("http://127.0.0.1:8080".into()))
    );

    let file = parse("GET http://a/\n# @proxy=https://proxy.example:443\n");
    assert_eq!(
        file.requests[0].proxy,
        Some(RequestProxy::Manual("https://proxy.example:443".into()))
    );

    for content in [
        "GET http://a/\n# @proxy direct\n",
        "GET http://a/\n# @proxy none\n",
        "GET http://a/\n# @no-proxy\n",
    ] {
        assert_eq!(
            parse(content).requests[0].proxy,
            Some(RequestProxy::Direct),
            "{content:?}"
        );
    }

    // A variable for the whole URL stays unresolved until the run.
    let file = parse("GET http://a/\n# @proxy {{proxy_url}}\n");
    assert_eq!(
        file.requests[0].proxy,
        Some(RequestProxy::Manual("{{proxy_url}}".into()))
    );

    // Last directive wins, like timeouts.
    let file = parse(
        "GET http://a/\n\
             # @proxy http://one:1\n\
             # @proxy http://two:2\n",
    );
    assert_eq!(
        file.requests[0].proxy,
        Some(RequestProxy::Manual("http://two:2".into()))
    );
}

#[test]
fn rejects_malformed_proxy_directives() {
    for (content, needle) in [
        ("GET http://a/\n# @proxy\n", "requires a URL"),
        ("GET http://a/\n# @proxy http://a:1 http://b:2\n", "one URL"),
        ("GET http://a/\n# @no-proxy 1\n", "takes no value"),
    ] {
        match parse_str(content, "t.http").unwrap_err() {
            HttpcError::Parse { line, message, .. } => {
                assert_eq!(line, 2, "{content:?}");
                assert!(message.contains(needle), "{message:?}");
            }
            other => panic!("unexpected error for {content:?}: {other}"),
        }
    }
}

#[test]
fn serializes_proxy_without_credentials() {
    let file = parse("GET http://a/\n# @proxy https://user:hunter2@proxy.example:443\n");
    let value = serde_json::to_value(&file.requests[0]).expect("serialize request");
    assert_eq!(value["proxy"]["kind"], "manual");
    let url = value["proxy"]["url"].as_str().expect("proxy url");
    assert!(!url.contains("hunter2"), "{url}");
    assert!(!url.contains("user"), "{url}");
    assert!(url.contains("proxy.example"), "{url}");

    let file = parse("GET http://a/\n# @no-proxy\n");
    let value = serde_json::to_value(&file.requests[0]).expect("serialize request");
    assert_eq!(value["proxy"]["kind"], "direct");
    assert!(value["proxy"].get("url").is_none());
}

#[test]
fn unknown_directives_are_ignored() {
    let file = parse("# @future-feature\nGET http://a/\n");
    assert_eq!(file.requests[0].flags, RequestFlags::default());
}

#[test]
fn strips_protocol_suffix_from_request_line() {
    let file = parse(
        "### with protocol\n\
             GET http://a/get HTTP/2\n\
             ### bare url\n\
             http://b/get HTTP/1.1\n",
    );
    assert_eq!(file.requests[0].url, "http://a/get");
    assert_eq!(file.requests[0].version, Some(HttpVersion::Http2));
    assert_eq!(file.requests[1].method, "GET");
    assert_eq!(file.requests[1].url, "http://b/get");
    assert_eq!(file.requests[1].version, Some(HttpVersion::Http11));
}

#[test]
fn parses_every_protocol_version_token() {
    for (suffix, expected) in [
        ("HTTP/1.0", HttpVersion::Http10),
        ("HTTP/1.1", HttpVersion::Http11),
        ("HTTP/2", HttpVersion::Http2),
        ("HTTP/2 (Prior Knowledge)", HttpVersion::Http2PriorKnowledge),
        ("HTTP/3", HttpVersion::Http3),
        ("http/2", HttpVersion::Http2),
    ] {
        let file = parse(&format!("GET http://a/ {suffix}\n"));
        assert_eq!(file.requests[0].version, Some(expected), "{suffix}");
    }
}

#[test]
fn rejects_unknown_protocol_version_token() {
    match parse_str("GET http://a/ HTTP/4\n", "t.http").unwrap_err() {
        HttpcError::Parse { line, message, .. } => {
            assert_eq!(line, 1);
            assert!(message.contains("unsupported HTTP version"), "{message}");
        }
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn protocol_suffix_inside_url_is_kept() {
    // Only a space-separated trailing token is stripped.
    let file = parse("GET http://a/HTTP%2F2\n");
    assert_eq!(file.requests[0].url, "http://a/HTTP%2F2");
}

#[test]
fn header_value_keeps_colons() {
    let file = parse("GET http://a/\nCookie: sid=1; t=12:30:00\n");
    assert_eq!(
        file.requests[0].headers,
        vec![("Cookie".to_string(), "sid=1; t=12:30:00".to_string())]
    );
}

#[test]
fn defaults_method_to_get_for_bare_url() {
    let file = parse("http://a/\n");
    assert_eq!(file.requests[0].method, "GET");
    assert_eq!(file.requests[0].url, "http://a/");
}

#[test]
fn accepts_custom_alphabetic_method() {
    let file = parse("PURGE http://a/\n");
    assert_eq!(file.requests[0].method, "PURGE");
}

#[test]
fn trailing_separator_without_request_is_ignored() {
    let file = parse("GET http://a/\n### trailing\n");
    assert_eq!(file.requests.len(), 1);
}

#[test]
fn empty_file_reports_no_requests() {
    let err = parse_str("### only a name\n# comment\n", "t.http").unwrap_err();
    assert!(matches!(err, HttpcError::NoRequests(_)));
}

#[test]
fn malformed_header_reports_line() {
    let err = parse_str("GET http://a/\nnot-a-header\n", "t.http").unwrap_err();
    match err {
        HttpcError::InvalidHeader { line, .. } => assert_eq!(line, 2),
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn select_by_name_index_and_default() {
    let file = parse("### one\nGET http://a/\n### two\nGET http://b/\n");
    assert_eq!(file.select(Some("two"), None).unwrap().url, "http://b/");
    assert_eq!(file.select(None, Some(0)).unwrap().url, "http://a/");
    assert_eq!(file.select(None, None).unwrap().url, "http://a/");
    assert!(file.select(Some("missing"), None).is_err());
    assert!(file.select(None, Some(9)).is_err());
}

#[test]
fn body_may_contain_blank_lines() {
    let file = parse("POST http://a/\n\nline1\n\nline2\n");
    assert_eq!(file.requests[0].body.as_deref(), Some("line1\n\nline2"));
}
