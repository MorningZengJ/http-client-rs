//! The JS bootstrap: helper globals plus one guarded dynamic import
//! per interceptor file, and the hook-dispatch source builder.

use std::path::PathBuf;

use rquickjs::Ctx;
use serde_json::Value as JsonValue;

const HELPERS_JS: &str = r#"
globalThis.__httpcMods = [];
globalThis.__httpcFailedEntry = null;
// Interceptor file + phase currently executing (set by the dispatch
// helpers below); console lines carry it to the Rust log buffer.
globalThis.__httpcCurrent = null;
const __httpcFmt = (args) => args.map((a) => {
  if (typeof a === "string") return a;
  if (a instanceof Error) return a.name + ": " + a.message;
  if (typeof a === "object" && a !== null) {
    try { return JSON.stringify(a); } catch (e) { return String(a); }
  }
  return String(a);
}).join(" ");
// Call site of a console.* invocation: the first stack frame inside
// the file currently executing, else any *.interceptor.* frame —
// null when the engine's stack carries no attributable frame (the
// line fields are then simply omitted from the log context).
const __httpcLocate = () => {
  try {
    const lines = new Error().stack.split("\n");
    let interceptorFrame = null;
    for (const raw of lines) {
      const t = raw.trim();
      if (!t.startsWith("at ")) continue;
      let loc = t.slice(3);
      const open = loc.lastIndexOf(" (");
      if (open !== -1 && loc.endsWith(")")) loc = loc.slice(open + 2, -1);
      const m = /^(.*):(\d+):(\d+)$/.exec(loc);
      if (!m) continue;
      const frame = { line: Number(m[2]), column: Number(m[3]) };
      const file = m[1];
      if (__httpcCurrent && file === __httpcCurrent.file) return frame;
      if (!interceptorFrame && /\.interceptor\.(js|ts)$/i.test(file)) interceptorFrame = frame;
    }
    return interceptorFrame;
  } catch (e) {
    return null;
  }
};
const __httpcCtx = () => {
  if (!__httpcCurrent) return null;
  const ctx = { ...__httpcCurrent };
  const loc = __httpcLocate();
  if (loc) {
    ctx.line = loc.line;
    ctx.column = loc.column;
  }
  return JSON.stringify(ctx);
};
globalThis.console = {
  log: (...args) => __httpcLog("log", __httpcFmt(args), __httpcCtx()),
  info: (...args) => __httpcLog("info", __httpcFmt(args), __httpcCtx()),
  warn: (...args) => __httpcLog("warn", __httpcFmt(args), __httpcCtx()),
  error: (...args) => __httpcLog("error", __httpcFmt(args), __httpcCtx()),
  debug: (...args) => __httpcLog("debug", __httpcFmt(args), __httpcCtx()),
};
globalThis.fetch = async (url, init) => {
  const initJson = (init === undefined || init === null) ? null : JSON.stringify(init);
  const envelope = JSON.parse(await __httpcFetch(String(url), initJson));
  if (envelope.error) throw new Error(envelope.error);
  const body = envelope.body;
  return {
    status: envelope.status,
    statusText: envelope.statusText,
    ok: envelope.status >= 200 && envelope.status < 300,
    url: envelope.url,
    headers: envelope.headers,
    text: () => Promise.resolve(body),
    json: () => Promise.resolve(JSON.parse(body)),
  };
};
// Run one request from another .http file and get its response back.
// `selector`: `### name` (string), 0-based index (number), or omitted
// for the first request. Relative paths resolve against the current
// .http file's directory. No target interceptors, no >> saves, no >
// extraction; {{variables}} come from the current run's context.
globalThis.runRequest = async (file, selector) => {
  if (typeof file !== "string" || file === "") {
    throw new Error("runRequest: file must be a non-empty string");
  }
  let sel = null;
  if (selector !== undefined && selector !== null) {
    if (typeof selector === "string") {
      if (selector === "") throw new Error("runRequest: name must be a non-empty string");
      sel = JSON.stringify(selector);
    } else if (typeof selector === "number" && Number.isInteger(selector) && selector >= 0) {
      sel = JSON.stringify(selector);
    } else {
      throw new Error("runRequest: second argument must be a string (### name) or a non-negative integer index");
    }
  }
  const envelope = JSON.parse(await __httpcRunRequest(file, sel));
  if (envelope.error) throw new Error(envelope.error);
  return envelope.response;
};
// Send an arbitrary fully-resolved request object and get its response
// back. `request`: { method, url, headers?, body?, name? } — `method`
// and `url` are required. No {{variable}} substitution (hook arguments
// are already resolved), no interceptors, no >> saves, no > extraction;
// the response does NOT re-enter onResponse (script-level retry loops
// are the script's responsibility).
globalThis.resendRequest = async (request) => {
  if (request === null || typeof request !== "object" || Array.isArray(request)) {
    throw new Error("resendRequest: request must be a plain object");
  }
  const envelope = JSON.parse(await __httpcResendRequest(JSON.stringify(request)));
  if (envelope.error) throw new Error(envelope.error);
  return envelope.response;
};
globalThis.__httpcOrder = async (i) => {
  __httpcCurrent = { file: __httpcMods[i].file, phase: "order" };
  const f = __httpcMods[i].mod.order;
  if (typeof f !== "function") return 0;
  const v = await f();
  if (typeof v !== "number" || !Number.isFinite(v)) {
    throw new Error("order() must return a finite number, got: " + String(v));
  }
  return v;
};
globalThis.__httpcCall = async (i, phase, argJson, secondJson) => {
  __httpcCurrent = { file: __httpcMods[i].file, phase };
  const f = __httpcMods[i].mod[phase];
  if (typeof f !== "function") return null;
  const arg = JSON.parse(argJson);
  const second = secondJson === null ? undefined : JSON.parse(secondJson);
  const ret = phase === "onResponse" ? await f(arg, second) : await f(arg);
  const isPlainObject = ret !== null && typeof ret === "object" && !Array.isArray(ret) &&
    (Object.getPrototypeOf(ret) === Object.prototype || Object.getPrototypeOf(ret) === null);
  return JSON.stringify(isPlainObject ? ret : arg);
};
"#;

