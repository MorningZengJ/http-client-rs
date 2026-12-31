<p align="center">
  <img src="docs/assets/logo.png" alt="httpc logo" width="112">
</p>

<h1 align="center">httpc</h1>

<p align="center">
  A lightweight, IDEA-style <code>.http</code> client for the desktop and the command line.
</p>

<p align="center">
  <a href="https://github.com/MorningZengJ/http-client-rs/releases"><img src="https://img.shields.io/github/v/release/MorningZengJ/http-client-rs?style=flat-square&label=release" alt="Release"></a>
  <a href="https://github.com/MorningZengJ/http-client-rs/releases"><img src="https://img.shields.io/github/downloads/MorningZengJ/http-client-rs/total?style=flat-square" alt="Downloads"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue?style=flat-square" alt="License"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/rust-1.89%2B-orange?style=flat-square&logo=rust" alt="Rust 1.89+"></a>
  <a href="https://tauri.app/"><img src="https://img.shields.io/badge/Tauri-2-24C8D8?style=flat-square&logo=tauri" alt="Tauri 2"></a>
  <a href="#install"><img src="https://img.shields.io/badge/Windows%20%7C%20macOS%20%7C%20Linux-blue?style=flat-square" alt="Platform: Windows, macOS, Linux"></a>
</p>

<p align="center">
  <a href="README.zh-CN.md">简体中文</a> · <strong>English</strong>
</p>

---

`httpc` keeps your API requests as plain-text `.http` files beside the code they test.
One Rust engine powers both the desktop workbench and the `httpc` CLI, so the same
request runs identically in the editor, in a terminal, and in CI.

It reads files written for the IntelliJ HTTP Client and adds request chaining,
directory-scoped interceptors, and a Monaco-based desktop UI.

<p align="center">
  <img src="docs/assets/screenshot.png" alt="httpc desktop client with the request editor, response panel, and workspace tree" width="900">
</p>

## Features

- **IDEA-compatible authoring** — `###` named requests, `{{variables}}`, environment
  files, and per-request flags such as `@no-redirect` and `@no-cookie-jar`.
- **Chained requests** — extract values with `> token = json.data.token` and reuse
  them in later requests. Sessions persist to `.httpc-session.json`; `--var`
  overrides and `run --all` make the same chain scriptable.
- **File bodies and response saving** — read a body with `< ./payload.json`, save
  responses with `>>` or `>>!`, and reopen saved responses through `<>` references.
- **Programmable interceptors** — directory-scoped `.interceptor.js` / `.interceptor.ts`
  hooks (`onRequest`, `onResponse`) run in an embedded QuickJS runtime with
  `fetch`, `runRequest`, and `resendRequest`.
- **IDEA handler scripts** — `< {% %}` pre-request and `> {% %}` response scripts
  with `client`, `request`, `response`, DOM/XPath, cookies, `crypto`/`jwt`/WebCrypto,
  external script files, common blocks, and ES module imports.
- **Streaming and realtime** — SSE/NDJSON with `onEachLine`, `WEBSOCKET` requests
  with `===` message blocks, GraphQL over HTTP or WebSocket, and
  `onEachMessage` with `unsubscribe`/`output`. The Streams tool window shows
  frames live, keeps the connection after the run, and can send frames or
  close it.
- **Opt-in shell execution** — Node-style `exec` / `execFile` / `spawn` and their
  sync variants, behind a separate high-risk switch that is off by default.
- **Collection iteration** — run every request once per element of a JSON-array
  variable, with `request.iteration()` and `templateValue(i)` in scripts.
- **Desktop workbench** — multi-root workspace tree, Monaco editor with diagnostics,
  completions and go-to-definition, request/response inspectors, history, a Tests
  section in the script console, a global-variable viewer, and dockable tool windows.
- **Import from existing tools** — cURL, Postman, OpenAPI, and HAR, with a preview
  before appending to an existing file or creating a new one.
- **Transport control** — direct, system, manual HTTP, HTTPS, or SOCKS5 proxies;
  per-request `@proxy` / `@no-proxy` overrides; per-run cookie jar; TLS options;
  and a connection probe with classified errors. WebSocket and GraphQL
  connections share the same proxy and certificate settings, including
  TLS-to-proxy for `https://` proxies.
- **Bilingual and self-updating** — English and Simplified Chinese UI, plus signed
  updates from GitHub Releases.

## Install

### Desktop

