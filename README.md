**English** | [简体中文](README.zh-CN.md)

# http-client-rs

An IntelliJ IDEA HTTP Client–style toolkit: write requests in `.http` files using IDEA's format, then send them from the CLI or the desktop GUI.

```bash
httpc list requests.http          # list every request in the file
httpc run requests.http           # run the first request
httpc run requests.http --name "list alarms"
httpc run requests.http --all     # run all in order; chained variables flow forward
httpc run requests.http --index 2 -e dev --var token=abc
```

## Project layout

| Crate / Directory | Description |
|-------|------|
| `crates/httpc-core` | Core library: parsing, environment variables, `{{}}` substitution, request execution, sessions/request chaining, directory interceptors (QuickJS engine), directory header rules (`.headers.*`), editor diagnostics and completions (`analyze`) |
| `crates/httpc-cli` | The `httpc` CLI, a thin shell over core |
| `gui/` | Desktop GUI (Tauri 2 + React + Monaco), reusing all core capabilities |

```bash
cargo build --release        # output: target/release/httpc.exe
cargo test                   # unit tests (no network required)
cargo clippy --all-targets   # static checks

# GUI development / build (requires Node.js)
cd gui && npm install
npm run tauri dev            # development mode (opens a window)
npm run tauri build          # output: gui/src-tauri/target/release/
```

## Desktop GUI

