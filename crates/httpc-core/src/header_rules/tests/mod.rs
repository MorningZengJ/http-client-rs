use super::*;
use std::fs;

/// Isolated scratch directory, cleaned up on drop (env.rs style).
struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "httpc-headers-test-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn write(&self, relative: &str, content: &str) -> PathBuf {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, content).unwrap();
        path
    }

    fn http(&self, relative: &str) -> PathBuf {
        self.write(relative, "### a\nGET http://x/\n")
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn request(method: &str, url: &str) -> HttpRequest {
    HttpRequest {
        name: None,
        method: method.into(),
        url: url.into(),
        headers: vec![],
        body: None,
        line: 1,
        flags: Default::default(),
        save_targets: vec![],
        extract: vec![],
        version: None,
        timeout: None,
        connection_timeout: None,
        proxy: None,
        pre_scripts: Vec::new(),
        response_scripts: Vec::new(),
    }
}

fn header<'a>(req: &'a HttpRequest, name: &str) -> Option<&'a str> {
    req.headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn vars(pairs: &[(&str, &str)]) -> VarMap {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

// -- Parsing ------------------------------------------------------------

#[test]
fn all_four_formats_parse_identically() {
    let ws = TempWorkspace::new("formats");
    let yml = ws.write(
        ".headers.yml",
        "rules:\n  - method: [POST, PUT]\n    headers:\n      X-A: '1'\n      X-B: 2\n",
    );
    let yaml = ws.write(
        ".headers.yaml",
        "rules:\n  - method: POST\n    headers:\n      X-A: '1'\n",
    );
    let json = ws.write(
        ".headers.json",
        r#"{"rules":[{"method":"POST","headers":{"X-A":"1"}}]}"#,
    );
    let toml = ws.write(
        ".headers.toml",
        "[[rules]]\nmethod = \"POST\"\n[rules.headers]\nX-A = '1'\n",
    );
    for path in [yml.clone(), yaml, json, toml] {
        let text = fs::read_to_string(&path).unwrap();
        let raw = parse_file(&path, strip_bom(&text)).unwrap();
        assert_eq!(raw.rules.len(), 1, "{}", path.display());
    }
    // Extra: the yml file carries a two-method list.
    let raw = parse_file(&yml, strip_bom(&fs::read_to_string(&yml).unwrap())).unwrap();
    match raw.rules[0].method.as_ref().unwrap() {
        MethodMatcher::Many(list) => assert_eq!(list, &["POST", "PUT"]),
        other => panic!("expected a method list, got {other:?}"),
    }
}

#[test]
fn top_level_headers_parse_in_every_format() {
    let ws = TempWorkspace::new("toplevel");
    let cases: [(&str, &str); 4] = [
        (".headers.yml", "headers:\n  X-A: '1'\n"),
        (".headers.yaml", "headers:\n  X-A: '1'\n"),
        (".headers.json", r#"{"headers":{"X-A":"1"}}"#),
        (".headers.toml", "[headers]\nX-A = '1'\n"),
    ];
    for (name, text) in cases {
        let path = ws.write(name, text);
        let raw = parse_file(&path, text).unwrap();
        let pairs = raw.headers.into_pairs(&path, "headers").unwrap();
        assert_eq!(pairs, vec![("X-A".into(), "1".into())], "{name}");
    }
}

#[test]
fn scalars_are_coerced_like_env_files() {
    let ws = TempWorkspace::new("scalars");
    let path = ws.write(
        ".headers.json",
        r#"{"headers":{"port":8080,"debug":true,"empty":null}}"#,
    );
    let raw = parse_file(
        &path,
        r#"{"headers":{"port":8080,"debug":true,"empty":null}}"#,
    )
    .unwrap();
    let pairs = raw.headers.into_pairs(&path, "headers").unwrap();
    assert_eq!(
        pairs,
        vec![
            ("port".into(), "8080".into()),
            ("debug".into(), "true".into()),
            ("empty".into(), "".into()),
        ]
    );
}

#[test]
fn array_value_is_rejected() {
    let ws = TempWorkspace::new("array");
    let path = ws.write(".headers.json", r#"{"headers":{"X-A":["1","2"]}}"#);
    let text = fs::read_to_string(&path).unwrap();
    let raw = parse_file(&path, &text).unwrap();
    let error = raw
        .headers
        .into_pairs(&path, "headers")
        .unwrap_err()
        .to_string();
    assert!(error.contains(".headers.json"), "{error}");
    assert!(error.contains("X-A"), "{error}");
    assert!(error.contains("list"), "{error}");
}

#[test]
fn unquoted_yaml_template_names_header_and_suggests_quotes() {
    let ws = TempWorkspace::new("yaml-unquoted");
    ws.write(".headers.yml", "headers:\n  msisdn: {{msisdn}}\n");
    let error = load(&ws.http("api.http")).unwrap_err().to_string();
    assert!(error.contains(".headers.yml"), "{error}");
    assert!(error.contains("msisdn"), "{error}");
    assert!(error.contains("mapping"), "{error}");
    assert!(error.contains("quote"), "{error}");
    assert!(error.contains("{{token}}"), "{error}");
    // Data errors get the targeted message, not the syntax hint.
    assert!(!error.contains("hint:"), "{error}");
}

#[test]
fn unquoted_template_error_does_not_echo_the_value() {
    let ws = TempWorkspace::new("yaml-secret");
    ws.write(".headers.yml", "headers:\n  Authorization: {{secret}}\n");
    let error = load(&ws.http("api.http")).unwrap_err().to_string();
    assert!(error.contains("Authorization"), "{error}");
    assert!(!error.contains("{{secret}}"), "{error}");
}

#[test]
fn list_value_is_rejected_with_header_name() {
    let ws = TempWorkspace::new("yaml-list");
    ws.write(".headers.yml", "headers:\n  X-A:\n    - one\n    - two\n");
    let error = load(&ws.http("api.http")).unwrap_err().to_string();
    assert!(error.contains("X-A"), "{error}");
    assert!(error.contains("list"), "{error}");
    assert!(error.contains("quote"), "{error}");
}

#[test]
fn malformed_rules_block_mapping_gets_schema_hint() {
    let ws = TempWorkspace::new("yaml-hint");
    let text = "rules:\n  - method: [POST, PUT, PATCH]\n      Content-Type: application/json\n";
    ws.write(".headers.yml", text);
    let error = load(&ws.http("api.http")).unwrap_err().to_string();
    assert!(error.contains(".headers.yml"), "{error}");
    assert!(error.contains("YAML parse error"), "{error}");
    assert!(error.contains("line"), "{error}");
    assert!(error.contains("column"), "{error}");
    assert!(error.contains("hint:"), "{error}");
    assert!(error.contains("quote"), "{error}");
    // The hint must not echo source lines that may contain secrets.
    assert!(!error.contains("Content-Type"), "{error}");
    assert!(!error.contains("application/json"), "{error}");
}

#[test]
fn corrected_migu_shape_parses() {
    let ws = TempWorkspace::new("migu-shape");
    ws.write(
            ".headers.yml",
            "rules:\n  - method: [POST, PUT, PATCH]\n    headers:\n      Content-Type: application/json\n  - headers:\n      Cookie: abc123\n      Trust-Headers: msisdn\n      msisdn: '{{msisdn}}'\n",
        );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("POST", "http://x/"), &vars(&[("msisdn", "123")]))
        .unwrap();
    assert!(
        out.headers
            .contains(&("Content-Type".to_string(), "application/json".to_string()))
    );
    assert!(
        out.headers
            .contains(&("Cookie".to_string(), "abc123".to_string()))
    );
    assert!(
        out.headers
            .contains(&("Trust-Headers".to_string(), "msisdn".to_string()))
    );
    assert!(
        out.headers
            .contains(&("msisdn".to_string(), "123".to_string()))
    );
}

#[test]
fn bom_is_tolerated() {
    let ws = TempWorkspace::new("bom");
    let path = ws.write(".headers.json", "\u{feff}{\"headers\":{\"X-A\":\"1\"}}");
    let text = fs::read_to_string(&path).unwrap();
    parse_file(&path, strip_bom(&text)).unwrap();
}

#[test]
fn unknown_fields_are_rejected_at_both_levels() {
    let ws = TempWorkspace::new("unknown");
    let file = ws.write(".headers.json", r#"{"bogus":1}"#);
    let text = fs::read_to_string(&file).unwrap();
    let error = parse_file(&file, &text).unwrap_err();
    assert!(error.to_string().contains(".headers.json"), "{error}");

    let rule = ws.write(
        ".headers.json",
        r#"{"rules":[{"headers":{"X-A":"1"},"bogus":2}]}"#,
    );
    let text = fs::read_to_string(&rule).unwrap();
    let error = parse_file(&rule, &text).unwrap_err();
    assert!(error.to_string().contains(".headers.json"), "{error}");
}

// -- Validation and error paths -----------------------------------------

#[test]
fn invalid_header_name_and_value_name_the_file() {
    let ws = TempWorkspace::new("invalid");
    let path = ws.write(".headers.json", r#"{"headers":{"Bad Name":"1"}}"#);
    let raw = parse_file(&path, r#"{"headers":{"Bad Name":"1"}}"#).unwrap();
    let error = raw.headers.into_pairs(&path, "headers").unwrap_err();
    assert!(error.to_string().contains(".headers.json"), "{error}");
    assert!(error.to_string().contains("invalid header name"), "{error}");

    let path = ws.write(".headers.json", r#"{"headers":{"X-A":"line1\nline2"}}"#);
    let raw = parse_file(&path, r#"{"headers":{"X-A":"line1\nline2"}}"#).unwrap();
    let error = raw.headers.into_pairs(&path, "headers").unwrap_err();
    assert!(
        error.to_string().contains("single-line") || error.to_string().contains("invalid value"),
        "{error}"
    );
}

#[test]
fn invalid_regex_names_the_rule() {
    let ws = TempWorkspace::new("regex");
    ws.write(
        ".headers.json",
        r#"{"rules":[{"url":"[","headers":{"X-A":"1"}}]}"#,
    );
    // Regex compilation happens in push_file; exercise it through load.
    let http = ws.http("api.http");
    let error = load(&http).unwrap_err();
    assert!(error.to_string().contains(".headers.json"), "{error}");
    assert!(error.to_string().contains("invalid url regex"), "{error}");
}

#[test]
fn empty_method_is_rejected() {
    let ws = TempWorkspace::new("emptymethod");
    ws.write(
        ".headers.json",
        r#"{"rules":[{"method":"  ","headers":{"X-A":"1"}}]}"#,
    );
    let http = ws.http("api.http");
    let error = load(&http).unwrap_err();
    assert!(
        error.to_string().contains("method must be a non-empty"),
        "{error}"
    );
}

#[test]
fn duplicate_header_in_one_map_is_rejected() {
    // Hand-rolled RawHeaders deserialization streams every key, so
    // even JSON (which normally keeps the last duplicate silently)
    // rejects them at parse time.
    let ws = TempWorkspace::new("dup");
    ws.write(".headers.json", r#"{"headers":{"X-A":"1","x-a":"2"}}"#);
    let http = ws.http("api.http");
    let error = load(&http).unwrap_err().to_string();
    assert!(error.contains(".headers.json"), "{error}");
    assert!(error.contains("duplicate header"), "{error}");
}

#[test]
fn toml_error_is_single_line_with_location() {
    let ws = TempWorkspace::new("tomlbroke");
    ws.write(".headers.toml", "rules = 3\n");
    let http = ws.http("api.http");
    let error = load(&http).unwrap_err().to_string();
    assert!(!error.contains('\n'), "single line: {error}");
    assert!(error.contains(".headers.toml"), "{error}");
    assert!(error.contains("line"), "{error}");
}

#[test]
fn yaml_error_is_single_line_with_location() {
    let ws = TempWorkspace::new("yamlbroke");
    ws.write(".headers.yml", "rules:\n  - [unclosed\n");
    let http = ws.http("api.http");
    let error = load(&http).unwrap_err().to_string();
    assert!(!error.contains('\n'), "single line: {error}");
    assert!(error.contains(".headers.yml"), "{error}");
}

// -- Lookup and precedence ----------------------------------------------

#[test]
fn no_files_means_no_change() {
    let ws = TempWorkspace::new("empty");
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert!(out.headers.is_empty());
}

#[test]
fn nearer_file_overrides_far_file_but_other_headers_survive() {
    let ws = TempWorkspace::new("nearfar");
    ws.write(
        ".headers.yml",
        "headers:\n  X-Shared: far\n  X-Far-Only: keep\n",
    );
    ws.write("sub/.headers.yml", "headers:\n  X-Shared: near\n");
    let http = ws.http("sub/api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-Shared"), Some("near"));
    assert_eq!(header(&out, "X-Far-Only"), Some("keep"));
}

#[test]
fn nearer_file_without_matching_rule_does_not_block_upward() {
    let ws = TempWorkspace::new("passthrough");
    // Far rule matches GET; near rule only matches PUT.
    ws.write(
        ".headers.yml",
        "rules:\n  - method: GET\n    headers:\n      X-Top: yes\n",
    );
    ws.write(
        "sub/.headers.yml",
        "rules:\n  - method: PUT\n    headers:\n      X-Near: nope\n",
    );
    let http = ws.http("sub/api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-Top"), Some("yes"), "far file still applies");
    assert_eq!(header(&out, "X-Near"), None);
}

#[test]
fn one_file_per_directory_yml_beats_toml() {
    let ws = TempWorkspace::new("onefile");
    ws.write(".headers.yml", "headers:\n  X-From: yml\n");
    ws.write(".headers.toml", "[headers]\nX-From = 'toml'\n");
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-From"), Some("yml"));
}

#[test]
fn later_rules_beat_earlier_ones_in_one_file() {
    let ws = TempWorkspace::new("ruleorder");
    ws.write(
        ".headers.yml",
        "rules:\n  - headers:\n      X-V: first\n  - headers:\n      X-V: second\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-V"), Some("second"));
}

#[test]
fn names_are_case_insensitive_across_layers() {
    let ws = TempWorkspace::new("case");
    ws.write(".headers.yml", "headers:\n  x-shared: lower\n");
    ws.write("sub/.headers.toml", "[headers]\nX-Shared = 'upper'\n");
    let http = ws.http("sub/api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-SHARED"), Some("upper"));
}

// -- Matching ------------------------------------------------------------

#[test]
fn method_string_list_and_case_insensitivity() {
    let ws = TempWorkspace::new("methods");
    ws.write(
            ".headers.yml",
            "rules:\n  - method: post\n    headers:\n      X-M: one\n  - method: [PUT, PATCH]\n    headers:\n      X-M: two\n",
        );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("POST", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-M"), Some("one"));
    let out = rules
        .apply(request("patch", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-M"), Some("two"));
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-M"), None);
}

#[test]
fn url_regex_is_unanchored_search_on_resolved_url() {
    let ws = TempWorkspace::new("urlregex");
    ws.write(
        ".headers.yml",
        "rules:\n  - url: '^https://api\\.example\\.com/v1/'\n    headers:\n      X-U: yes\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(
            request("GET", "https://api.example.com/v1/users"),
            &vars(&[]),
        )
        .unwrap();
    assert_eq!(header(&out, "X-U"), Some("yes"));
    let out = rules
        .apply(
            request("GET", "https://api.example.com/v2/users"),
            &vars(&[]),
        )
        .unwrap();
    assert_eq!(header(&out, "X-U"), None);
}

#[test]
fn method_and_url_are_anded() {
    let ws = TempWorkspace::new("and");
    ws.write(
        ".headers.yml",
        "rules:\n  - method: POST\n    url: 'example'\n    headers:\n      X-A: yes\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "https://example.com/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-A"), None);
    let out = rules
        .apply(request("POST", "https://other.com/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-A"), None);
    let out = rules
        .apply(request("POST", "https://example.com/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-A"), Some("yes"));
}

#[test]
fn matching_happens_after_variable_substitution() {
    let ws = TempWorkspace::new("resolved");
    ws.write(
        ".headers.yml",
        "rules:\n  - url: '/tokened/'\n    headers:\n      X-R: yes\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    // The caller substitutes before apply; here the request arrives
    // already resolved, matching the chain's call order.
    let out = rules
        .apply(request("GET", "http://x/tokened/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-R"), Some("yes"));
}

// -- Conflicts and variables ---------------------------------------------

#[test]
fn request_header_wins_by_default_and_file_still_fills_gaps() {
    let ws = TempWorkspace::new("conflict");
    ws.write(
        ".headers.yml",
        "headers:\n  Authorization: 'Bearer file'\n  X-Other: '1'\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let mut req = request("GET", "http://x/");
    req.headers
        .push(("Authorization".into(), "Bearer own".into()));
    let out = rules.apply(req, &vars(&[])).unwrap();
    assert_eq!(header(&out, "Authorization"), Some("Bearer own"));
    assert_eq!(header(&out, "X-Other"), Some("1"));
    assert_eq!(out.headers.len(), 2);
}

#[test]
fn override_replaces_every_same_named_pair() {
    let ws = TempWorkspace::new("override");
    ws.write(
        ".headers.yml",
        "rules:\n  - override: true\n    headers:\n      Authorization: 'Bearer file'\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let mut req = request("GET", "http://x/");
    req.headers
        .push(("authorization".into(), "Bearer own-a".into()));
    req.headers
        .push(("Authorization".into(), "Bearer own-b".into()));
    let out = rules.apply(req, &vars(&[])).unwrap();
    let auths: Vec<_> = out
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"))
        .collect();
    assert_eq!(auths.len(), 1, "duplicates replaced: {:?}", out.headers);
    assert_eq!(auths[0].1, "Bearer file");
}

#[test]
fn preview_skips_declared_headers_unless_override() {
    let ws = TempWorkspace::new("preview-declared");
    ws.write(
            ".headers.yml",
            "headers:\n  X-File: 'f'\n  X-Own: 'file'\nrules:\n  - override: true\n    headers:\n      X-Own: 'forced'\n",
        );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let mut req = request("GET", "http://x/");
    req.headers.push(("X-Own".into(), "own".into()));

    let preview = rules.preview(&req, None);
    assert_eq!(preview.len(), 2, "{preview:?}");
    assert_eq!(preview[0].name, "X-File");
    assert!(!preview[0].force_override);
    assert_eq!(preview[1].name, "X-Own");
    assert_eq!(preview[1].value, "forced");
    assert!(preview[1].force_override, "override entries stay visible");
}

#[test]
fn preview_keeps_templates_without_display_vars_and_resolves_known_ones() {
    let ws = TempWorkspace::new("preview-vars");
    ws.write(
            ".headers.yml",
            "headers:\n  X-Token: 'Bearer {{token}}'\n  X-Id: '{{$uuid}}'\n  X-Missing: '{{missing}}'\n",
        );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let req = request("GET", "http://x/");

    let raw = rules.preview(&req, None);
    assert_eq!(raw[0].value, "Bearer {{token}}");
    assert_eq!(raw[1].value, "{{$uuid}}");
    assert_eq!(raw[2].value, "{{missing}}");
    // Positions point at the raw templates, independent of display
    // substitution.
    assert_eq!((raw[0].line, raw[0].column), (Some(1), Some(11)));
    assert_eq!((raw[1].line, raw[1].column), (Some(2), Some(8)));
    assert_eq!((raw[2].line, raw[2].column), (Some(3), Some(13)));

    let token = vars(&[("token", "t-42")]);
    let resolved = rules.preview(&req, Some(&token));
    assert_eq!(resolved[0].value, "Bearer t-42");
    assert_eq!(resolved[1].value, "{{$uuid}}", "dynamic stays raw");
    assert_eq!(resolved[2].value, "{{missing}}", "unknown stays raw");
}

#[test]
fn preview_reports_source_file_and_value_position() {
    let ws = TempWorkspace::new("preview-positions");
    let yaml = ws.write(
        ".headers.yml",
        "headers:\n  X-Client: httpc\nrules:\n  - headers:\n      X-Other: '2'\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let preview = rules.preview(&request("GET", "http://x/"), None);

    assert_eq!(preview.len(), 2);
    assert_eq!(preview[0].file, yaml.to_string_lossy());
    assert_eq!(preview[0].line, Some(1));
    assert_eq!(preview[0].column, Some(12));
    assert_eq!(preview[1].file, yaml.to_string_lossy());
    assert_eq!(preview[1].line, Some(4));
    assert_eq!(preview[1].column, Some(15));
}

#[test]
fn preview_positions_follow_the_winning_layer() {
    let ws = TempWorkspace::new("preview-position-cascade");
    ws.write(".headers.yml", "headers:\n  X-A: far\n");
    let near = ws.write("sub/.headers.yml", "headers:\n  X-A: near\n");
    let http = ws.write("sub/api.http", "### a\nGET http://x/\n");
    let rules = load(&http).unwrap();

    let preview = rules.preview(&request("GET", "http://x/"), None);
    assert_eq!(preview.len(), 1);
    assert_eq!(
        preview[0].file.replace('\\', "/"),
        near.to_string_lossy().replace('\\', "/")
    );
    assert_eq!(preview[0].line, Some(1));
    assert_eq!(preview[0].column, Some(7));
}

#[test]
fn preview_positions_follow_later_rules_in_one_file() {
    let ws = TempWorkspace::new("preview-position-rules");
    let yaml = ws.write(
        ".headers.yml",
        "rules:\n  - headers:\n      X-V: first\n  - headers:\n      X-V: second\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();

    let preview = rules.preview(&request("GET", "http://x/"), None);
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0].file, yaml.to_string_lossy());
    assert_eq!(preview[0].line, Some(4));
    assert_eq!(preview[0].column, Some(11));
}

#[test]
fn preview_keeps_nearest_winner_and_order() {
    let ws = TempWorkspace::new("preview-cascade");
    ws.write(".headers.yml", "headers:\n  X-A: far-a\n  X-B: far-b\n");
    let http = ws.write("sub/api.http", "### a\nGET http://x/\n");
    ws.write(
        "sub/.headers.yml",
        "headers:\n  X-B: near-b\n  X-C: near-c\n",
    );
    let rules = load(&http).unwrap();
    let preview = rules.preview(&request("GET", "http://x/"), None);
    let pairs: Vec<_> = preview
        .iter()
        .map(|header| (header.name.as_str(), header.value.as_str()))
        .collect();
    assert_eq!(
        pairs,
        vec![("X-A", "far-a"), ("X-B", "near-b"), ("X-C", "near-c")]
    );
}

#[test]
fn preview_matches_method_and_url_like_apply() {
    let ws = TempWorkspace::new("preview-match");
    ws.write(
        ".headers.yml",
        "rules:\n  - method: POST\n    url: '/api/'\n    headers:\n      X-Api: '1'\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    assert!(
        rules
            .preview(&request("GET", "http://x/api/"), None)
            .is_empty()
    );
    assert_eq!(
        rules.preview(&request("POST", "http://x/api/"), None).len(),
        1
    );
}

#[test]
fn variables_substitute_and_dynamics_are_fresh_per_request() {
    let ws = TempWorkspace::new("vars");
    ws.write(
        ".headers.yml",
        "headers:\n  Authorization: 'Bearer {{token}}'\n  X-Id: '{{$uuid}}'\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[("token", "t-42")]))
        .unwrap();
    assert_eq!(header(&out, "Authorization"), Some("Bearer t-42"));
    let first = header(&out, "X-Id").unwrap().to_string();
    assert_eq!(first.len(), 36, "uuid v4");
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[("token", "t-42")]))
        .unwrap();
    assert_ne!(
        header(&out, "X-Id"),
        Some(first.as_str()),
        "fresh per request"
    );
}

#[test]
fn undefined_variable_fails_naming_file_and_template() {
    let ws = TempWorkspace::new("undef");
    ws.write(
        ".headers.yml",
        "headers:\n  Authorization: 'Bearer {{token}}'\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let error = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap_err();
    let text = error.to_string();
    assert!(text.contains(".headers.yml"), "{text}");
    assert!(text.contains("{{token}}"), "{text}");
    assert!(text.contains("available:"), "{text}");
}

#[test]
fn substituted_newline_value_fails() {
    let ws = TempWorkspace::new("newline");
    ws.write(".headers.yml", "headers:\n  X-A: '{{value}}'\n");
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let error = rules
        .apply(request("GET", "http://x/"), &vars(&[("value", "a\nb")]))
        .unwrap_err();
    assert!(
        error.to_string().contains("not a valid header value"),
        "{error}"
    );
}

// -- Lookup mechanics ----------------------------------------------------

#[test]
fn relative_http_path_sees_ancestors_above_cwd() {
    let ws = TempWorkspace::new("relative");
    ws.write(".headers.yml", "headers:\n  X-Above: yes\n");
    // Build a path relative to the CWD pointing into the temp dir.
    let cwd = std::env::current_dir().unwrap();
    let http_abs = ws.root.join("deep/api.http");
    let relative = http_abs
        .strip_prefix(&cwd)
        .map(|rest| rest.to_path_buf())
        .unwrap_or_else(|_| http_abs.clone());
    fs::create_dir_all(ws.root.join("deep")).unwrap();
    fs::write(&relative, "### a\nGET http://x/\n").unwrap();
    let rules = load(&relative).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(header(&out, "X-Above"), Some("yes"));
}

#[test]
fn walk_stops_at_nothing_but_keeps_working_without_files() {
    // A directory chain that runs to the filesystem root must not
    // error even when nothing matches anywhere.
    let ws = TempWorkspace::new("rootwalk");
    let http = ws.http("a/b/c/d/api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert!(out.headers.is_empty());
}

#[test]
fn is_headers_file_matches_case_insensitively() {
    assert!(is_headers_file(".headers.yml"));
    assert!(is_headers_file(".HEADERS.YML"));
    assert!(is_headers_file(".Headers.Json"));
    assert!(!is_headers_file("headers.yml"));
    assert!(!is_headers_file(".headers.json.bak"));
    assert!(!is_headers_file("api.http"));
}

#[test]
fn pick_headers_file_honors_priority_and_exact_case() {
    fn names(list: &[&str]) -> std::vec::IntoIter<String> {
        list.iter()
            .map(|name| (*name).to_string())
            .collect::<Vec<_>>()
            .into_iter()
    }
    assert_eq!(
        pick_headers_file(names(&[".headers.json", ".headers.yml"])),
        Some(".headers.yml".to_string())
    );
    assert_eq!(
        pick_headers_file(names(&[".HEADERS.YML"])),
        Some(".HEADERS.YML".to_string())
    );
    // Priority wins across formats; exact case only breaks ties
    // within one priority.
    assert_eq!(
        pick_headers_file(names(&[".HEADERS.YML", ".headers.json"])),
        Some(".HEADERS.YML".to_string())
    );
    assert_eq!(
        pick_headers_file(names(&[".HEADERS.YML", ".headers.yml"])),
        Some(".headers.yml".to_string())
    );
    assert_eq!(pick_headers_file(names(&["api.http"])), None);
}

#[test]
fn load_reads_the_actual_case_variant_name() {
    let ws = TempWorkspace::new("upper-headers");
    ws.write(
        ".HEADERS.YML",
        "rules:\n  - headers:\n      X-Client: httpc\n",
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(
        out.headers,
        vec![("X-Client".to_string(), "httpc".to_string())]
    );
}

// -- Caching snapshot ---------------------------------------------------

#[test]
fn snapshot_records_every_candidate_and_keeps_positions() {
    let ws = TempWorkspace::new("snapshot");
    ws.write(".headers.yml", "headers:\n  X-A: '1'\n");
    let http = ws.http("api.http");

    let snap = snapshot(&http).unwrap();
    assert!(snap.cacheable);
    assert!(
        snap.sources
            .iter()
            .any(|stamp| stamp.path.ends_with(".headers.yml") && stamp.is_present()),
        "the winning file is stamped"
    );
    assert!(
        snap.sources
            .iter()
            .any(|stamp| stamp.path.ends_with(".headers.json") && !stamp.is_present()),
        "missing alternatives are stamped so creating one invalidates"
    );
    assert!(snap.sources.iter().all(SourceStamp::is_current));

    // Positions stay available for the editor's inherited-header preview.
    let preview = snap.rules.preview(&request("GET", "http://x/"), None);
    assert_eq!(preview[0].line, Some(1));
    assert_eq!(preview[0].column, Some(7));
}

#[test]
fn snapshot_stamps_detect_edits_and_new_candidates() {
    let ws = TempWorkspace::new("snapshot-stale");
    ws.write(".headers.json", r#"{"headers":{"X-A":"1"}}"#);
    let http = ws.http("api.http");

    let snap = snapshot(&http).unwrap();
    assert!(snap.sources.iter().all(SourceStamp::is_current));

    // Editing the winning file invalidates the snapshot.
    ws.write(".headers.json", r#"{"headers":{"X-A":"22"}}"#);
    assert!(
        snap.sources.iter().any(|stamp| !stamp.is_current()),
        "a changed length/time must invalidate"
    );

    // Creating a higher-priority candidate invalidates it too, even
    // though the `.json` file did not change.
    let snap = snapshot(&http).unwrap();
    assert!(snap.sources.iter().all(SourceStamp::is_current));
    ws.write(".headers.yml", "headers:\n  X-B: '2'\n");
    assert!(
        snap.sources.iter().any(|stamp| !stamp.is_current()),
        "a newly created candidate must invalidate"
    );
}

// -- The GUI's "New header rules" templates ------------------------------
//
// Verbatim copies of `headersTemplate()` in
// `gui/src/editor/fileLanguage.ts`. A freshly created file must be
// valid and already inject its header, so a template change that
// breaks the schema fails here instead of in the user's editor.

#[test]
fn gui_yaml_template_parses_and_injects() {
    let ws = TempWorkspace::new("tmpl-yml");
    ws.write(
        ".headers.yml",
        r#"# Directory header rules: apply to every .http in this directory and
# below (looked up to the filesystem root; nearer directories win).
# Only one .headers.* file is used per directory (yml > yaml > json > toml).
# Headers the .http file declares win; `override: true` replaces them.

rules:
  # - method: [POST, PUT, PATCH]   # optional; string or list
  #   url: '^https://api\.example\.com/'  # optional; regex on the final URL
  #   override: false
  #   headers:
  #     Authorization: 'Bearer {{token}}'
  - headers:
      X-Client: httpc
"#,
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(
        out.headers,
        vec![("X-Client".to_string(), "httpc".to_string())]
    );
}

#[test]
fn gui_json_template_parses_and_injects() {
    let ws = TempWorkspace::new("tmpl-json");
    ws.write(
        ".headers.json",
        r#"{
  "rules": [
    {
      "headers": {
        "X-Client": "httpc"
      }
    }
  ]
}
"#,
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(
        out.headers,
        vec![("X-Client".to_string(), "httpc".to_string())]
    );
}

#[test]
fn gui_toml_template_parses_and_injects() {
    let ws = TempWorkspace::new("tmpl-toml");
    ws.write(
        ".headers.toml",
        r#"# Directory header rules: apply to every .http in this directory and
# below (looked up to the filesystem root; nearer directories win).
# Only one .headers.* file is used per directory (yml > yaml > json > toml).
# Headers the .http file declares win; `override = true` replaces them.

# [[rules]]
# method = ["POST", "PUT", "PATCH"]   # optional; string or list
# url = '^https://api\.example\.com/'  # optional; regex on the final URL
# override = false
# [rules.headers]
# Authorization = 'Bearer {{token}}'

[[rules]]
[rules.headers]
X-Client = "httpc"
"#,
    );
    let http = ws.http("api.http");
    let rules = load(&http).unwrap();
    let out = rules
        .apply(request("GET", "http://x/"), &vars(&[]))
        .unwrap();
    assert_eq!(
        out.headers,
        vec![("X-Client".to_string(), "httpc".to_string())]
    );
}

#[test]
fn gui_templates_expose_jump_positions() {
    let cases = [
        (
            ".headers.yml",
            "rules:\n  # - headers:\n  #     X-Fake: nope\n  - headers:\n      X-Client: httpc\n",
        ),
        (
            ".headers.json",
            "{\n  \"rules\": [\n    {\n      \"headers\": {\n        \"X-Client\": \"httpc\"\n      }\n    }\n  ]\n}\n",
        ),
        (
            ".headers.toml",
            "[[rules]]\n[rules.headers]\nX-Client = \"httpc\"\n",
        ),
    ];
    for (name, text) in cases {
        let ws = TempWorkspace::new(&format!("tmpl-positions-{name}"));
        ws.write(name, text);
        let http = ws.http("api.http");
        let rules = load(&http).unwrap();
        let preview = rules.preview(&request("GET", "http://x/"), None);

        assert_eq!(preview.len(), 1, "{name}");
        assert_eq!(
            preview[0].file,
            ws.root.join(name).to_string_lossy(),
            "{name}"
        );
        assert!(preview[0].line.is_some(), "{name}: {preview:?}");
        assert!(preview[0].column.is_some(), "{name}: {preview:?}");
    }
}

// -- End to end through the public run pipeline ---------------------------

/// Loopback server that echoes every request's headers back as the
/// body, one `name: value` per line, so tests can assert what really
/// went on the wire. `Drop` sends a `/__stop` sentinel and joins.
struct EchoServer {
    port: u16,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl EchoServer {
    fn spawn() -> Self {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind echo server");
        let port = listener.local_addr().expect("local addr").port();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 8192];
                let mut read = Vec::new();
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            read.extend_from_slice(&buf[..n]);
                            // Requests in these tests carry no body.
                            if read.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let text = String::from_utf8_lossy(&read).into_owned();
                let head = text.split("\r\n\r\n").next().unwrap_or("");
                if head.starts_with("GET /__stop") {
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    break;
                }
                // Drop the request line; echo the header lines verbatim.
                let body = head.lines().skip(1).collect::<Vec<_>>().join("\n");
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self {
            port,
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }
}

impl Drop for EchoServer {
    fn drop(&mut self) {
        use std::io::{Read, Write};
        if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", self.port)) {
            let _ = stream.write_all(b"GET /__stop HTTP/1.1\r\nHost: t\r\n\r\n");
            let mut buf = [0u8; 256];
            let _ = stream.read(&mut buf);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Run options that keep loopback traffic off environment proxies.
fn local_options() -> crate::RunOptions {
    crate::RunOptions {
        exec: crate::exec::ExecOptions {
            proxy: crate::exec::ProxySetting::Direct,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Value of header `name` as echoed by [`EchoServer`] in `body`.
fn echoed<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    body.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_str_sends_injected_headers() {
    let ws = TempWorkspace::new("e2e-single");
    let server = EchoServer::spawn();
    ws.write(
        ".headers.yml",
        "rules:\n  - method: GET\n    url: '/thing'\n    headers:\n      X-From-File: 'yes'\n",
    );
    let http = ws.write(
        "api.http",
        &format!("### a\nGET {}\n", server.url("/thing")),
    );
    let content = fs::read_to_string(&http).unwrap();
    let report = crate::chain::run_str(&content, &http, None, None, &local_options()).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let result = report.results.into_iter().next().expect("one result");
    assert_eq!(
        header(&result.request, "X-From-File"),
        Some("yes"),
        "result carries the injected header"
    );
    let body = result.response.body_text();
    assert_eq!(
        echoed(&body, "X-From-File"),
        Some("yes"),
        "server received the header"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_str_keeps_request_own_header_over_file() {
    let ws = TempWorkspace::new("e2e-own");
    let server = EchoServer::spawn();
    ws.write(".headers.yml", "headers:\n  Authorization: 'Bearer file'\n");
    let http = ws.write(
        "api.http",
        &format!(
            "### a\nGET {}\nAuthorization: Bearer own\n",
            server.url("/x")
        ),
    );
    let content = fs::read_to_string(&http).unwrap();
    let report = crate::chain::run_str(&content, &http, None, None, &local_options()).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    let body = report.results[0].response.body_text();
    assert_eq!(
        echoed(&body, "Authorization"),
        Some("Bearer own"),
        "the request's own header is on the wire"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_all_applies_rules_per_request() {
    let ws = TempWorkspace::new("e2e-chain");
    let server = EchoServer::spawn();
    ws.write(
            ".headers.yml",
            "headers:\n  X-Trace: 'fixed'\nrules:\n  - method: POST\n    headers:\n      X-Post-Only: '1'\n",
        );
    let http = ws.write(
        "main.http",
        &format!(
            "### first\nPOST {}\n\n### second\nGET {}\n",
            server.url("/one"),
            server.url("/two")
        ),
    );
    let report = crate::chain::run_all(&http, &local_options()).await;
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.results.len(), 2);
    let first = report.results[0].response.body_text();
    let second = report.results[1].response.body_text();
    // Unconditional header reaches every request.
    assert_eq!(echoed(&first, "X-Trace"), Some("fixed"));
    assert_eq!(echoed(&second, "X-Trace"), Some("fixed"));
    // The method-scoped rule only matches the POST.
    assert_eq!(echoed(&first, "X-Post-Only"), Some("1"));
    assert_eq!(echoed(&second, "X-Post-Only"), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn broken_ancestor_file_fails_the_run() {
    let ws = TempWorkspace::new("e2e-broken");
    let server = EchoServer::spawn();
    ws.write(".headers.toml", "rules = 3\n");
    let http = ws.write(
        "sub/api.http",
        &format!("### a\nGET {}\n", server.url("/x")),
    );
    let content = fs::read_to_string(&http).unwrap();
    let report = crate::chain::run_str(&content, &http, None, None, &local_options()).await;
    let error = report.error.expect("broken file must fail the run");
    let text = error.to_string();
    assert!(text.contains(".headers.toml"), "{text}");
    assert!(!text.contains('\n'), "single line: {text}");
}