/// Build the bootstrap: helper globals plus one guarded dynamic import
/// per interceptor file (recorded in `__httpcFailedEntry` before the
/// error propagates so failures can be attributed to the right file).
pub(super) fn bootstrap_source(files: &[PathBuf]) -> String {
    let mut source = String::from(HELPERS_JS);
    for file in files {
        let literal = serde_json::to_string(&file.to_string_lossy()).expect("string serializes");
        source.push_str("try { ");
        source.push_str(&format!(
            "__httpcCurrent = {{ file: {literal}, phase: \"load\" }}; "
        ));
        source.push_str(&format!(
            "__httpcMods.push({{ file: {literal}, mod: await import({literal}) }}); "
        ));
        source.push_str(&format!(
            "}} catch (e) {{ __httpcFailedEntry = {literal}; throw e; }}\n"
        ));
    }
    source
}

/// `__httpcCall(idx, phase, argJson, secondJson)` with JSON-encoded
/// string literals (double-encoded so the JSON text survives as a JS
/// string the helper parses).
pub(super) fn call_source(
    index: usize,
    phase: &str,
    argument: &JsonValue,
    second: Option<&JsonValue>,
) -> String {
    let phase_literal = serde_json::to_string(phase).expect("static string serializes");
    let argument_literal =
        serde_json::to_string(&argument.to_string()).expect("JSON text serializes");
    let second_literal = match second {
        Some(value) => serde_json::to_string(&value.to_string()).expect("JSON text serializes"),
        None => "null".to_string(),
    };
    format!("__httpcCall({index}, {phase_literal}, {argument_literal}, {second_literal})")
}

/// QuickJS's async-eval mode (`eval_promise`) resolves with a
/// `{ value }` envelope and does **not** flatten a completion value
/// that is itself a promise — sources therefore `await` explicitly and
/// results are unwrapped here. Only used for this protocol's known
/// shapes (numbers, string-or-null, discarded bootstrap results).
pub(super) fn unwrap_envelope(envelope: rquickjs::Value<'_>) -> rquickjs::Value<'_> {
    if let Some(object) = envelope.as_object()
        && let Ok(value) = object.get::<_, rquickjs::Value>("value")
        && !value.is_undefined()
    {
        return value;
    }
    envelope
}

/// The entry recorded by the bootstrap before rethrowing (or `None`).
pub(super) fn peek_failed_entry(ctx: &Ctx<'_>) -> Option<PathBuf> {
    ctx.globals()
        .get::<_, Option<String>>("__httpcFailedEntry")
        .ok()
        .flatten()
        .map(PathBuf::from)
}
