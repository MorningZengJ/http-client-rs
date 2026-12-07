httpc 0.5.0

- IDEA handler scripts: `< {% %}` pre-request and `> {% %}` response scripts, external script files, file-level common blocks (`={% %}` / `= file.js`), `client` / `request` / `response`, DOM and XPath, cookies, URLSearchParams, btoa/atob, sleep and timers, and ES module imports.
- Crypto, JWT, and Web Crypto: SHA-1/256/384/512, SHA-3, MD5 compatibility, HMAC, RSA-OAEP, RSASSA-PKCS1-v1_5, RSA-PSS, ECDSA P-256/P-384/P-521, JWK import/export, wrapKey/unwrapKey, and `jwt.sign` / `jwt.verify` / `jwt.decode` for HS/RS/PS/ES algorithms.
- Streaming and realtime: SSE/NDJSON `onEachLine`, `WEBSOCKET` requests with `===` blocks and `=== wait-for-server`, GraphQL over HTTP or WebSocket with `onEachMessage`, `unsubscribe`, and `output`. WebSocket and GraphQL connections inherit the HTTP proxy and TLS settings, including `trust_all_certs` / `--insecure`.
- Live Streams tool window: SSE/NDJSON lines and WebSocket/GraphQL frames appear as they arrive, remain inspectable after the run, and can be answered or closed from the panel.
- Per-request proxies: `# @proxy <url>` overrides the run proxy for one request and `# @no-proxy` bypasses it, for HTTP and WebSocket/GraphQL alike. Manual proxy settings and proxy URLs now accept `https://` (TLS to the proxy), including WebSocket over an HTTPS proxy with nested TLS for `wss://`. Proxy credentials are redacted from history and the Exchange panel.
- Opt-in shell execution: Node-style `exec`, `execFile`, `spawn` and their `*Sync` variants behind a separate high-risk switch; off by default and never enabled by the interceptor switch alone.
- Variables and iteration: in-place `@name = value` variables, process-scoped `client.global` values and headers, and collection iteration with `runAll(iterate)` / `--iterate`.
- Editor and desktop: `WEBSOCKET` / `GRAPHQL` completion and highlighting, `@` directive completion, common-block formatting and file links, a Tests section in the script console, a process globals viewer, an iteration dialog, and a confirmation when enabling shell execution.
- New fixtures for scripts, DOM/XPath, crypto/JWT, and streams, plus updated README, security notes, and release preflight checks.
