# Security model

`httpc` opens `.http` files that may come from repositories, chats or the
network. This note records the boundaries that keep that content — and a
compromised webview — from turning into arbitrary local file or network
access.

## Trust boundaries

- **Untrusted data**: `.http` and environment files, imported
  cURL/OpenAPI/HAR text, response bodies, and any value a compromised
  renderer can pass to a command. `.http` resolution, request execution and
  file access happen in the Rust backend; imports and responses are parsed
  and rendered as data in the webview.
- **Trusted local code**: `*.interceptor.js|ts` files beside a `.http` file,
  and scripts typed into the Script console. They run with the user's
  privileges — see below.
- **Backend-owned authority**: workspace roots, session grants, settings and
  the request-file allowlist. The renderer can suggest paths but cannot widen
  them.

## Trusted code: interceptors and scripts

Interceptors are `*.interceptor.js` / `*.interceptor.ts` files in the `.http`
file's own directory (no ancestor walk) and apply to every request started
there.

- They execute in an embedded QuickJS runtime inside the Rust process, one
  runtime per run (fresh isolation between runs).
- Guards: 64 MiB memory limit, 10 s load timeout, 5 s per hook, plus a
  wall-clock timeout on every JS operation. Errors and timeouts **block the
  request** (fail closed).
- They are deliberately **not** sandboxed from the network: `fetch`,
  `import "https://…"`, `import "npm:…"`, `runRequest()` and
  `resendRequest()` are available. Only mount and run repositories you
  trust.
- Nested `runRequest` targets go through the same file policy as a normal
  run and never apply interceptors, `>>` saves or `>` extraction.

The cURL importer parses text with `curlconverter` + `web-tree-sitter`; OpenAPI
and HAR imports are parsed as data. None of them execute imported content.

## Shell execution (separate high-risk opt-in)

Handler scripts can call Node-style `exec` / `execFile` / `spawn` and their
`*Sync` variants. This is **not** covered by the interceptor switch: it has
its own setting, `script_exec_enabled`, which is **off by default**, and a
separate CLI flag, `--allow-script-exec`.

- When enabled, a script can run arbitrary commands with the user's
  privileges. There is no OS sandbox, no command allowlist, and the workspace
  file policy (`< file` / `>>`) does **not** constrain child processes.
- `exec` uses `cmd.exe /C` on Windows and `/bin/sh -c` elsewhere; `execFile`
  and `spawn` start the file directly unless `shell: true` or a shell path is
  passed.
- `cwd`, `env`, `input`, `timeout` and `maxBuffer` are supported. Processes
  are killed when `timeout` fires, when `maxBuffer` is exceeded, or when the
  run's script deadline is reached.
- Async calls buffer stdout/stderr and emit their stream events after the
  process finishes; `kill()` is not supported (use `timeout`). The `signal`
  option is rejected.
- Only enable this for repositories and scripts you trust. A malicious `.http`
  with this option on is equivalent to running its commands in a terminal.

## Streaming and WebSocket requests

`text/event-stream`, NDJSON, `WEBSOCKET` and GraphQL subscriptions are
outbound connections available to the same trusted handler scripts.

- SSE/NDJSON bodies are read incrementally into a bounded-in-practice queue
  (10,000 messages / 64 MiB). A stream is limited by the per-script deadline;
  `unsubscribe()` aborts the reader task and closes the connection.
- `WEBSOCKET` / GraphQL messages use the same message and byte limits. The
  initial `===` blocks are sent by the request task; `response.body.send()`
  writes further frames.
- In the desktop app, an observed stream is also shown live in the Streams
  tool window. The backend hands its handle to the panel, so the connection
  can outlive the response handler (and even the run) until the user closes
  it, the server ends it, or a limit fires. The panel's Close/Clear actions
  stop the reader; a webview reload closes orphaned streams on startup.
  Observed SSE streams get a 30-minute safety window instead of the script
  deadline.
- WebSocket honors the run proxy (environment / system / manual) and the
  `trust_all_certs` / `--insecure` opt-in. HTTP CONNECT, SOCKS5 and
  `https://` proxies (TLS to the proxy) are supported, including nested TLS
  for `wss://` through an HTTPS proxy. The certificate opt-in also applies to
  the proxy connection.
- `# @proxy <url>` on a request overrides the run proxy for that request;
  `# @no-proxy` / `# @proxy direct` bypasses it. Both apply to HTTP and
  WebSocket/GraphQL WebSocket requests. Proxy credentials may use
  `{{variables}}`; serialized history and the Exchange panel show the URL
  with userinfo stripped, never the resolved credentials.
- Streaming responses have an empty `response.body` string in history and
  in `>>` saves; the live data is only available through
  `onEachLine`/`onEachMessage` and the Streams panel.

## Content Security Policy

Production builds (`gui/src-tauri/tauri.conf.json` → `app.security.csp`)
allow only the bundled application:

```text
default-src 'self'; base-uri 'self'; object-src 'none'; form-action 'none';
script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline';
img-src 'self' data: blob:; font-src 'self' data:;
connect-src 'self' ipc: http://ipc.localhost; worker-src 'self' blob:
```

