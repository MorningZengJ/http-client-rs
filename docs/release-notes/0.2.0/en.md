httpc 0.2.0

- First release of httpc: an IDEA-style .http client with .http parsing, {{}} and dynamic variables, per-environment variable isolation, --var overrides and httpc run --all
- Request authoring: > name = extraction chains responses into later requests, with < ./file body references, x-www-form-urlencoded bodies and >> / >>! response saving
- Desktop GUI on Tauri 2 + React + Monaco: request list, editor, response panel, environment selector, network-console design, multiple skins, resizable panes and proxy settings (direct, system, manual, SOCKS5, connection probe) with system proxy bypass
- Workspace folder tree with multi-root mounts, gutter run buttons, multi-select, recycle-bin delete with undo/redo, and stale-mount badges with one-click unmount
- IDEA-style six-zone tool window dock with drag-to-re-dock, Alt shortcuts, and persistent layout and splitter sizes
- Directory interceptors powered by QuickJS: .js/.ts hooks (order/onRequest/onResponse), Deno-style imports, runRequest/resendRequest globals and formatted console logs
- Exchange window unifying request, response, history and logs, with jump, rerun, copy-as-cURL actions and auto-saved, folded <> response references
- Import requests from cURL, Postman, OpenAPI and HAR, with a preview, append or new-file options and optional merging of Postman variables into the environment file
- Editor diagnostics and context-aware completions, a configurable Alt+/ shortcut, formatting of selections or whole files across JSON, JS, TS, HTML, CSS, XML, Markdown and .http, per-file cursor/scroll persistence and Ctrl+click navigation
- English and Chinese UI with system-language detection and a language setting, plus a bilingual README
- Error and warning banner queue with an expandable notifications panel, file watching with live refresh, and conflict merging for external edits
- Automatic updates from GitHub Releases with auto-check, background download, an update banner and status-bar entry, and release notes rendered as Markdown in the active UI language
- Cookie jar per run (IDEA semantics): requests in one run share cookies, `@no-cookie-jar` opts a request out of both reading and writing them, and `@no-auto-encoding` sends form bodies exactly as written
