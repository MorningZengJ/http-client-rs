# http-client-rs

类似 IntelliJ IDEA HTTP Client 的工具集：在 `.http` 文件中按 IDEA 格式写好请求，用命令行或桌面 GUI 直接发起。

```bash
httpc list requests.http          # 列出文件中的所有请求
httpc run requests.http           # 执行第一个请求
httpc run requests.http --name 告警列表分页查询
httpc run requests.http --all     # 顺序执行全部，请求链变量向前流动
httpc run requests.http --index 2 -e dev --var token=abc
```

## 项目结构

| Crate / 目录 | 说明 |
|-------|------|
| `crates/httpc-core` | 核心库：解析、环境变量、`{{}}` 替换、请求执行、会话/请求链、编辑器诊断与补全（`analyze`） |
| `crates/httpc-cli` | `httpc` 命令行，core 之上的薄壳 |
| `gui/` | 桌面 GUI（Tauri 2 + React + Monaco），复用 core 的全部能力 |

```bash
cargo build --release        # 产物：target/release/httpc.exe
cargo test                   # 单元测试（不需要网络）
cargo clippy --all-targets   # 静态检查

# GUI 开发 / 构建（需要 Node.js）
cd gui && npm install
npm run tauri dev            # 开发模式（启动窗口）
npm run tauri build          # 产物：gui/src-tauri/target/release/
```

## 桌面 GUI

- **工作区**：左侧可挂载多个目录（Zed 式树），展示 `.http` / `.rest` 与环境配置 JSON；
  忽略目录等扫描配置以后由 **GUI 设置页**提供（当前为前端默认值，后端零硬编码）
- **多文件**：树中点击切换文件；**未保存修改时弹 Save / Discard / Cancel 确认**；
  挂载目录与上次打开的文件持久化（localStorage），重启恢复
- **请求列表**：左栏下方展示当前文件的请求（方法色条 + 名称 + URL）
- **Gutter 执行**：编辑器行号区的琥珀 ▶ 与请求行对齐，点击即执行该请求（IDEA 式）
- **编辑器**：Monaco（VS Code 同款内核）+ `.http` 专用 Monarch 语法
- **语法检查**：解析错误 → 红色波浪线；未定义变量 / 非法动态变量 → 黄色警告（后端 `analyze` 模块，与 CLI/LSP 共享）
- **语法提示**：按上下文补全——请求行补方法、header 区补常用 header、`{{` 内补环境/会话/动态变量、`> name = ` 后补提取源
- 编辑器内容**未保存也可直接 Run**（后端按 buffer 解析，路径仅用于定位环境/文件引用）
- 环境选择、Run / Run all、`>>` 保存结果、错误提示
- `Ctrl+S` 保存

## `.http` 格式支持

```text
### 请求名
# @no-redirect                ← 请求指令（还有 @no-cookie-jar、@no-auto-encoding）
// 也支持 // 注释
POST {{host}}/api/thing       ← 请求行尾部可写 HTTP/2（自动剥离）
Content-Type: application/json

{
  "id": "{{$random.uuid}}"    ← 动态变量
}
> token = json.data.token     ← 响应提取（请求链）

### 下一个请求
GET {{host}}/api/me
Authorization: Bearer {{token}}
>> {{$historyFolder}}/me.json ← 响应保存（>> 不覆盖，>>! 覆盖）
```

- `###` 分隔多个请求，其后的文本为请求名（`--name` 选择，支持中文）
- 请求行 `METHOD URL`，省略方法时默认 `GET`；尾部 `HTTP/1.1`/`HTTP/2`/`HTTP/3` 自动剥离
- 空行前为 header（按第一个 `:` 分割，值中冒号保留），空行后为 body
- 注释：`#` 与 `//` 均可，出现在请求行/header 区及 body 起始处；body 首行内容确定后不再剥离
- `< ./file.json` body 文件引用：路径相对 `.http` 文件；整个 body 只有一行 `< file` 时替换全部内容，否则按行替换（multipart 场景）。仅支持 UTF-8 文本文件
- `x-www-form-urlencoded` body 按 IDEA 方式自动格式化：`key = value` 分段、去空格、百分号编码（**写原始可读文本，不要预先编码**）
- 不支持（明确报错，不会静默发错请求）：`> {% … %}` JS 响应处理脚本