- No remote scripts, frames, objects, or form submissions.
- `connect-src 'self'` is required because `web-tree-sitter` fetches its
  bundled `tree-sitter.wasm` with `fetch()`; without it the cURL importer
  fails in production builds. `'self'` permits same-origin asset reads
  only — external origins stay blocked.
- `'wasm-unsafe-eval'` is required by the cURL importer
  (`curlconverter` → `web-tree-sitter`) to compile its bundled
  `tree-sitter-bash.wasm`. It permits WebAssembly compilation only, not
  JavaScript `eval`; the package's `eval` calls are EM_ASM/EM_JS
  branches and the bundled wasm exports neither.
- `style-src 'unsafe-inline'` is required by Mantine and Monaco's inline
  styles; it is the only inline exception.
- `worker-src 'self' blob:` covers Monaco's language workers.
- `devCsp` additionally allows the Vite dev server and HMR websocket
  (`localhost` / `127.0.0.1`) and inline scripts (React refresh
  preamble). It is development-only.

Any new external origin must be added to both policies with a comment
explaining why; prefer routing links through the opener plugin instead.

## Navigation allowlist

`gui/src-tauri/src/security.rs` registers a `nav-guard` plugin whose
`on_navigation` callback cancels top-level webview navigation outside:

- `tauri://localhost`
- `http://tauri.localhost` / `https://tauri.localhost`
- `about:blank`
- `http://localhost:1420`, `http://127.0.0.1:1420`, `http://[::1]:1420` in
  debug builds only

Blocked attempts are logged. External links must use
`@tauri-apps/plugin-opener`, which hands the URL to the system browser.

## Renderer capabilities

`gui/src-tauri/capabilities/default.json` grants the main window only
`core:default`, `core:window:allow-destroy`, `core:window:allow-minimize`,
`core:window:allow-toggle-maximize`, `core:window:allow-close`,
`core:window:allow-start-dragging`, `opener:default`, `dialog:default`,
`clipboard-manager:allow-write-text`, `updater:default`
and `process:allow-restart`. The window-control permissions back the custom
title bar: minimize/maximize/close are user-initiated actions, and
start-dragging is required by its `data-tauri-drag-region` area. Close is
still intercepted by the renderer's `onCloseRequested` handler, which flushes
dirty buffers before destroying the window. Application commands are not
covered by capabilities, so a compromised renderer can call them directly —
which is why every command validates its own inputs.

## IPC path policy

Every file or workspace command validates its paths in
`gui/src-tauri/src/path_policy.rs`: `open_file`, `read_file`, `save_file`,
`create_file`, `index_response_refs`, `list_requests`, `requests_in_file`,
`diagnostics`, `completions`, `run`, `resolve_request`, `run_script`,
`scan_workspace`, `list_workspace_dirs`, `watch_workspace`, `delete_paths`,
and the jump helpers (`jump_variable`, `jump_file_reference`, which return
`null` instead of an error because navigation is best-effort).

- **workspace roots** are backend-owned in `settings.toml`
  (`workspace_roots`). `save_settings` preserves them; only the native
  folder picker (`pick_workspace_root`) or the one-time localStorage
  migration can add them.
- **session grants** are produced by the backend pickers (`pick_file`,
  `pick_directory`). A grant covers the picked file exactly, or the
  picked folder's subtree. The renderer cannot add grants by calling a
  command with an arbitrary path.
- **renderer-supplied root lists** — `run`, `run_script`, `resolve_request`,
  `index_response_refs` and `jump_file_reference` take `roots` from the
  caller — are filtered by `validated_roots()`: every entry must fall inside
  a backend root, a session grant or an approved output directory, otherwise
  the command fails (`jump_file_reference` returns `null`, matching its
  best-effort navigation contract). Without this, a forged `roots: ["C:\\"]`
  would widen the `< file` / `>> file` allowlist.
- absolute response-output directories already stored in settings are
  accepted for `<>` reads and auto-save writes; a *changed* absolute
  output path must come from the folder picker before `save_settings`
  accepts it.
- `delete_paths` validates the roots the renderer names **and** every
  deleted path against them; undo/redo act on the backend's own delete
  stack, never on renderer-supplied paths.

Containment uses `httpc_core::paths::is_within_root`, which canonicalizes
existing prefixes (symlinks, `..`) and still accepts save targets that do
not exist yet. Deleting a mount updates the backend root list; undo/redo
restores or removes it again.

Opening a file outside every workspace root is session-scoped: after a
restart the tab reopens only when the file lives under a mounted root.
Pick it again through the dialog to grant it for the new session.

## Request-controlled file references

`.http` content can name files to read (`< ./body.json`) and write
(`>> out.json`). The GUI passes a `FileAccessPolicy` through `RunOptions`:

- read roots: approved workspace roots + the `.http` file's own directory +
  the configured output directory
- write roots: the same set (the configured output directory is where
  auto-save writes)

