httpc 0.5.0

- IDEA 处理脚本：`< {% %}` 预请求与 `> {% %}` 响应脚本，提供 `client`、`request` 与 `response` 对象，支持文件级 common block（`={% %}` / `= file.js`）、ES module 导入、DOM/XPath 查询、cookies、URLSearchParams、btoa/atob 以及 sleep 与定时器
- 脚本中的 Crypto 与 JWT：MD5、SHA-1/256/384/512 与 SHA-3 哈希、HMAC、RSA-OAEP、RSA-PSS、RSASSA-PKCS1-v1_5、ECDSA P-256/P-384/P-521、JWK 导入导出、wrapKey/unwrapKey，以及 HS/RS/PS/ES 算法的 `jwt.sign` / `jwt.verify` / `jwt.decode`
- 流式与实时请求：SSE/NDJSON 的 `onEachLine`、带 `===` 消息块与 `=== wait-for-server` 的 `WEBSOCKET`，以及 HTTP 或 WebSocket 的 GraphQL `onEachMessage`、`unsubscribe` 与 `output`
- 实时 Streams 工具窗口：SSE/NDJSON 行与 WebSocket/GraphQL 帧随到随显，运行结束后仍可查看，并可在面板中发送、关闭或清空
- 请求级传输控制：请求行末尾可指定 HTTP/1.0、HTTP/1.1、HTTP/2、HTTP/2 (Prior Knowledge) 或 HTTP/3，`@timeout` / `@connection-timeout` 控制单条请求的超时，`@no-log` 让请求不进入历史记录
- 请求级代理：`@proxy <url>` 覆盖运行级代理，`@no-proxy` 绕过代理；手动代理支持 `https://`（到代理本身的 TLS），WebSocket 与 GraphQL 连接共享代理和证书设置，包括经 HTTPS 代理访问 `wss://` 时的嵌套 TLS，代理凭据在历史记录与 Exchange 面板中会被隐去
- 按需启用的 Shell 执行：Node 风格 `exec`、`execFile`、`spawn` 及 `*Sync` 版本，由独立高危开关控制；默认关闭，启用拦截器不会自动打开
- 变量与迭代：in-place `@name = value` 变量、进程级 `client.global` 变量与 headers，以及按 JSON 数组元素逐个运行全部请求的 `runAll(iterate)` / `--iterate`，脚本中可使用 `request.iteration()` 与 `templateValue(i)`
- 编辑器与桌面端：`WEBSOCKET` / `GRAPHQL` 高亮与补全、`@` 指令补全、common block 格式化与文件跳转、脚本控制台的 Tests 区块与 `client.global` 查看器、迭代对话框，以及处理脚本超时与 Shell 执行的设置
- 历史记录可承载大响应：响应体以 base64 存储并保留原始字节数，单条上限 8 MiB，单条超大响应不再把历史文件推到 64 MiB 保存上限，旧版本的历史文件仍可加载
- 工具窗口、面板、状态栏、设置与对话框中的悬停提示会说明各控件的用途
- 新增处理脚本、DOM/XPath、crypto/JWT 与 streams 的可运行示例，并更新 README 与安全说明
