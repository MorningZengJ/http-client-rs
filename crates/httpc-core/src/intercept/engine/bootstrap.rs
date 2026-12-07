//! The JS bootstrap: helper globals plus one guarded dynamic import
//! per interceptor file, and the hook-dispatch source builder.

use std::path::PathBuf;

use rquickjs::Ctx;
use serde_json::Value as JsonValue;

/// IDEA-compatible XML DOM facade (kept as JS so mutation/sibling
/// pointers live in one place; Rust only parses untrusted XML).
const DOM_JS: &str = include_str!("dom.js");

/// IDEA-compatible `crypto` / `jwt` facades. Rust performs the actual
/// cryptographic work; this file shapes the synchronous API.
const CRYPTO_JS: &str = include_str!("crypto.js");

/// Node-style `child_process` facade. The Rust hosts fail closed unless
/// `script_exec_enabled` is on.
const SHELL_JS: &str = include_str!("shell.js");

/// `TextStreamResponse` facade for SSE/NDJSON and WebSocket messages.
const STREAM_JS: &str = include_str!("stream.js");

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
    ctx.line = loc.line + (__httpcCurrent.lineOffset || 0);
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
// XPath 1.0 helper: nodesets become arrays, atomics stay scalar.
globalThis.xpath = (xml, expression) => {
  const source = xml && typeof xml === "object" && typeof xml.__xml === "string"
    ? xml.__xml
    : String(xml);
  const envelope = JSON.parse(__httpcXPath(source, String(expression)));
  if (envelope.error) throw new Error(envelope.error);
  return envelope.value;
};
globalThis.fetch = async (url, init) => {  const initJson = (init === undefined || init === null) ? null : JSON.stringify(init);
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

/// IDEA handler-script facades. Installed for every run (interceptors
/// simply never call them). The Rust side passes one JSON payload with
/// the request/response/vars snapshot and receives one JSON envelope
/// with the globals, per-request vars, and test results.
const INLINE_JS: &str = r##"
globalThis.__httpcInlineSentinel = {};
globalThis.__httpcInlineState = null;
const __httpcStr = (v) => {
  if (typeof v === "string") return v;
  if (v === null || v === undefined) return String(v);
  if (typeof v === "object") {
    try { return JSON.stringify(v); } catch (e) { return String(v); }
  }
  return String(v);
};
const __httpcErrText = (e) => (e && e.message !== undefined) ? String(e.message) : String(e);
const __httpcPairs = (pairs) => Array.isArray(pairs) ? pairs : [];
const __httpcCookie = (text) => {
  const parts = String(text).split(";");
  const first = parts.shift() ?? "";
  const eq = first.indexOf("=");
  const cookie = {
    name: eq < 0 ? first.trim() : first.slice(0, eq).trim(),
    value: eq < 0 ? "" : first.slice(eq + 1).trim(),
    domain: null,
    path: null,
    expires: null,
    maxAge: null,
    secure: false,
    httpOnly: false,
    sameSite: null,
  };
  for (const raw of parts) {
    const piece = raw.trim();
    if (piece === "") continue;
    const eq = piece.indexOf("=");
    const name = (eq < 0 ? piece : piece.slice(0, eq)).trim().toLowerCase();
    const value = eq < 0 ? "" : piece.slice(eq + 1).trim();
    if (name === "domain") cookie.domain = value;
    else if (name === "path") cookie.path = value;
    else if (name === "expires") cookie.expires = value;
    else if (name === "max-age") cookie.maxAge = Number(value);
    else if (name === "secure") cookie.secure = true;
    else if (name === "httponly") cookie.httpOnly = true;
    else if (name === "samesite") cookie.sameSite = value;
  }
  return cookie;
};
globalThis.Window = globalThis;
// Async work started by a handler script (timers, shell callbacks) is
// tracked so __httpcInlineFinish waits for it before reporting results.
globalThis.__httpcTrack = (promise) => {
  const state = __httpcInlineState;
  if (!state) return promise;
  const tracked = Promise.resolve(promise);
  state.pending.add(tracked);
  tracked.then(
    () => state.pending.delete(tracked),
    () => state.pending.delete(tracked),
  );
  return tracked;
};
globalThis.sleep = (milliseconds) => __httpcSleep(Number(milliseconds));
const __httpcTimers = new Map();
let __httpcNextTimer = 1;
globalThis.setTimeout = (callback, milliseconds, ...args) => {
  const id = __httpcNextTimer++;
  __httpcTimers.set(id, true);
  const work = (async () => {
    await __httpcSleep(Number(milliseconds) || 0);
    if (!__httpcTimers.delete(id)) return;
    try { await callback(...args); } catch (error) { console.error(error); }
  })();
  __httpcTrack(work);
  return id;
};
globalThis.clearTimeout = (id) => { __httpcTimers.delete(Number(id)); };
const __httpcB64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
globalThis.btoa = (input) => {
  const text = String(input);
  let out = "";
  for (let i = 0; i < text.length; i += 3) {
    const a = text.charCodeAt(i);
    const b = i + 1 < text.length ? text.charCodeAt(i + 1) : NaN;
    const c = i + 2 < text.length ? text.charCodeAt(i + 2) : NaN;
    const triplet = (a << 16) | ((Number.isNaN(b) ? 0 : b) << 8) | (Number.isNaN(c) ? 0 : c);
    out += __httpcB64[(triplet >> 18) & 63];
    out += __httpcB64[(triplet >> 12) & 63];
    out += Number.isNaN(b) ? "=" : __httpcB64[(triplet >> 6) & 63];
    out += Number.isNaN(c) ? "=" : __httpcB64[triplet & 63];
  }
  return out;
};
globalThis.atob = (input) => {
  const text = String(input).replace(/[\t\n\f\r ]/g, "");
  if (text.length % 4 === 1) throw new Error("atob: invalid base64 length");
  let out = "";
  for (let i = 0; i < text.length; i += 4) {
    const chunk = text.slice(i, i + 4);
    const values = [...chunk].map((ch) => ch === "=" ? 0 : __httpcB64.indexOf(ch));
    if (values.some((value) => value < 0)) throw new Error("atob: invalid base64 character");
    const triplet = (values[0] << 18) | (values[1] << 12) | (values[2] << 6) | values[3];
    out += String.fromCharCode((triplet >> 16) & 255);
    if (chunk[2] !== "=") out += String.fromCharCode((triplet >> 8) & 255);
    if (chunk[3] !== "=") out += String.fromCharCode(triplet & 255);
  }
  return out;
};
class URLSearchParams {
  constructor(init) {
    this._list = [];
    if (init === undefined || init === null) return;
    if (typeof init === "string") {
      for (const part of init.split("&")) {
        if (part === "") continue;
        const eq = part.indexOf("=");
        const name = eq < 0 ? part : part.slice(0, eq);
        const value = eq < 0 ? "" : part.slice(eq + 1);
        this.append(this._decode(name), this._decode(value));
      }
      return;
    }
    if (Array.isArray(init)) {
      for (const pair of init) this.append(pair[0], pair[1]);
      return;
    }
    if (typeof init === "object") {
      for (const name of Object.keys(init)) this.append(name, init[name]);
    }
  }
  _decode(text) { return decodeURIComponent(String(text).replace(/\+/g, " ")); }
  _encode(text) { return encodeURIComponent(String(text)).replace(/%20/g, "+"); }
  append(name, value) { this._list.push([String(name), String(value)]); }
  delete(name) {
    const key = String(name);
    this._list = this._list.filter(([existing]) => existing !== key);
  }
  get(name) {
    const key = String(name);
    const hit = this._list.find(([existing]) => existing === key);
    return hit ? hit[1] : null;
  }
  getAll(name) {
    const key = String(name);
    return this._list.filter(([existing]) => existing === key).map(([, value]) => value);
  }
  has(name) {
    const key = String(name);
    return this._list.some(([existing]) => existing === key);
  }
  set(name, value) {
    const key = String(name);
    let kept = false;
    this._list = this._list.filter(([existing]) => {
      if (existing !== key) return true;
      if (!kept) { kept = true; return true; }
      return false;
    });
    if (kept) {
      const index = this._list.findIndex(([existing]) => existing === key);
      this._list[index][1] = String(value);
    } else {
      this.append(key, value);
    }
  }
  sort() {
    this._list.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  }
  toString() {
    return this._list.map(([name, value]) => `${this._encode(name)}=${this._encode(value)}`).join("&");
  }
  forEach(callback, thisArg) {
    for (const [name, value] of this._list) callback.call(thisArg, value, name, this);
  }
  *entries() { yield* this._list; }
  *keys() { for (const [name] of this._list) yield name; }
  *values() { for (const [, value] of this._list) yield value; }
  [Symbol.iterator]() { return this.entries(); }
  get size() { return this._list.length; }
}
globalThis.URLSearchParams = URLSearchParams;
const __httpcHeaderFacade = (name, value) => ({
  name,
  getRawValue: () => value,
  tryGetSubstitutedValue: () => value,
  value: () => value,
});
const __httpcHeadersOf = (pairs) => ({
  all: () => __httpcPairs(pairs).map(([n, v]) => __httpcHeaderFacade(n, v)),
  findByName: (name) => {
    const wanted = String(name).toLowerCase();
    const hit = __httpcPairs(pairs).find(([n]) => n.toLowerCase() === wanted);
    return hit ? __httpcHeaderFacade(hit[0], hit[1]) : null;
  },
});
const __httpcVarGet = (vars) => (name) =>
  Object.prototype.hasOwnProperty.call(vars, String(name)) ? vars[String(name)] : null;
const __httpcInlineStart = (payloadJson) => {
  const p = JSON.parse(payloadJson);
  const state = {
    phase: p.phase,
    globals: Object.assign({}, p.globals || {}),
    headers: Object.fromEntries(p.headers || []),
    requestVars: Object.assign({}, p.requestVars || {}),
    tests: [],
    exited: false,
    pending: new Set(),
  };
  __httpcInlineState = state;
  globalThis.__httpcInlineResult = null;
  __httpcCurrent = { file: p.file, phase: p.phase, lineOffset: p.lineOffset || 0 };
  const envGet = __httpcVarGet(p.environment || {});
  const fileGet = __httpcVarGet(p.fileVariables || {});
  const globalApi = {
    set: (name, value) => { state.globals[String(name)] = __httpcStr(value); },
    get: (name) =>
      Object.prototype.hasOwnProperty.call(state.globals, String(name))
        ? state.globals[String(name)]
        : null,
    isEmpty: () => Object.keys(state.globals).length === 0,
    clear: (name) => { delete state.globals[String(name)]; },
    clearAll: () => { state.globals = {}; },
    headers: {
      set: (name, value) => {
        if (value === null || value === undefined) delete state.headers[String(name)];
        else state.headers[String(name)] = String(value);
      },
      clear: (name) => { delete state.headers[String(name)]; },
    },
  };
  const requestVars = {
    get: __httpcVarGet(state.requestVars),
    set: (name, value) => {
      if (state.phase !== "preRequest") {
        throw new Error("request.variables.set is only available in pre-request scripts");
      }
      state.requestVars[String(name)] = __httpcStr(value);
    },
  };
  const request = p.request || {};
  const iterationIndex = p.iteration ?? 0;
  const templateValues = Array.isArray(p.templateValues) ? p.templateValues : [];
  const url = () => request.url;
  url.getRaw = () => request.rawUrl !== undefined ? request.rawUrl : request.url;
  url.tryGetSubstituted = () => request.url;
  const bodyValue = () => request.body === null || request.body === undefined ? "" : request.body;
  bodyValue.getRaw = () => request.rawBody !== undefined ? request.rawBody : bodyValue();
  bodyValue.tryGetSubstituted = () => bodyValue();
  const requestApi = {
    method: request.method,
    url,
    headers: __httpcHeadersOf(request.headers),
    body: bodyValue,
    variables: requestVars,
    environment: { get: envGet },
    iteration: () => iterationIndex,
    templateValue: (index) => templateValues[index] ?? null,
  };
  const responseApi = p.response ? (() => {
    const r = p.response;
    return {
      status: r.status,
      body: p.streamId !== undefined && p.streamId !== null
        ? new TextStreamResponse(p.streamId)
        : r.bodyType === "xml"
          ? parseXmlDocument(r.bodyText)
          : r.bodyType === "html"
            ? parseHtmlDocument(r.bodyText)
            : r.body,
      headers: {
        valueOf: (name) => {
          const wanted = String(name).toLowerCase();
          const hit = __httpcPairs(r.headers).find(([n]) => n.toLowerCase() === wanted);
          return hit ? hit[1] : null;
        },
        valuesOf: (name) => {
          const wanted = String(name).toLowerCase();
          return __httpcPairs(r.headers)
            .filter(([n]) => n.toLowerCase() === wanted)
            .map(([, v]) => v);
        },
      },
      contentType: {
        mimeType: (r.contentType && r.contentType.mimeType) || "",
        charset: (r.contentType && r.contentType.charset) || null,
      },
      cookies: () =>
        __httpcPairs(r.headers)
          .filter(([name]) => name.toLowerCase() === "set-cookie")
          .map(([, value]) => __httpcCookie(value)),
      cookiesByName: (name) =>
        __httpcPairs(r.headers)
          .filter(([header]) => header.toLowerCase() === "set-cookie")
          .map(([, value]) => __httpcCookie(value))
          .filter((cookie) => cookie.name === String(name)),
    };
  })() : undefined;
  const client = {
    test: (name, fn) => {
      if (state.phase !== "responseHandler") {
        throw new Error("client.test is only available in response handler scripts");
      }
      if (typeof fn !== "function") throw new Error("client.test expects a function");
      state.tests.push({ name: String(name), fn });
    },
    assert: (condition, message) => {
      if (!condition) throw new Error(message === undefined ? "Assertion failed" : String(message));
    },
    log: (text) => __httpcLog("log", __httpcFmt([text]), __httpcCtx()),
    exit: () => { throw __httpcInlineSentinel; },
    global: globalApi,
    variables: {
      global: globalApi,
      request: requestVars,
      environment: { get: envGet },
      file: { get: fileGet },
    },
  };
  globalThis.client = client;
  globalThis.request = requestApi;
  globalThis.response = responseApi;
  return state;
};
globalThis.__httpcInlineReset = () => {
  delete globalThis.client;
  delete globalThis.request;
  delete globalThis.response;
  __httpcCurrent = null;
};
globalThis.__httpcInlineFinish = async (state) => {
  if (!state.exited) {
    while (state.pending.size > 0) {
      await Promise.allSettled(Array.from(state.pending));
    }
  }
  const tests = [];
  if (!state.exited) {
    for (const t of state.tests) {
      try { t.fn(); tests.push({ name: t.name, passed: true }); }
      catch (e) { tests.push({ name: t.name, passed: false, message: __httpcErrText(e) }); }
    }
  }
  return JSON.stringify({
    globals: state.globals,
    headers: Object.entries(state.headers),
    requestVars: state.requestVars,
    tests,
    exited: state.exited,
  });
};
"##;

/// Build the bootstrap: helper globals plus one guarded dynamic import
/// per interceptor file (recorded in `__httpcFailedEntry` before the
/// error propagates so failures can be attributed to the right file).
pub(super) fn bootstrap_source(files: &[PathBuf]) -> String {
    let mut source = String::from(HELPERS_JS);
    source.push_str(INLINE_JS);
    source.push_str(CRYPTO_JS);
    source.push_str(SHELL_JS);
    source.push_str(STREAM_JS);
    source.push_str(DOM_JS);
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

/// Wrap one inline handler script. The preamble shares line 1 with the
/// script's first source line, so a JS stack line maps to the `.http`
/// line by adding `InlineScript::line - 1` (the Rust caller does that).
pub(super) fn inline_wrapper(payload: &JsonValue, source: &str) -> String {
    let payload_literal =
        serde_json::to_string(&payload.to_string()).expect("JSON text serializes");
    format!(
        "await (async (__httpcState)=>{{try{{{source}\n\
         }}catch(e){{if(e!==__httpcInlineSentinel)throw e;__httpcState.exited=true;}}\
         const __httpcResult=await __httpcInlineFinish(__httpcState);\
         __httpcInlineReset();globalThis.__httpcInlineResult=__httpcResult;\
         return __httpcResult;}})(__httpcInlineStart({payload_literal}))"
    )
}

/// Evaluate an inline script with the `.http` path as its stack
/// filename, so JS frames can be mapped back to the editor.
pub(super) fn eval_promise_with_filename<'js>(
    ctx: &Ctx<'js>,
    source: &str,
    filename: &str,
) -> rquickjs::Result<rquickjs::Promise<'js>> {
    let mut options = rquickjs::context::EvalOptions::default();
    options.promise = true;
    options.filename = Some(filename.to_string());
    ctx.eval_with_options(source.to_string(), options)
}

/// Evaluate an inline script as an ES module (needed for static imports
/// in a common block). Top-level await is enabled.
pub(super) fn eval_promise_module_with_filename<'js>(
    ctx: &Ctx<'js>,
    source: &str,
    filename: &str,
) -> rquickjs::Result<rquickjs::Promise<'js>> {
    let mut options = rquickjs::context::EvalOptions::default();
    options.global = false;
    options.promise = true;
    options.filename = Some(filename.to_string());
    ctx.eval_with_options(source.to_string(), options)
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
