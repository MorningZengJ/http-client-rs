httpc 0.5.0

- IDEA 处理脚本：`< {% %}` 预请求与 `> {% %}` 响应脚本、外部脚本文件、文件级 common block（`={% %}` / `= file.js`），以及 `client` / `request` / `response`、DOM 与 XPath、cookies、URLSearchParams、btoa/atob、sleep 与定时器、ES module 导入。
- Crypto、JWT 与 Web Crypto：SHA-1/256/384/512、SHA-3、兼容 MD5、HMAC、RSA-OAEP、RSASSA-PKCS1-v1_5、RSA-PSS、ECDSA P-256/P-384/P-521、JWK 导入导出、wrapKey/unwrapKey，以及 HS/RS/PS/ES 算法的 `jwt.sign` / `jwt.verify` / `jwt.decode`。
- 流式与实时请求：SSE/NDJSON 的 `onEachLine`、带 `===` 与 `=== wait-for-server` 的 `WEBSOCKET`、HTTP 或 WebSocket 的 GraphQL `onEachMessage`、`unsubscribe` 与 `output`。WebSocket 与 GraphQL 连接继承 HTTP 代理和 TLS 设置，包括 `trust_all_certs` / `--insecure`。
- 实时 Streams 工具窗口：SSE/NDJSON 行与 WebSocket/GraphQL 帧随到随显，运行结束后仍可查看，并可在面板中发送消息或关闭连接。
- 请求级代理：`# @proxy <url>` 覆盖单条请求的运行级代理，`# @no-proxy` 绕过代理；HTTP 与 WebSocket/GraphQL 均适用。手动代理设置与代理 URL 现在支持 `https://`（到代理本身的 TLS），包括 WebSocket 经 HTTPS 代理时对 `wss://` 的嵌套 TLS。代理凭据在历史记录与 Exchange 面板中会被隐去。
- 按需启用的 Shell 执行：Node 风格 `exec`、`execFile`、`spawn` 及 `*Sync` 版本，由独立高危开关控制；默认关闭，启用拦截器不会自动打开。
- 变量与迭代：in-place `@name = value` 变量、进程级 `client.global` 变量与 headers，以及 `runAll(iterate)` / `--iterate` 集合迭代。
- 编辑器与桌面端：`WEBSOCKET` / `GRAPHQL` 补全与高亮、`@` 指令补全、common block 格式化与文件跳转、脚本控制台 Tests 区块、进程全局变量查看器、迭代对话框，以及启用 Shell 执行时的确认。
- 新增 scripts、DOM/XPath、crypto/JWT、streams 示例文件，并更新 README、安全说明与发布预检。