Download the latest installer from
[GitHub Releases](https://github.com/MorningZengJ/http-client-rs/releases/latest).

- **Windows 10/11 x64** — NSIS installer (`httpc_<version>_x64-setup.exe`);
  WebView2 is included with Windows 11.
- **macOS 11+ (Apple Silicon and Intel)** — DMG (`httpc_<version>_aarch64.dmg` /
  `httpc_<version>_x64.dmg`). The app is ad-hoc signed, not notarized, so the
  first launch must be allowed in System Settings → Privacy & Security.
- **Linux x64** — AppImage (`httpc_<version>_amd64.AppImage`) or Debian package
  (`httpc_<version>_amd64.deb`). The AppImage may need FUSE (`libfuse2` on
  Ubuntu 22.04+); the deb targets Debian/Ubuntu with WebKitGTK 4.1.

Signed in-app updates are available on all four builds (Windows x64, macOS
arm64/x64, Linux x64); the first multi-platform release has to be installed
manually once.

### CLI

Requires Rust 1.89 or newer (the workspace uses edition 2024).

```bash
git clone https://github.com/MorningZengJ/http-client-rs.git
cd http-client-rs
cargo install --path crates/httpc-cli
```

## Quick start

Create `http-client.env.json` next to your request file:

```json
{
  "dev": {
    "host": "https://examples.http-client.intellij.net"
  }
}
```

Create `demo.http`:

```http
### Fetch IP and extract origin
GET {{host}}/ip
> origin = json.origin

### Reuse the extracted value
GET {{host}}/get?origin={{origin}}
>> {{$historyFolder}}/last-get.json
```

Run it from the terminal:

```bash
httpc list demo.http
httpc run demo.http --name "Fetch IP and extract origin" --env dev
httpc run demo.http --all --env dev
httpc run demo.http --env dev --var host=https://httpbin.org
```

Or open the folder in the desktop app, select `demo.http`, and press
<kbd>Ctrl</kbd>+<kbd>Enter</kbd> to run the request under the cursor.

## `.http` essentials

| Syntax | Meaning |
| --- | --- |
| `### Name` | Start a request; the trailing text is its name |
| `{{name}}` | Variable from the environment or the session file |
| `> name = json.path` | Extract a value from the response into the session |
| `< ./file` | Read the request body from a file |
| `>> path` / `>>! path` | Save the response; `!` overwrites an existing file |
| `<> path` | Reference a previously saved response |
| `@no-redirect` | Do not follow redirects |
| `@no-cookie-jar` | Do not read or write cookies for this request |
| `@no-auto-encoding` | Send a form body exactly as written |
| `@no-log` | Do not record this request in history |
| `@timeout 5s` / `@connection-timeout 2s` | Per-request read / connect timeouts |
| `@proxy <url>` / `@no-proxy` | Per-request proxy override / bypass the run proxy |
| `< {% %}` / `> {% %}` | Pre-request / response handler scripts |
| `={% %}` / `= common.js` | File-level common block / imports |
| `WEBSOCKET ws://…` + `===` | WebSocket messages; `=== wait-for-server` waits for a frame |
| `GRAPHQL http://…` / `ws://…` | GraphQL over HTTP or WebSocket |
| `@items = ["a","b"]` + `--iterate items` | Run all requests once per array element |
| `{{$uuid}}`, `{{$timestamp}}` | Built-in dynamic values; `$random.*` is also available |

Environment variables, session values, and CLI overrides are applied in that order.
Handler scripts default to a 30-second budget (`--script-timeout`); shell execution
is a separate opt-in (`--allow-script-exec` or Settings → General).
See [`fixtures/`](fixtures) for runnable examples.

## Interceptors

A `.interceptor.ts` file applies to every request in its directory:

```ts
export function order() {
  return 10;
}

export async function onRequest(request) {
  const login = await runRequest("auth.http", "login");
  request.headers.Authorization = `Bearer ${JSON.parse(login.body).token}`;
}

export function onResponse(response, request) {
  response.headers["X-Hook-Seen"] = request.url;
}
```

Hooks can use `fetch`, `runRequest`, and `resendRequest`, and import relative,
`https://`, or `npm:` modules.

> [!WARNING]
> Interceptors and console scripts run with your user privileges and are **not**
> sandboxed from the network. Only open workspaces you trust.

## Security

The desktop app treats `.http` files, imported content, and response bodies as
untrusted data. It enforces a strict Content Security Policy, a navigation
allowlist, backend-owned workspace roots, and session-scoped file grants. The
full model, including local files written by the app, is documented in
[docs/security.md](docs/security.md).

## Documentation

- [Security model](docs/security.md)
- [Release notes](docs/release-notes/)
- [Example requests and interceptors](fixtures)

## Development

Prerequisites:

- Rust 1.89+ with `clippy` and `rustfmt` (`rust-toolchain.toml` installs them)
- Node.js `^20.19.0 || >=22.12.0` and npm
- Windows: MSVC C++ Build Tools and WebView2 for the desktop app

```bash
# Rust workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets

# Desktop GUI (all npm commands run from gui/)
cd gui
npm ci
npm run tauri dev        # development app
npm run tauri build      # bundles for the current platform
npm test
npm run lint
npm run format:check
```

GitHub Actions runs the same checks on Windows, Linux and macOS for pushes to
`feature/desktop-client` and `main` and for pull requests:
`cargo fmt`, `cargo clippy`, `cargo test`, `npm run lint`, `npm run format:check`,
`npm test`, `npm run build`, and the version/updater consistency check
(`.github/workflows/ci.yml`). Pushing a `v<major>.<minor>.<patch>` tag runs
`.github/workflows/release.yml`, which repeats the checks, builds the Windows
(NSIS), macOS (arm64 + x64 DMG) and Linux (AppImage + deb) bundles natively,
uploads them to a draft GitHub Release, then generates `latest.json` with all
four platforms and the localized notes and publishes the Release; the workflow
requires the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. `scripts/release.mjs` remains the local
preflight and artifact builder for the current platform.

## Project structure

```text
crates/httpc-core/   parser, executor, environments, interceptors
crates/httpc-cli/    the `httpc` command-line binary
gui/src/             React 19 + Monaco frontend
gui/src-tauri/       Tauri 2 backend and IPC commands
docs/                security model and release notes
```

## Contributing

Issues and pull requests are welcome. Run the format, lint, and test commands
above before opening a PR, and keep user-visible changes in both English and
Simplified Chinese.

## License

Licensed under either of

- Apache License, Version 2.0 — [LICENSE-APACHE](LICENSE-APACHE)
- MIT License — [LICENSE-MIT](LICENSE-MIT)

at your option.
