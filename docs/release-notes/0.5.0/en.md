httpc 0.5.0

- IDEA handler scripts: `< {% %}` pre-request and `> {% %}` response scripts with `client`, `request` and `response`, file-level common blocks (`={% %}` / `= file.js`), ES module imports, DOM/XPath queries, cookies, URLSearchParams, btoa/atob, and sleep and timers
- Crypto and JWT in scripts: MD5, SHA-1/256/384/512 and SHA-3 hashing, HMAC, RSA-OAEP, RSA-PSS, RSASSA-PKCS1-v1_5, ECDSA P-256/P-384/P-521, JWK import/export, wrapKey/unwrapKey, and `jwt.sign` / `jwt.verify` / `jwt.decode` for HS/RS/PS/ES algorithms
- Streaming and realtime requests: SSE/NDJSON with `onEachLine`, `WEBSOCKET` with `===` message blocks and `=== wait-for-server`, and GraphQL over HTTP or WebSocket with `onEachMessage`, `unsubscribe` and `output`
- Live Streams tool window: SSE/NDJSON lines and WebSocket/GraphQL frames arrive as they are produced, stay inspectable after the run, and can be answered, closed or cleared from the panel
- Per-request transport controls: a trailing HTTP/1.0, HTTP/1.1, HTTP/2, HTTP/2 (Prior Knowledge) or HTTP/3 token on the request line, `@timeout` / `@connection-timeout` for per-request deadlines, and `@no-log` to keep a request out of history
- Per-request proxies: `@proxy <url>` overrides the run proxy and `@no-proxy` bypasses it; manual proxies accept `https://` with TLS to the proxy, WebSocket and GraphQL connections share the proxy and certificate settings including nested TLS for `wss://` through an HTTPS proxy, and proxy credentials are redacted from history and the Exchange panel
- Opt-in shell execution: Node-style `exec`, `execFile`, `spawn` and their `*Sync` variants behind a separate high-risk switch that is off by default and is not enabled by the interceptor switch
- Variables and iteration: in-place `@name = value` variables, process-wide `client.global` values and headers, and running every request once per element of a JSON array with `runAll(iterate)` / `--iterate`, with `request.iteration()` and `templateValue(i)` available to scripts
- Editor and desktop support: `WEBSOCKET` / `GRAPHQL` highlighting and completion, `@` directive completion, common-block formatting and file links, a Tests section and `client.global` viewer in the script console, an iteration dialog, and settings for the handler script timeout and shell execution
- History keeps large responses: bodies are stored as base64 with their original byte count and an 8 MiB per-entry cap, so a single huge response no longer pushes the history file past the 64 MiB save limit, and history files from older versions still load
- Descriptive hover hints across tool windows, panels, the status bar, settings and dialogs
- New runnable fixtures for handler scripts, DOM/XPath, crypto/JWT and streams, plus updated README and security notes