### 动态变量

语义对齐 IntelliJ 官方文档（`$timestamp` 为**秒**级 UNIX 时间戳，已用官方 CLI 行为验证）：

| 变量 | 含义 |
|------|------|
| `$uuid` / `$random.uuid` | UUID v4 |
| `$timestamp` | UNIX 时间戳（秒） |
| `$isoTimestamp` | ISO-8601 UTC（毫秒精度） |
| `$randomInt` | `[0, 1000)` 整数 |
| `$random.integer(from, to)` | `[from, to)` 整数，缺省 `[0, 1000)` |
| `$random.float(from, to)` | `[from, to)` 浮点，缺省 `[0, 1000)` |
| `$random.alphabetic(n)` / `$random.alphanumeric(n)` / `$random.hexadecimal(n)` | 指定长度随机串 |
| `$historyFolder` | 响应历史目录（`.http` 同级的 `.httpc-history/`），主要用于 `>>` 路径 |

环境/CLI 中定义的同名变量优先（可覆盖动态变量）。

## 请求链

`> name = source` 规则在响应到达后提取变量，供**后续请求**使用：

```text
### 登录
POST {{host}}/login
Content-Type: application/json

{"user": "me"}
> token = json.data.token      ← 从响应 JSON 提取
> request-id = header.X-Request-Id
> raw = body

### 业务请求（使用上一步的 token）
GET {{host}}/api/me
Authorization: Bearer {{token}}
```

`source` 三种形式：`json.path.to.value`（支持数组下标 `items.0.id`）、`header.<名称>`、`body`。

- `httpc run --all`：顺序执行整个文件，提取值立即对后续请求生效
- 跨进程：提取值写入 `.http` 同级的 `.httpc-session.json`（按环境分组，已 gitignore），下次运行自动可用
- 变量优先级（低 → 高）：共享环境 → private 环境 → 会话提取值 → CLI `--var`

## 环境文件

与 IDEA 同名兼容，放在 `.http` 文件所在目录或其**任一祖先目录**（向上查找至文件系统根目录，近者优先）：

- `http-client.env.json` — 共享环境，对下方所有 `.http` 可见
- `http-client.private.env.json` — 私有环境，默认**仅同目录** `.http` 可引用

```json
{
  "dev": {
    "host": "https://api.example.com",
    "token": "secret"
  }
}
```

### private 隔离与公开

private 文件通过保留键 `expose-to` 显式授权给其他 `.http`（路径相对于 private 文件所在目录，只沿祖先链发现，兄弟目录不会被扫描）：

```json
{
  "expose-to": ["./login.http", "api/users.http"],
  "dev": { "token": "secret" }
}
```

单个环境自动选用；多个环境必须 `-e/--env` 指定（避免误发）。

## CLI

```text
httpc list <file>
httpc run <file> [--name <请求名>] [--index <n>] [--all] [-e <env>]
                [--var KEY=VALUE]... [--timeout <秒>]
                [--insecure] [--no-follow] [-v]
```

- `--all`：按文件顺序执行全部请求（与 `--name`/`--index` 互斥）
- `--insecure`：接受自签名证书（内网环境）
- `--no-follow`：全局不跟随重定向（单请求级用 `# @no-redirect`）
- `-v`：输出响应头

## 计划延后

- multipart/form-data 的 boundary 自动组装（当前按原文发送）
- `$random.email`、`$random.locale.*` 等其余动态变量
- `> {% … %}` 脚本（如需要，评估轻量 JS 引擎）
- GUI（基于 `httpc-core`）
