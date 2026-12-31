<p align="center">
  <img src="docs/assets/logo.png" alt="httpc Logo" width="112">
</p>

<h1 align="center">httpc</h1>

<p align="center">
  一个轻量、IDEA 风格的 <code>.http</code> 客户端，同时提供桌面应用和命令行。
</p>

<p align="center">
  <a href="https://github.com/MorningZengJ/http-client-rs/releases"><img src="https://img.shields.io/github/v/release/MorningZengJ/http-client-rs?style=flat-square&label=release" alt="Release"></a>
  <a href="https://github.com/MorningZengJ/http-client-rs/releases"><img src="https://img.shields.io/github/downloads/MorningZengJ/http-client-rs/total?style=flat-square" alt="Downloads"></a>
  <a href="#许可证"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue?style=flat-square" alt="License"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/rust-1.89%2B-orange?style=flat-square&logo=rust" alt="Rust 1.89+"></a>
  <a href="https://tauri.app/"><img src="https://img.shields.io/badge/Tauri-2-24C8D8?style=flat-square&logo=tauri" alt="Tauri 2"></a>
  <a href="#安装"><img src="https://img.shields.io/badge/Windows%20%7C%20macOS%20%7C%20Linux-blue?style=flat-square" alt="平台：Windows、macOS、Linux"></a>
</p>

<p align="center">
  <strong>简体中文</strong> · <a href="README.md">English</a>
</p>

---

`httpc` 把 API 请求以纯文本 `.http` 文件的形式保存在被测代码旁边。
同一套 Rust 引擎同时驱动桌面工作台和 `httpc` 命令行，因此同一条请求
在编辑器、终端和 CI 中的执行结果完全一致。

它可以读取为 IntelliJ HTTP Client 编写的文件，并额外提供请求串联、
目录级拦截器和基于 Monaco 的桌面界面。

<p align="center">
  <img src="docs/assets/screenshot.png" alt="httpc 桌面客户端：请求编辑器、响应面板和工作区树" width="900">
</p>

## 特性

- **兼容 IDEA 的编写方式** — `###` 命名请求、`{{变量}}`、环境文件，以及
  `@no-redirect`、`@no-cookie-jar` 等请求级指令。
- **请求串联** — 用 `> token = json.data.token` 提取值并在后续请求中复用。
  会话持久化到 `.httpc-session.json`；`--var` 覆盖和 `run --all` 让同一条
  请求链可以脚本化执行。
- **文件请求体与响应落盘** — 用 `< ./payload.json` 从文件读取请求体，用
  `>>` 或 `>>!` 保存响应，并通过 `<>` 引用重新打开已保存的响应。
- **可编程拦截器** — 目录级的 `.interceptor.js` / `.interceptor.ts` 钩子
  （`onRequest`、`onResponse`）在嵌入式 QuickJS 运行时中执行，可使用
  `fetch`、`runRequest` 和 `resendRequest`。
- **IDEA 处理脚本** — `< {% %}` 预请求与 `> {% %}` 响应脚本，提供
  `client`、`request`、`response`、DOM/XPath、cookies、`crypto`/`jwt`/WebCrypto、
  外部脚本文件、common block 与 ES module 导入。
- **流式与实时请求** — SSE/NDJSON 的 `onEachLine`、带 `===` 消息块的
  `WEBSOCKET`、HTTP 或 WebSocket 的 GraphQL，以及
  `onEachMessage` 的 `unsubscribe`/`output`。Streams 工具窗口会实时显示
  消息帧，连接在运行结束后仍可查看，并可发送消息或主动关闭。
- **按需启用的 Shell 执行** — Node 风格 `exec` / `execFile` / `spawn` 及同步版本，
  由独立的高危开关控制，默认关闭。
- **集合迭代** — 按 JSON 数组变量的每个元素执行全部请求，脚本中可使用
  `request.iteration()` 与 `templateValue(i)`。
