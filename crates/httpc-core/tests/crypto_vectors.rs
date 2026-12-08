//! Cryptographic known-answer vectors through the public script-preview
//! surface. The crypto module itself is private, so this also pins the
//! JS-facing API (`crypto.*` / `jwt.*`) while `crypto.rs` is split.

mod common;

use httpc_core::facade::intercept::{ScriptPreviewOptions, run_script_preview};

#[tokio::test]
async fn sha_hmac_and_jwt_known_answers() {
    let dir = common::TempDir::new("crypto-vectors");
    let script = dir.write(
        "vectors.interceptor.js",
        r#"
export function onRequest(request) {
  console.log("sha256=" + crypto.sha256().updateWithText("abc").digest().toHex());
  console.log("hmac=" + crypto.hmac.sha256().withTextSecret("secret").updateWithText("payload").digest().toHex());
  const token = jwt.sign({ sub: "demo" }, "demo-secret", { algorithm: "HS256" });
  console.log("jwt=" + token);
  const payload = jwt.verify(token, "demo-secret", { algorithm: "HS256" });
  console.log("jwt-sub=" + payload.sub);
  return request;
}
"#,
    );
    let options = ScriptPreviewOptions {
        http_path: None,
        request_name: None,
        request_index: None,
        env_name: None,
        synthetic_response: false,
        exec: Default::default(),
        script_cache_dir: None,
        file_access: None,
    };

    let report = run_script_preview(&script, &options).await;

    assert!(report.error.is_none(), "{:?}", report.error);
    let logs: Vec<&str> = report.logs.iter().map(|log| log.message.as_str()).collect();
    assert!(
        logs.contains(&"sha256=ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
        "{logs:?}"
    );
    assert!(
        logs.contains(&"hmac=b82fcb791acec57859b989b430a826488ce2e479fdf92326bd0a2e8375a42ba4"),
        "{logs:?}"
    );
    assert!(
        logs.iter().any(|line| line.starts_with("jwt=eyJ")),
        "{logs:?}"
    );
    assert!(logs.contains(&"jwt-sub=demo"), "{logs:?}");
}
