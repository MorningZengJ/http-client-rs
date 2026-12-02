# Security model

`httpc` runs untrusted request content (`.http` files imported from
repositories, chats, or the network) inside a Tauri webview. This note
records the boundaries that keep that content from becoming arbitrary
local file or network access.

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
- `http://localhost:1420` and `http://127.0.0.1:1420` in debug builds only

External links must use `@tauri-apps/plugin-opener`, which hands the URL
to the system browser.

## Request-controlled file references

`.http` content can name files to read (`< ./body.json`) and write
(`>> out.json`). The GUI passes a `FileAccessPolicy` through
`RunOptions`:

- read roots: mounted workspace roots + the `.http` file's own directory
- write roots: the same set

`parser` checks `< file` targets and `chain` checks `>>` / `>>!` targets
with `httpc_core::paths::is_within_any` before touching the filesystem.
A denied target fails the request with `refusing to read/write … outside
the workspace`. In-script `runRequest()` targets go through the same
parser policy, including the standalone "Run script" preview (the GUI
passes its workspace roots to `run_script`). Body files are capped at
16 MiB.

The CLI keeps `file_access: None` (unrestricted), preserving its
existing local-tool behavior.

## Residual risks / next steps

- IPC commands still accept paths supplied by the webview (`open_file`,
  `save_file`, …). A backend-owned workspace root/grants policy and
  backend file pickers are the next hardening step.
- Response bodies and imported content are rendered in the webview; the
  CSP and navigation guard are the primary mitigations. `LogsView` keeps
  using the Monaco colorizer rather than raw HTML.

## Manual verification

1. `npm run tauri dev`: Monaco/editor, JSON/TS workers, merge dialog,
   Markdown update notes, images, and settings render with zero CSP
   violations in the webview console.
2. In the packaged app, navigating to `https://example.com` must be
   cancelled; clicking an external link must open the system browser.
3. A `.http` file containing `< C:\Windows\win.ini` or `>> ../outside.txt`
   must fail with an "outside the workspace" error inside mounted roots.
4. `httpc run` (CLI) with the same file remains unrestricted.
