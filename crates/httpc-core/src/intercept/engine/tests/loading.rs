//! Loading, ordering, TypeScript stripping, and error/stack reporting.

use super::*;
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ordering_ascending_with_filename_tie_break() {
    let dir = TempDir::new("order");
    let append = |marker: &str, order: i32| {
        format!(
            "export function order() {{ return {order}; }}
             export function onRequest(request) {{
                 const prev = request.headers[\"X-Seq\"] || \"\";
                 request.headers[\"X-Seq\"] = prev + \"{marker}\";
             }}"
        )
    };
    write(&dir, "later.interceptor.js", &append("L", 5));
    write(&dir, "earlier.interceptor.js", &append("E", 1));
    write(&dir, "b.interceptor.js", &append("b", 0));
    write(&dir, "a.interceptor.js", &append("a", 0));

    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let out = set.on_request(sample_request()).await.expect("hooks");
    assert_eq!(
        header(&out, "X-Seq"),
        Some("abEL"),
        "ascending order(); equal orders tie-break by file name"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_order_return_blocks_prepare() {
    let dir = TempDir::new("badorder");
    write(
        &dir,
        "badorder.interceptor.js",
        r#"export function order() { return "x"; }"#,
    );
    let err =
        expect_blocked(prepare_mock(&dir, &options(), Arc::new(MockFetcher::default())).await);
    let text = err.to_string();
    assert!(text.contains("badorder.interceptor.js"), "{text}");
    assert!(text.contains("finite number"), "{text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hook_exception_blocks_with_file_and_stack() {
    let dir = TempDir::new("throw");
    write(
        &dir,
        "bad.interceptor.js",
        r#"export function onRequest() {
            throw new ReferenceError("nope");
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("load is fine")
        .expect("found");
    let err = set
        .on_request(sample_request())
        .await
        .expect_err("throwing hook blocks");
    let text = err.to_string();
    assert!(text.contains("bad.interceptor.js"), "{text}");
    assert!(text.contains("nope"), "{text}");
    assert!(text.contains("onRequest"), "phase named: {text}");
    assert!(
        text.contains("at ") && text.contains(":1:"),
        "stack frame with position: {text}"
    );
    // Structured fields for programmatic consumers (GUI click-to-jump).
    let HttpcError::Interceptor {
        phase,
        position,
        stack,
        ..
    } = &err
    else {
        panic!("interceptor variant expected: {err:?}");
    };
    assert_eq!(phase.as_deref(), Some("onRequest"));
    let position = position.expect("top interceptor frame");
    assert_eq!(position.line, 2, "throw sits on line 2 of the fixture");
    assert!(
        stack
            .iter()
            .any(|frame| frame.file.ends_with("bad.interceptor.js")),
        "stack keeps the interceptor frame: {stack:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typescript_stacks_point_at_original_lines() {
    let dir = TempDir::new("tsline");
    // Line 4 (after a stripped interface + blank line) throws.
    write(
        &dir,
        "types.interceptor.ts",
        "interface Skip { x: number }\n\nexport function onRequest(request: any): void {\n    throw new Error(\"ts-boom\");\n}\n",
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("interface is erasable, load succeeds")
        .expect("found");
    let err = set
        .on_request(sample_request())
        .await
        .expect_err("throw blocks");
    let text = err.to_string();
    assert!(text.contains("ts-boom"), "{text}");
    assert!(text.contains("types.interceptor.ts"), "{text}");
    assert!(text.contains(":4:"), "original .ts line in stack: {text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relative_ts_imports_resolve_against_importer() {
    let dir = TempDir::new("relimport");
    write(
        &dir,
        "helper.ts",
        "export function tag(v: string): string { return v + \"-tagged\"; }\n",
    );
    write(
        &dir,
        "importer.interceptor.js",
        r#"import { tag } from "./helper.ts";
        export function onRequest(request) {
            request.headers["X-Tag"] = tag("v");
        }"#,
    );
    let set = prepare_mock(&dir, &options(), Arc::new(MockFetcher::default()))
        .await
        .expect("prepare")
        .expect("found");
    let out = set.on_request(sample_request()).await.expect("hooks");
    assert_eq!(header(&out, "X-Tag"), Some("v-tagged"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabled_mode_never_parses_scripts() {
    let dir = TempDir::new("disabled");
    write(&dir, "broken.interceptor.js", "this is not valid js ;;;");

    // Enabled: the syntax error blocks with the file named.
    let err =
        expect_blocked(prepare_mock(&dir, &options(), Arc::new(MockFetcher::default())).await);
    let text = err.to_string();
    assert!(text.contains("broken.interceptor.js"), "{text}");

    // Disabled: not even parsed — no interceptors, no error.
    let disabled = RunOptions {
        interceptors: InterceptorMode::Disabled,
        ..Default::default()
    };
    let set = prepare_mock(&dir, &disabled, Arc::new(MockFetcher::default()))
        .await
        .expect("disabled never fails on scripts");
    assert!(set.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parse_stack_reads_quickjs_frame_shapes() {
    let stack = "    at /abs/bad.interceptor.js:2:13\n    at __httpcCall (eval_script:1:42)\n    at onRequest (native)\n    not a frame line\n";
    let frames = parse_stack(stack);
    assert_eq!(
        frames.len(),
        2,
        "native/garbage lines are dropped: {frames:?}"
    );
    assert_eq!(frames[0].file, "/abs/bad.interceptor.js");
    assert_eq!((frames[0].line, frames[0].column), (2, 13));
    assert_eq!(frames[0].function, None, "throw-site frame has no function");
    assert_eq!(frames[1].function.as_deref(), Some("__httpcCall"));
    assert_eq!(frames[1].file, "eval_script");
    assert_eq!((frames[1].line, frames[1].column), (1, 42));
}

#[test]
fn parse_stack_keeps_windows_drive_colons() {
    let frames = parse_stack(r"    at onRequest (C:\work\x.interceptor.ts:4:9)");
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert_eq!(frames[0].file, r"C:\work\x.interceptor.ts");
    assert_eq!((frames[0].line, frames[0].column), (4, 9));
    assert_eq!(frames[0].function.as_deref(), Some("onRequest"));
}

#[test]
fn top_position_prefers_interceptor_frames_over_internal_ones() {
    let frames = parse_stack(
        "    at eval_script:1:9\n    at helper (/w/util.interceptor.js:7:3)\n    at main (/w/main.interceptor.ts:12:5)",
    );
    let position = top_position(&frames, Path::new("/w/main.interceptor.ts"))
        .expect("an interceptor frame exists");
    assert_eq!(
        (position.line, position.column),
        (7, 3),
        "topmost interceptor frame wins even when an internal frame is first"
    );

    let only_internal = parse_stack("    at eval_script:1:9\n    at <anonymous> (eval_script:2:1)");
    assert_eq!(
        top_position(&only_internal, Path::new("/w/x.interceptor.js")),
        None,
        "internal-only stacks degrade to no position"
    );
}

#[test]
fn interceptor_display_embeds_frames_after_the_message() {
    let err = HttpcError::Interceptor {
        file: "bad.interceptor.js".into(),
        message: "onRequest: nope".into(),
        phase: Some("onRequest".into()),
        position: Some(ScriptPosition {
            line: 2,
            column: 13,
        }),
        stack: vec![ScriptFrame {
            file: "bad.interceptor.js".into(),
            line: 2,
            column: 13,
            function: None,
        }],
    };
    assert_eq!(
        err.to_string(),
        "interceptor bad.interceptor.js failed: onRequest: nope\n    at bad.interceptor.js:2:13"
    );
    match err {
        HttpcError::Interceptor {
            phase,
            position,
            stack,
            ..
        } => {
            assert_eq!(phase.as_deref(), Some("onRequest"));
            assert_eq!(position.map(|p| p.line), Some(2));
            assert_eq!(stack.len(), 1);
        }
        other => panic!("expected interceptor variant: {other:?}"),
    }
}