- **桌面工作台** — 多根工作区树、带诊断/补全/跳转定义的 Monaco 编辑器、
  请求与响应检查器、历史记录、脚本控制台中的 Tests 区块、全局变量查看器，
  以及可停靠的工具窗口。
- **从现有工具导入** — 支持 cURL、Postman、OpenAPI 和 HAR；可预览后再
  追加到现有文件或创建新文件。
- **传输控制** — 直连、系统、手动 HTTP、HTTPS 或 SOCKS5 代理；请求级
  `@proxy` / `@no-proxy` 覆盖；单次运行共享的 Cookie Jar；TLS 选项；以及带错误
  分类的连接探测。WebSocket 与 GraphQL 连接同样使用这些代理和证书设置，
  `https://` 代理支持到代理本身的 TLS（TLS-to-proxy）。
- **双语与自动更新** — 英文和简体中文界面，以及来自 GitHub Releases 的
  签名自动更新。

## 安装

### 桌面端

从 [GitHub Releases](https://github.com/MorningZengJ/http-client-rs/releases/latest)
下载最新安装包。

- **Windows 10/11 x64** — NSIS 安装包（`httpc_<version>_x64-setup.exe`）；
  Windows 11 已内置 WebView2。
- **macOS 11+（Apple Silicon 与 Intel）** — DMG（`httpc_<version>_aarch64.dmg` /
  `httpc_<version>_x64.dmg`）。应用为 ad-hoc 签名、未公证，首次打开需在
  “系统设置 → 隐私与安全性”中允许。
- **Linux x64** — AppImage（`httpc_<version>_amd64.AppImage`）或 Debian 包
  （`httpc_<version>_amd64.deb`）。AppImage 可能需要 FUSE（Ubuntu 22.04+ 安装
  `libfuse2`）；deb 面向提供 WebKitGTK 4.1 的 Debian/Ubuntu。

四个构建（Windows x64、macOS arm64/x64、Linux x64）都支持签名自动更新；
首个多平台版本需要手动安装一次。

### 命令行

需要 Rust 1.89 或更高版本（workspace 使用 edition 2024）。

```bash
git clone https://github.com/MorningZengJ/http-client-rs.git
cd http-client-rs
cargo install --path crates/httpc-cli
```

## 快速开始

在请求文件旁创建 `http-client.env.json`：

```json
{
  "dev": {
    "host": "https://examples.http-client.intellij.net"
  }
}
```

创建 `demo.http`：

```http
### Fetch IP and extract origin
GET {{host}}/ip
> origin = json.origin

### Reuse the extracted value
GET {{host}}/get?origin={{origin}}
>> {{$historyFolder}}/last-get.json
```

在终端中运行：

```bash
httpc list demo.http
httpc run demo.http --name "Fetch IP and extract origin" --env dev
httpc run demo.http --all --env dev
httpc run demo.http --env dev --var host=https://httpbin.org
```

也可以在桌面应用中打开该目录，选中 `demo.http`，按
<kbd>Ctrl</kbd>+<kbd>Enter</kbd> 运行光标所在的请求。

## `.http` 速查

| 语法 | 含义 |
| --- | --- |
| `### Name` | 开始一条请求；其后的文本是请求名称 |
| `{{name}}` | 来自环境或会话文件的变量 |
| `> name = json.path` | 从响应中提取值并写入会话 |
| `< ./file` | 从文件读取请求体 |
| `>> path` / `>>! path` | 保存响应；`!` 表示覆盖已有文件 |
| `<> path` | 引用之前保存的响应 |
| `@no-redirect` | 不跟随重定向 |
| `@no-cookie-jar` | 本条请求不读取也不写入 Cookie |
| `@no-auto-encoding` | 按原文发送表单请求体 |
| `@no-log` | 不把本条请求写入历史 |
| `@timeout 5s` / `@connection-timeout 2s` | 请求级读取 / 连接超时 |
| `@proxy <url>` / `@no-proxy` | 请求级代理覆盖 / 绕过运行级代理 |
| `< {% %}` / `> {% %}` | 预请求 / 响应处理脚本 |
| `={% %}` / `= common.js` | 文件级 common block / 导入 |
| `WEBSOCKET ws://…` + `===` | WebSocket 消息；`=== wait-for-server` 等待服务端消息 |
| `GRAPHQL http://…` / `ws://…` | HTTP 或 WebSocket 上的 GraphQL |
| `@items = ["a","b"]` + `--iterate items` | 按数组元素对全部请求各执行一次 |
| `{{$uuid}}`、`{{$timestamp}}` | 内置动态值；也支持 `$random.*` |

环境变量、会话值和命令行覆盖按上述顺序生效。
处理脚本默认 30 秒预算（`--script-timeout`）；Shell 执行需要单独开启
（`--allow-script-exec` 或 设置 → 通用）。
可运行的示例见 [`fixtures/`](fixtures)。

## 拦截器

目录中的 `.interceptor.ts` 会对该目录下的每条请求生效：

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

钩子可以使用 `fetch`、`runRequest` 和 `resendRequest`，也可以导入相对路径、
`https://` 或 `npm:` 模块。

> [!WARNING]
> 拦截器和控制台脚本以当前用户权限运行，且**不会**与网络隔离。
> 请只打开你信任的工作区。

## 安全

桌面应用将 `.http` 文件、导入内容和响应体视为不可信数据，并执行严格的
Content Security Policy、导航白名单、由后端持有的工作区根目录，以及
会话级文件授权。包括本地写入文件在内的完整模型见
[docs/security.md](docs/security.md)。

## 文档

- [安全模型](docs/security.md)
- [发布说明](docs/release-notes/)
- [示例请求与拦截器](fixtures)

## 开发

前置要求：

- Rust 1.89+，并安装 `clippy` 和 `rustfmt`（`rust-toolchain.toml` 会自动安装）
- Node.js `^20.19.0 || >=22.12.0` 和 npm
- Windows：桌面应用需要 MSVC C++ Build Tools 和 WebView2

```bash
# Rust workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets

# 桌面 GUI（所有 npm 命令都在 gui/ 下执行）
cd gui
npm ci
npm run tauri dev        # 开发模式
npm run tauri build      # 构建当前平台的安装包
npm test
npm run lint
npm run format:check
```

GitHub Actions 会在 Windows、Linux 和 macOS 上对 `feature/desktop-client`、`main`
的推送以及 Pull Request 运行与上面相同的检查：`cargo fmt`、`cargo clippy`、
`cargo test`、`npm run lint`、`npm run format:check`、`npm test`、`npm run build`
以及版本与更新器一致性检查（`.github/workflows/ci.yml`）。推送
`v<major>.<minor>.<patch>` 格式的 tag 会触发 `.github/workflows/release.yml`：
重新执行检查，在 Windows（NSIS）、macOS（arm64 + x64 DMG）、Linux（AppImage + deb）
上原生构建并上传到草稿 GitHub Release，全部完成后生成包含四个平台与多语言说明的
`latest.json` 并发布 Release；该 workflow 需要仓库 secrets
`TAURI_SIGNING_PRIVATE_KEY` 和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。
`scripts/release.mjs` 仍作为本地预检与当前平台产物准备工具保留。

## 项目结构

```text
crates/httpc-core/   解析器、执行器、环境与拦截器
crates/httpc-cli/    `httpc` 命令行二进制
gui/src/             React 19 + Monaco 前端
gui/src-tauri/       Tauri 2 后端与 IPC 命令
docs/                安全模型与发布说明
```

## 贡献

欢迎提交 Issue 和 Pull Request。创建 PR 前请先运行上面的格式、lint 和测试
命令；面向用户的改动请同时更新英文和简体中文。

## 许可证

本项目可在以下两种许可证中任选其一使用：

- Apache License, Version 2.0 — [LICENSE-APACHE](LICENSE-APACHE)
- MIT License — [LICENSE-MIT](LICENSE-MIT)
