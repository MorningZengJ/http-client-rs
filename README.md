# http-client-rs

类似 IntelliJ IDEA HTTP Client 的命令行工具：在 `.http` 文件中按 IDEA 格式写好请求，直接发起。

```bash
httpc list requests.http          # 列出文件中的所有请求
httpc run requests.http           # 执行第一个请求
httpc run requests.http --name 告警列表分页查询
httpc run requests.http --index 2 -e dev --var token=abc
```

## 项目结构

| Crate | 说明 |
|-------|------|
| `crates/httpc-core` | 核心库：解析、环境变量、`{{}}` 替换、请求执行（后续 GUI 复用此库） |
| `crates/httpc-cli` | `httpc` 命令行，core 之上的薄壳 |

```bash
cargo build --release        # 产物：target/release/httpc.exe
cargo test                   # 单元测试（不需要网络）
cargo clippy --all-targets   # 静态检查
```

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
```

- `###` 分隔多个请求，其后的文本为请求名（`--name` 选择，支持中文）
- 请求行 `METHOD URL`，省略方法时默认 `GET`；尾部 `HTTP/1.1`/`HTTP/2`/`HTTP/3` 自动剥离
- 空行前为 header（按第一个 `:` 分割，值中冒号保留），空行后为 body
- 注释：`#` 与 `//` 均可，出现在请求行/header 区及 body 起始处；body 首行内容确定后不再剥离
- `>>` / `>>!` 响应保存指令：可解析不报错（**保存功能未实现**）
- 不支持（明确报错，不会静默发错请求）：`< ./file` body 文件引用、`> ...` 响应处理脚本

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

环境/CLI 中定义的同名变量优先（可覆盖动态变量）。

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

### 变量优先级（低 → 高）

1. 共享环境（远 → 近）
2. private 环境（远 → 近，且已授权）
3. CLI `--var KEY=VALUE`（最高，可重复）

单个环境自动选用；多个环境必须 `-e/--env` 指定（避免误发）。

## CLI

```text
httpc list <file>
httpc run <file> [--name <请求名>] [--index <n>] [-e <env>]
                [--var KEY=VALUE]... [--timeout <秒>]
                [--insecure] [--no-follow] [-v]
```

- `--insecure`：接受自签名证书（内网环境）
- `--no-follow`：全局不跟随重定向（单请求级用 `# @no-redirect`）
- `-v`：输出响应头

## 计划延后

- `< ./file` body 引入、multipart/form 与 x-www-form-urlencoded 自动格式化
- `>>` 响应保存、`> {% %}` 响应处理脚本
- `$random.email`、`$random.locale.*` 等其余动态变量
- GUI（基于 `httpc-core`）