- **Workspace**: mount multiple directories on the left (Zed-style tree) showing `.http` / `.rest` files, environment JSON, directory interceptors `*.interceptor.js|ts`, and common code/document files (js/ts/html/css/xml/md/json etc., formattable); scan settings such as ignored directories live in the **GUI Settings page** (stored in `settings.toml`; zero hardcoding in the backend); **multi-select** files/folders with Ctrl/Cmd-click and Shift-click, delete the selection to the system Recycle Bin after a confirmation dialog (folders recursively; mounted roots are unmounted), `Ctrl+Z` restores and `Ctrl+Y` re-does the last deletion; the tree refreshes live when files change on disk, and open editor tabs follow content changes too — a clean tab reloads silently, while a tab with unsaved edits opens a reload / keep / smart-merge / manual-merge dialog (files outside mounted roots are checked when the window regains focus)
- **Tabs**: IDEA-style tab strip above the editor — click to switch, × to close (closing an unsaved tab prompts Save / Discard / Cancel; Save saves and closes), middle-click closes; each tab has its own buffer/undo history, so switching is free; mounted folders and open tabs persist across restarts
- **New file**: always from the **workspace side** — hover a folder row to reveal ＋ → IDEA-style "New File" popup (name field on top, kind list below: request / interceptor; Enter creates, Esc or clicking outside cancels) → created in that folder and opened; type names without an extension, it is appended on create, and a `/` creates subdirectories; the backend uses `create_new` and errors if the file already exists
- **New environment file**: the **Run with: environment dropdown** at the end of the editor toolbar (below the tabs) has "＋ New environment file…" → no prompt; creates the default `http-client.env.json` in the current `.http` file's directory and opens it (opens the existing file if present), then refreshes every tab's environment list
- **Import**: the **Import** button left of `Run with:` imports cURL commands (paste one or many), Postman collections v2.0/v2.1 (including Apifox's Postman export), OpenAPI 3.x / Swagger 2.0 JSON or YAML (including Apifox's OpenAPI export), and HAR 1.2; the generated `.http` is shown in an **editable preview**; a single imported request appends to the current file, while multiple requests offer "new .http file" or "append", with the append position (start/end of file) configured in Settings → General; Postman variables stay as `{{name}}` references unless you opt into merging their values into `http-client.env.json` (secret values are written as plain text with a warning); Apifox's native `.apifox.json` is not parsed — export it as Postman or OpenAPI first
- **Editor toolbar** (replaces the old top header): `Run with:` environment selector (with icon) + orange **Run split button** — Run executes the request at the cursor, ▾ lists every request in the file plus Run all; **shown only on `.http` tabs** (env/interceptor tabs hide the whole row); **single requests can also run from the gutter ▶** next to the line number
- **Auto-save (IDEA-style)**: typing does not write to disk; dirty buffers are saved when the window loses focus, before a request runs, on window close, and via the global, rebindable `Ctrl+S`; an optional idle delay (0 = off) saves after N seconds without edits; every write is version-checked, so an external change that arrived meanwhile opens the reload / merge dialog instead of being overwritten; save failures show a bottom-right error banner and a Notifications entry; closing a tab with unsaved edits prompts Save / Discard / Cancel
- **Multiple files**: click files in the tree to switch/open; environment files use Monaco's official JSON language (validation + completion), and saving refreshes the environment names in `.http` tabs
- **Request list**: the left rail below the tree lists the current file's requests (method color bar + name + URL); env tabs show an explanatory message
- **Gutter execution**: the amber ▶ in the editor gutter aligns with request lines; click to run that request (IDEA-style)
- **Editor status line**: language chip · Ln/Col (follows the cursor) · UTF-8 · content size · **Format** (default `Ctrl+Alt+L`, customizable; formats the selection when present, otherwise the whole file. JSON/JS/TS/HTML/CSS use Monaco's official language services, XML uses `xml-formatter`, Markdown uses Prettier; `.http` has its own structural rules, see "Formatting" below)
- **Response tabs**: Response / Headers / Cookies (Cookies parses response `Set-Cookie` and annotates attributes in grey); the readout card stays visible on every tab; empty states include a line-art document graphic
- **Exchange merged window (Request/Response on one screen)**: the top half shows the request that was **actually sent** — the final form after variable substitution and `onRequest` interceptors (method-colored readout card + environment/flags + request headers + JSON-pretty body); the bottom half shows the response readout card and the Response/Headers/Cookies/Logs tabs; both halves have a full-width clickable section header (▸/▾, collapse is session-only, accordion-style — at least one section is always expanded), and the divider can be dragged taller (double-click to reset); `Alt+3` toggles the whole window
- **Request history rail (left of the Exchange window)**: executed endpoints are persisted and grouped **by file** (unique within a file: `###`-named requests by name — re-running after a method or URL edit refreshes the row — unnamed ones by method+URL as sent, duplicate names share one row; capped at 200), hovering a row reveals × to delete it (deletes only the record, never the `.http` file); the Request/Response panels **follow only that panel's selection** — switching files or clicking the request list no longer changes them; docked bottom-left with the Exchange window, with a draggable vertical divider (double-click resets, width persists in `httpc.layout`); records live in `%APPDATA%\com.httpc.app\history.json` (atomic tmp+rename write; silently empty on corruption)
- **Bottom status bar**: Ready / Running… / Error · Environment (two-way synced with the toolbar; dropdown opens upward) · Proxy (manual shows `host:port`; system reads the real system proxy through the `effective_proxy` command; click opens Settings) · Online / Offline (`navigator.onLine`) · Settings gear
- **Icon system**: Tabler line icons throughout (workspace header, tree folders/files, tab close, tool-window stripes, response tabs, status bar, settings pages); text badges are used only where necessary (GET/POST methods, http/json chips, dirty dots)
- **IDEA-style tool windows (6 dock zones)**: top-left/bottom-left, top-right/bottom-right, bottom-left/bottom-right; only one window is shown per zone at a time; each edge has an icon stripe grouped by the two zones and positioned by dock location (click to show/hide, `Alt+1...5` toggles Workspace/Requests/Exchange/Notifications/Script console, rebindable in Settings → Shortcuts); **the Notifications panel records only failures and warnings** (successful runs are not listed) and carries an unread badge; the Script console stripe icon shows a dot badge while fresh script output landed with the window hidden; errors/warnings also pop floating banners bottom-right (at most 3, stacked upward; warnings auto-close after 5s, errors require manual close, queued entries fill freed slots) and panel rows expand to show full multi-line details; drag a window header or press-drag a stripe icon to re-dock (all six drop zones highlight while dragging, release to drop, Esc cancels), or use the ⋮ menu's "Move to top-left … bottom-right / Hide"; dividers between the two zones on an edge are draggable, as are the history/details columns inside the Exchange window; hover highlights the accent, double-click resets; the editor always stays centered and the status bar fixed; layout is stored in localStorage (`httpc.layout`; old `httpc.split*` keys are migrated and removed on startup)
- **Ctrl+Click navigation**: hovering `{{variable}}` underlines it; Ctrl+Click jumps to its definition — first a same-file `> name =` extraction rule, then an environment-file key (including private/expose-to and directory precedence), then `.httpc-session.json`; `>> save path` and `< body file references` jump to the referenced file (paths support `{{}}` substitution; missing files do nothing); `$` dynamic variables have no definition and get no link
- **Editor**: Monaco (the same engine as VS Code) + a dedicated `.http` Monarch grammar
- **Diagnostics**: parse errors → red squiggles; undefined variables / invalid dynamic variables → yellow warnings (backend `analyze` module shared with CLI/LSP); a failed `$` prefix reports `unsupported dynamic variable` (distinct from the ordinary-variable `undefined variable`)
- **Completions**: context-aware — methods on the request line, common headers in the header block, environment/session/dynamic/faker variables inside `{{`, extraction sources after `> name = `; **prefix matching ignores case by default** (can be disabled in Settings → Editor)
- **Settings page** (workspace header ⚙): **Premium Dark** layout — title bar + 152px line-icon navigation (Tabler) + panel (mono eyebrow / title / one-line purpose / group cards) + fixed footer action bar; the dialog uses its own `--st-*` palette (accent follows the active skin); persisted in Tauri's `app_config_dir()/settings.toml` (TOML + serde; missing/corrupt fields fall back to defaults) —
  - General: request timeout seconds, idle auto-save seconds (0 = off), **directory interceptor toggle + script-cache clearing**, import append position (end/start of file)
  - Language: **Auto (system) / English / 简体中文**; applies after Save; future languages are translated from the English standard
  - Appearance: **three skins** (Console / Rack / Precision IDE; click to apply and save immediately), monospace font, font size (live); skins are a separate module `src/skins/` (one CSS file per skin + a registry; `App.css` has zero skin branches and only consumes tokens), themed app-wide (`html[data-skin]` + Mantine theme follows), so adding a skin = one file + one registry entry
  - Editor: completion ignores case, word wrap
  - Proxy: three modes — **no proxy / automatic (system) / manual (HTTP, SOCKS5, with optional credentials)**; the system proxy reads the `Internet Settings` registry on Windows and falls back to environment variables elsewhere; **connection test**: enter an address (empty by default) → click "Test connection" → an instrument card shows a status-colored top strip, a **glowing latency number**, and an error classification (timeout/dns/tls… on failure); the address is persisted and echoed next time
  - Security: **trust all certificates (skip TLS validation)**, off by default, with a security warning (maps to CLI `--insecure`)
  - Workspace: scan-ignored directory list (saving triggers an immediate rescan); **response output**: opt-in auto-save of response bodies — an on/off switch, a default output directory, and a **workspace folder tree** where each folder can set its own output path; an empty path inherits the nearest parent folder, the closest folder to the `.http` wins, and the default is the last fallback
  - Shortcuts: a searchable keyboard-shortcut editor covering **all application and editor commands** — save, tool-window toggles, workspace delete undo/redo, run/format/completion, and Monaco's find/replace/go-to-line/comment/line operations; click a field and press the combination; every command accepts multiple bindings (redo ships with `Ctrl+Y` and `Ctrl+Shift+Z`); conflicting bindings block Save; **`Ctrl+S` is global** (saves the active file, or the settings draft while Settings is open)
- **Readable errors**: request failures show a bottom-right error banner and record a Notifications entry; expanding the row reveals the **full cause chain** (e.g. `request failed: … : invalid peer certificate: NotValidForName`), not just `error sending request for url`
- Editor contents can be **executed without hitting disk** (the backend parses the buffer; the path is only used to locate environments/file references)
- The workspace header ↥ can open files outside the workspace (`.http` and common code/document types)

## `.http` format support

```text
### Request name
# @no-redirect                ← request directive (also @no-cookie-jar, @no-auto-encoding)
// // comments are also supported
POST {{host}}/api/thing       ← the request line may end with HTTP/2 (stripped automatically)
Content-Type: application/json

{
  "id": "{{$random.uuid}}"    ← dynamic variable
}
> token = json.data.token     ← response extraction (request chaining)

### Next request
GET {{host}}/api/me
Authorization: Bearer {{token}}
>> {{$historyFolder}}/me.json ← response saving (>> does not overwrite; >>! does)
```

- `###` separates requests; the text after it is the request name (select it with `--name`; non-ASCII names are supported)
- Request line `METHOD URL`; the method defaults to `GET` when omitted; a trailing `HTTP/1.1`/`HTTP/2`/`HTTP/3` is stripped automatically
- Headers occupy the lines before the first blank line (split on the first `:`, colons in values are preserved); the body starts after it
- Comments: both `#` and `//` work, on the request line, in the header block and at the start of the body; after the body's first content line they are no longer stripped
- `< ./file.json` body file references: paths are relative to the `.http` file; when the whole body is a single `< file` line it replaces the entire content, otherwise it replaces line by line (multipart scenarios). UTF-8 text files only
- **Response output** (Settings → Workspace, **off by default**): when enabled, the GUI saves every response body as `YYYY-MM-DDTHHMMSS.<status>.<ext>` (local time; extension inferred from Content-Type: json/html/xml/txt) into the configured directory (empty = next to the `.http` file) and inserts a `<> filename` reference line into the request block (newest first); directory paths are edited on a tree of every workspace folder — a folder with an empty path inherits the nearest parent folder, editing a parent immediately applies to all inheriting descendants, and the default output directory is the lowest-priority fallback; an unwritable/uncreatable output directory only raises a warning (the run itself still succeeds). `<>` is a pure response reference and does not trigger saving (the CLI never auto-saves; `>>` remains its only save channel); Ctrl+Click on a `<>` filename searches the configured output directories (the active tab's filename index is built when the tab opens and refreshed when its `<>` lines change)
- `x-www-form-urlencoded` bodies are auto-formatted IDEA-style: `key = value` segments, trimmed, percent-encoded (**write raw readable text; do not pre-encode**)
- Not supported (explicit error instead of silently sending the wrong request): `> {% … %}` JS response-handler scripts — use the directory interceptor `onResponse` hook below instead

### Formatting

Trigger: the status-bar "Format" button or `Ctrl+Alt+L` (rebindable in Settings → Shortcuts).

- **Selection rules**: with a selection fully inside one body → format just that body; otherwise expand to the complete request blocks intersecting the selection (the smallest complete unit). No selection → format the whole file.
- **`.http` structural rules** (whole file or block-level selection):
  - the request line sits directly after `###`/the block's leading comments; headers sit directly after the request line; no blank lines are inserted;
  - headers normalize to `Name: Value` (exactly one space after the colon; empty values become `Name:`); all structural lines are right-trimmed;
  - exactly one blank line between headers and body;
  - at least one blank line between requests; existing multiple blank lines are preserved;
  - no blank line after `###`; leading/trailing blank lines are trimmed and the file ends with exactly one newline;
  - `<>` lines separated by blank lines inside the same request block are merged into one group with one blank line above and below; groups covered by formatting are auto-folded;
  - request-line/header text/comments/directives are never reordered or rewritten; indented `###` belongs to the body and is not promoted to a separator.
- **`.http` bodies**: JSON indented with 2 spaces; form as one `key = value` per line (the sender does the percent-encoding; formatting never encodes); XML through `xml-formatter` (2-space indent, respects `xml:space`); bodies containing `< file` references are skipped; HTML bodies are not supported yet.
- **Other files**: JSON/JS/TS/HTML/CSS use Monaco's official language services; XML uses `xml-formatter`; Markdown uses Prettier (`proseWrap: preserve`, no Chinese reflow); other types report that formatting is not supported.
- When part of a body cannot be formatted, the original is kept and a warning notification appears; when nothing can be formatted, an error notification appears. Multiple selections only process the primary selection (Monaco's built-in languages handle all selections).

### Dynamic variables

Semantics follow IntelliJ's official docs (`$timestamp` is a **seconds**-precision UNIX timestamp, verified against the official CLI):

| Variable | Meaning |
|------|------|
| `$uuid` / `$random.uuid` | UUID v4 |
| `$timestamp` | UNIX timestamp (seconds) |
| `$isoTimestamp` | ISO-8601 UTC (millisecond precision) |
| `$randomInt` | Integer in `[0, 1000)` |
| `$random.integer(from, to)` | Integer in `[from, to)`, defaults to `[0, 1000)` |
| `$random.float(from, to)` | Float in `[from, to)`, defaults to `[0, 1000)` |
| `$random.alphabetic(n)` / `$random.alphanumeric(n)` / `$random.hexadecimal(n)` | Random string of the given length |
| `$random.email` | Random email address |
| `$historyFolder` | Response history directory (`.httpc-history/` next to the `.http` file), mainly for `>>` paths |

Variables defined in environments/CLI take precedence (they can override dynamic variables).

#### Faker random-data variables

Matches IDEA's "More dynamic variables" docs: dot paths of **no-argument methods** from the Java faker library are supported, e.g. `{{$random.name.lastName}}`. Values come from the [`fake`] crate; completions and execution share the same table (`httpc-core/src/faker.rs`). Common classes covered:

- `name` — `firstName` / `lastName` / `fullName` / `nameWithMiddle` / `prefix` / `suffix` / `username`
- `internet` — `emailAddress` / `safeEmailAddress` / `freeEmail` / `userName` / `domainName` / `domainWord` / `domainSuffix` / `ipAddress` / `ipV4Address` / `ipV6Address` / `macAddress` / `userAgent` / `userAgentAny` / `image`
- `address` — `city` / `cityPrefix` / `citySuffix` / `streetName` / `streetSuffix` / `streetAddress` / `buildingNumber` / `secondaryAddress` / `zipCode` / `country` / `countryCode` / `state` / `stateAbbr` / `timeZone` / `latitude` / `longitude`
- `lorem` — `word` / `sentence` / `paragraph`
- `company` — `name` / `suffix` / `catchPhrase` / `bs`
- `phoneNumber` — `phoneNumber` / `cellPhone`
- Others: `bool.bool`, `color.name` / `color.hex` / `color.rgb`, `number.randomDigit`, `job.title` / `job.seniority` / `job.field` / `job.position`, `$random.email`

Uncovered classes (beer, shakespeare, superhero, team, university, `$random.locale.*`, etc.) explicitly report `unsupported dynamic variable` instead of silently sending a wrong request; completions inside `{{…}}` are also case-insensitive.

[`fake`]: https://crates.io/crates/fake

## Directory interceptors `*.interceptor.js|ts`

Place any number of `auth.interceptor.js`, `trace.interceptor.ts` … files in the **same directory** as a `.http` file; every execution of every `.http` file in that directory passes through them first (same directory only, no upward search). Settings → General → Interceptors can disable them globally (when off, the scripts are not even parsed); the CLI equivalent is `--no-interceptor`.

New files include a template (workspace ＋ → kind "Interceptor") with hooks and import examples ready to use:

```js
export function order() { return 10; }                // optional: execution order (ascending, default 0, ties by filename)

export async function onRequest(request) {            // optional: before sending (after {{}} substitution)
  request.headers.Authorization = "Bearer " + token;
  // return { ...request, method: "POST" };           // may also return a replacement object
}

export async function onResponse(response, request) { // optional: after the response (before >> saving and > extraction)
  if (response.status === 401) throw new Error("unauthorized");
  // Or: detect a missing session → log in → resend, replacing this response with the retry response:
  // if (response.status === 401 && response.body.includes("not logged in")) {
  //   const login = await runRequest("auth.http", "login");
  //   request.headers.Authorization = "Bearer " + JSON.parse(login.body).token;
  //   return await resendRequest(request); // the retry response becomes the final response (does not re-enter onResponse)
  // }
}
```

- **Object shapes**: request `{ name, method, url, headers, body }`; response `{ status, reason, url, headers, body, elapsedMs }` (`elapsedMs` is read-only); `headers` is a plain object (duplicate names joined with `, `, `set-cookie` joined with newlines and split back into pairs); `body` is a string — unchanged hooks keep the original bytes, while rewriting a non-UTF-8 response re-encodes it as text (known limitation)
- **Rewrite semantics**: mutate the argument in place, or return a plain object (only `name/method/url/headers/body` participate in replacement; other fields are preserved); any other return value uses the mutated argument; invalid field types (e.g. `method: 42`) fail loudly instead of silently coercing
- **Imports (Deno-style)**: `./helper.ts` / `../lib/x.js` (local, types stripped automatically — types are only removed, **not checked**; non-erasable syntax such as `enum`/namespaces fails loudly), `https://…` (online JS, disk-cached), `npm:package` (resolved through the esm.sh CDN; must be a pure ESM package); bare package names are not supported (explicit error listing the three forms); hooks can use the global `await fetch(url, { method, headers, body })` (timeout/proxy/TLS follow the current run's settings)
- **Run a specific request from a script**: hooks can use the global `await runRequest(file, nameOrIndex?)` to execute a request in **another `.http` file** and get its response (same shape as the `onResponse` argument: `{ status, reason, url, headers, body, elapsedMs }`). `file` is an absolute path or a path relative to the current `.http` file's directory; the second argument is a `###` name or a 0-based index (omitted = the file's first request). The target file is **read from disk** (unsaved editor changes are invisible); the target file's interceptors, `>>` saving and `>` extraction **do not run** (naturally no recursion or side effects), but its directory's header rules **do** apply (they are pure data, resolved against the target file's own directory chain); `{{variables}}` resolve with the current run's context (values extracted by earlier requests in `run_all` are visible); timeout/proxy/TLS also follow the current run's settings. Nested requests also apply the header rules found on the directory chain of the target file.
- **Resend any request**: hooks can use the global `await resendRequest(request)` to send a script-built request object directly (`{ method, url, headers?, body?, name? }`, `method`/`url` required) and get the response (same shape as the `onResponse` argument). It does no `{{variable}}` substitution (the hook argument is already substituted); it bypasses all interceptors and does no `>>` saving or `>` extraction; the retry response **does not** re-enter `onResponse` (the script owns any loop limit). Typical use: `onResponse` detects 401/not-logged-in → `runRequest` logs in → set `Authorization` → `return await resendRequest(request)`, and both `>>` saving and `>` extraction see the retried response. Note: after a full replacement `elapsedMs` is still the original response's value; directives such as `@no-redirect` are not carried (the global redirect setting always applies); non-UTF-8 response bodies are re-encoded as text (same limitation as hook rewrites)
- **Cache**: online modules and TS transpilation results go to a disk cache (`app_cache_dir/httpc-script-cache`), **cleared automatically on the first run each day**; the Settings page's "Clear cache" button clears it manually
- **Error semantics**: script exceptions or timeouts (hook 5s / load 10s) **abort this request** — the GUI bottom-right error banner and Notifications panel, and CLI stderr, show `interceptor <file> failed:` + the error message + the JS stack (original line numbers for `.ts`); failures are never silently ignored. Console lines and traces buffered before the failure stay visible in the GUI's Script console (the CLI prints them before the error). A hook that returns normally but leaves a field with the wrong type is a Rust-side validation error (no JS stack): it names the field and the actual JSON kind, e.g. ``onResponse: `body` must be a string (got object)``, and a non-string `body` also reminds you to write parsed values back with `JSON.stringify`
- **Structured diagnostics**: a failing script reports its phase, the topmost interceptor frame as `file:line:column`, and the full parsed stack — the GUI's Script console renders the frames as clickable links that jump to the source (original `.ts` lines), and the CLI prints `file:line:column` plus a best-effort source excerpt with a caret under the column. `console.*` lines carry their own call site (`line`/`column`) when the engine can attribute a frame to them
- **Execution timeline**: Settings → General → **Script debug tracing** (CLI `--script-debug`) records one row per `load`/`order`/`onRequest`/`onResponse` — status, duration, and a request/response snapshot (method/url/status, header count, body size; never body contents) — rendered as a timeline in the GUI's Script console and printed as `trace:` lines by the CLI. Off by default so ordinary runs stay lean
- **Standalone script runs**: interceptor tabs show a **Run script** button (and a gutter click runs it too) that executes one script without sending the request under test — `order()` + `onRequest()` against the selected request of an open same-directory `.http` file when one exists (saved first; otherwise a synthetic `GET https://example.com/`), optionally followed by `onResponse` with a synthetic `200 {}` response. In-script `fetch` / `runRequest` / `resendRequest` stay live — they are explicit script behavior, bounded by the run's timeout. Logs, the timeline, and any error land in the **Script console** tool window (bottom-right, hidden until first use)
- **Script console**: every interceptor `console.*` output lands in the Script console tool window, grouped **per request** (a section header with the request name — or `METHOD url` — and a status-colored chip, then that request's logs and, with script-debug tracing on, its timeline). Successful runs never auto-open the window: it keeps its visibility, and a hidden window shows a dot badge on the dock stripe until opened; failed runs and standalone script previews still reveal it. Log entries render by content type (pretty/highlighted JSON/NDJSON, highlighted XML/HTML, form-encoded key/value rows, base64 data-URI image previews) with a per-entry Format/Raw toggle and copy of the raw output
- **Security note**: interceptors are **trusted local code** — they can make network requests (`fetch`, online imports); only mount and run directories you trust

## Request chaining

`> name = source` rules extract variables after a response arrives, for **subsequent requests**:

```text
### Login
POST {{host}}/login
Content-Type: application/json

{"user": "me"}
> token = json.data.token      ← extract from the response JSON
> request-id = header.X-Request-Id
> raw = body

### Business request (using the token from the previous step)
GET {{host}}/api/me
Authorization: Bearer {{token}}
```

`source` has three forms: `json.path.to.value` (array indexes such as `items.0.id` supported), `header.<name>`, and `body`.

- `httpc run --all`: runs the whole file in order; extracted values apply to subsequent requests immediately
- Cross-process: extracted values are written to `.httpc-session.json` next to the `.http` file (grouped by environment, gitignored) and are available on the next run
- Variable precedence (low → high): shared environment → private environment → session-extracted values → CLI `--var`

## Environment files

Compatible with IDEA's names; place them in the `.http` file's directory or **any ancestor directory** (search upward to the filesystem root, nearest wins):

- `http-client.env.json` — shared environments, visible to every `.http` below
- `http-client.private.env.json` — private environments, by default usable **only by `.http` files in the same directory**
- `.headers.yml` / `.headers.yaml` / `.headers.json` / `.headers.toml` — directory header rules (see "Header files" below)

```json
{
  "dev": {
    "host": "https://api.example.com",
    "token": "secret"
  }
}
```

### Private isolation and exposure

A private file grants access to other `.http` files through the reserved key `expose-to` (paths are relative to the private file's directory; discovery follows only the ancestor chain, sibling directories are never scanned):

```json
{
  "expose-to": ["./login.http", "api/users.http"],
  "dev": { "token": "secret" }
}
```

A single environment is selected automatically; multiple environments require `-e/--env` (to avoid sending with the wrong one).

## Header files `.headers.yml|yaml|json|toml`

Like directory interceptors, but declarative: one file adds the same request headers to every `.http` file under a path. Four formats share one schema; place the file in the `.http` file's directory or **any ancestor directory** (search upward to the filesystem root, nearest wins). Only one `.headers.*` file is used per directory, in this order: `.headers.yml`, `.headers.yaml`, `.headers.json`, `.headers.toml`.

```yaml
# `.headers.yml` — every request under this directory gets these headers
headers:
  X-Client: httpc

# Conditional rules (both filters are optional; omit = no restriction):
rules:
  - method: [POST, PUT, PATCH]          # a string or a list; case-insensitive
    url: '^https://api\.example\.com/'  # regex, unanchored search on the final URL
    headers:
      Authorization: 'Bearer {{token}}'
```

The same file as JSON and TOML:

```json
{
  "headers": { "X-Client": "httpc" },
  "rules": [
    { "method": ["POST", "PUT"], "url": "^https://api\\.example\\.com/",
      "headers": { "Authorization": "Bearer {{token}}" } }
  ]
}
```

```toml
[headers]
X-Client = "httpc"

[[rules]]
method = ["POST", "PUT"]
url = '^https://api\.example\.com/'

[rules.headers]
Authorization = 'Bearer {{token}}'
```

**Precedence** (for one header name): farthest directory < nearer directory < earlier rule < later rule < the `.http` file itself. A nearer file that exists but has no matching rule does not block the upward search — its headers and its ancestors' headers are still merged.

**Conflicts**: headers the `.http` request already declares win; `.headers.*` only fills in what is missing. A rule with `override: true` replaces the request's same-named headers instead (and it only matters when the rule actually wins).

**Values** support `{{variables}}` (environment files, session values, and dynamic ones like `{{$uuid}}`), resolved per request — a variable extracted by an earlier request in the same file is available to a later one's injected headers.

Files are read from disk on every run: save the `.headers.*` file before running. In the desktop GUI, create one from the workspace tree's **＋ New File** dialog (header rules have a fixed `.headers.<ext>` name, only the format varies). One file per directory is enforced there — if one already exists, the dialog reports it instead of creating a second one that would be silently ignored.

Values starting with `{{` must be quoted. Never put real tokens in the file itself; reference `{{token}}` from a private environment file.

## CLI

```text
httpc list <file>
httpc run <file> [--name <request-name>] [--index <n>] [--all] [-e <env>]
                [--var KEY=VALUE]... [--timeout <seconds>]
                [--insecure] [--no-follow] [-v] [--no-interceptor]
```

- `--all`: run every request in file order (mutually exclusive with `--name`/`--index`)
- `--insecure`: accept self-signed certificates (internal environments)
- `--no-follow`: disable redirect following globally (per-request equivalent: `# @no-redirect`)
- `-v`: print response headers
- `--no-interceptor`: skip directory interceptors (same-directory `*.interceptor.js|ts` are enabled by default)

## Planned / deferred

- automatic multipart/form-data boundary assembly (currently sent verbatim)
- `$random.locale.*` localized variants and the remaining faker classes (beer/shakespeare/superhero etc.)
- inline `> {% … %}` scripts (intentionally unsupported: scripts go through Directory Interceptors — the QuickJS engine ships with that feature, and inline syntax continues to fail loudly)
- Settings: light/dark theme switching (all current skins are dark), a full command-level rebinding system; proxy parsing for PAC scripts / GNOME·macOS desktop proxy settings (currently Windows registry + environment variables); heavier skeuomorphic details for the Rack skin (screws/levers etc.; currently token-level texture approximations)
- the CLI reading the same `settings.toml` (the CLI still uses `--insecure`/`--timeout` and environment variables)
- Monaco's built-in UI (context menu, find widget) and the interceptor API hover docs are not localized yet: Monaco NLS must be injected before the editor module loads, and switching languages requires restarting/reloading the editor
- comments in newly generated interceptor templates do not follow the UI language yet
- Traditional Chinese (zh-TW/zh-Hant) has no resource yet and falls back to English; it can be added later as an independent language translated from the English standard