`parser` checks `< file` targets and `chain` checks `>>` / `>>!` targets
with `httpc_core::paths::is_within_any` before touching the filesystem. A
denied read fails with `file reference is outside the workspace: …`; a
denied write fails with `refusing to write …: outside the workspace`. The
policy is checked before the "file already exists" branch, so a skipped
save never reveals whether an outside path exists. In-script `runRequest()`
targets go through the same parser policy, including the standalone "Run
script" preview (the GUI passes its approved roots to `run_script`). Body
files are capped at 16 MiB.

The CLI keeps `file_access: None` (unrestricted), preserving its existing
local-tool behavior.

## Local data written by the app

| Artifact | Location | Notes |
|---|---|---|
| `settings.toml` | `<app_config_dir>` | Backend-owned. **Plaintext**, and it keeps the proxy host/user/password and the last test-connection URL. |
| `history.json` | `<app_config_dir>` | Whole request history, 64 MiB cap, temp-file + rename. The path is fixed; the renderer only supplies content. |
| session file | `.httpc-session.json` (plus `.httpc-session.json.lock`) next to the `.http` file | Values extracted by `>` directives are written **in plaintext into the workspace** and can be committed by accident. 4 MiB cap, in-process mutex + advisory file lock, atomic write. |
| backend log | `<app_log_dir>/httpc.log` | Rotating: 5 MiB, keep one. Records blocked navigations, denied paths, save failures, watcher errors, and the argv/cwd of a rejected second instance — i.e. local paths. Local only, never uploaded. |
| script cache | `<app_cache_dir>/httpc-script-cache` | Type-stripped TS and modules imported from `https://` / `npm:`; emptied from Settings. |
| trash | OS recycle bin | Deleting and undoing use the platform trash, not permanent removal. |

On Windows these resolve under `%APPDATA%\com.httpc.app\` (config),
`%LOCALAPPDATA%\com.httpc.app\` (log/cache), keyed by the bundle identifier.
On macOS they resolve under `~/Library/Application Support/com.httpc.app\`
(config), `~/Library/Logs/com.httpc.app\` (log) and
`~/Library/Caches/com.httpc.app\` (cache); on Linux under
`$XDG_CONFIG_HOME/com.httpc.app\` (or `~/.config/com.httpc.app`),
`$XDG_DATA_HOME/com.httpc.app/logs\` (or `~/.local/share/com.httpc.app/logs`)
and `$XDG_CACHE_HOME/com.httpc.app\` (or `~/.cache/com.httpc.app`).
Trash undo/redo is available on Windows and Freedesktop Linux; on macOS
deletion still moves items to the Trash but cannot be undone from the app.

## Single instance

A second launch forwards its argv/cwd to the running instance and exits
during plugin setup, before any other plugin opens files or state — so
settings, history and sessions never have two writers. The first instance
logs the attempt, restores and focuses its window, and emits a
`single-instance` event carrying the arguments. The arguments are **not**
opened or executed; no CLI file-opening path exists yet.

## Updates

The updater (`gui/src-tauri/tauri.conf.json` → `plugins.updater`) reads a
manifest from the project's GitHub releases over HTTPS and verifies the
installer signature against the public key pinned in the config. Unsigned or
mismatched payloads are rejected. A manifest is downloaded automatically
only when `auto_download_updates` is on; installation always requires the
user's click in the update dialog.

## Residual risks / next steps

- Session grants are process-scoped. Code running in the webview during
  a session can use any path the user picked in that session; the CSP and
  navigation guard remain the primary defences against renderer
  compromise.
- Extracted session values, proxy credentials and the test URL are stored in
  plaintext files protected only by the OS user profile.
- The backend log records local paths (and the argv of a rejected second
  instance). Treat it like the workspace itself when sharing diagnostics.
- The one-time root migration accepts existing directories while the
  backend list is empty (a fresh install has nothing to compare against).
- Response bodies and imported content are rendered in the webview; the
  CSP and navigation guard are the primary mitigations. `LogsView` injects
  only `monaco.editor.colorize` output — escaped text plus fixed
  `<span class="mtk*">` / `<br>` markup.

## Manual verification

1. `npm run tauri dev`: Monaco/editor, JSON/TS workers, merge dialog,
   Markdown update notes, images, and settings render with zero CSP
   violations in the webview console.
2. In the packaged app, navigating to `https://example.com` must be
   cancelled; clicking an external link must open the system browser.
3. A `.http` file containing `< C:\Windows\win.ini` or `>> ../outside.txt`
   must fail with an "outside the workspace" error inside mounted roots.
4. `httpc run` (CLI) with the same file remains unrestricted.
5. Invoking `open_file`/`save_file` directly with a path outside the
   mounted roots fails; picking the same file through the dialog succeeds.
6. Adding/removing a folder and deleting/undoing a mount persist to
   `settings.toml` and survive a restart.
7. Launching the app a second time focuses the running window, writes one
   log line with the forwarded argv/cwd, and leaves exactly one process.
8. Forged renderer roots are covered by
   `renderer_supplied_roots_must_be_approved` (`cargo test -p httpc-gui`);
   the UI itself never sends them.
