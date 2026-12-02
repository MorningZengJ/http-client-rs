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

## IPC path policy

Every file or workspace command (`open_file`, `save_file`, `create_file`,
`read_file`, `run`, `resolve_request`, `run_script`, `scan_workspace`,
`list_workspace_dirs`, `watch_workspace`, `delete_paths`, the jump
helpers) validates its paths in `gui/src-tauri/src/path_policy.rs`:

- **workspace roots** are backend-owned in `settings.toml`
  (`workspace_roots`). `save_settings` preserves them; only the native
  folder picker (`pick_workspace_root`) or the one-time localStorage
  migration can add them.
- **session grants** are produced by the backend pickers (`pick_file`,
  `pick_directory`). A grant covers the picked file exactly, or the
  picked folder's subtree. The renderer cannot add grants by calling a
  command with an arbitrary path.
- absolute response-output directories already stored in settings are
  accepted for `<>` reads and auto-save writes; a *changed* absolute
  output path must come from the folder picker before `save_settings`
  accepts it.

Containment uses `httpc_core::paths::is_within_root`, which canonicalizes
existing prefixes (symlinks, `..`) and still accepts save targets that do
not exist yet. Deleting a mount updates the backend root list; undo/redo
restores or removes it again.

Opening a file outside every workspace root is session-scoped: after a
restart the tab reopens only when the file lives under a mounted root.
Pick it again through the dialog to grant it for the new session.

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

- Session grants are process-scoped. Code running in the webview during
  a session can use any path the user picked in that session; the CSP and
  navigation guard remain the primary defences against renderer
  compromise.
- The one-time root migration accepts existing directories while the
  backend list is empty (a fresh install has nothing to compare against).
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
5. Invoking `open_file`/`save_file` directly with a path outside the
   mounted roots fails; picking the same file through the dialog succeeds.
6. Adding/removing a folder and deleting/undoing a mount persist to
   `settings.toml` and survive a restart.
