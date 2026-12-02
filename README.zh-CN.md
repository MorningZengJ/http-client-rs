[English](README.md) | **简体中文**

> 本文档为 [English](README.md) 的简体中文翻译；如有出入，以英文版为准。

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
| `crates/httpc-core` | 核心库：解析、环境变量、`{{}}` 替换、请求执行、会话/请求链、目录拦截器（QuickJS 引擎）、编辑器诊断与补全（`analyze`） |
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

- **工作区**：左侧可挂载多个目录（Zed 式树），展示 `.http` / `.rest`、环境配置
  JSON、目录拦截器 `*.interceptor.js|ts`，以及常见代码/文档文件（js/ts/html/css/
  xml/md/json 等，可格式化）；忽略目录等扫描配置由 **GUI 设置页**提供
  （存 `settings.toml`，后端零硬编码）；支持 **多选**——Ctrl/Cmd+点击切换、
  Shift+点击按可见顺序选区间，Delete/工具栏/右键删除前弹框二次确认，删除项进
  系统回收站（文件夹递归、挂载根删除后卸载）；`Ctrl+Z` 撤销、`Ctrl+Y` 重做；
  Rust 文件监听所有挂载目录：新增/删除/重命名实时刷新树，内容变化实时刷新已打开
  标签（干净标签静默重载；有未保存修改时弹窗选择重新加载/保留修改/智能合并/
  手动合并）；工作区外文件在窗口重新聚焦时补刷
- **标签页**：编辑器顶部 IDEA 式标签条——点击切换、× 关闭（关闭未保存标签时弹
  Save / Discard / Cancel，Save 为保存并关闭）、中键关闭；
  每个标签独立缓冲/撤销历史，切换零成本；挂载目录与打开的标签持久化，重启恢复
- **新建文件**：统一走**工作区侧**——文件夹行 hover 出现 ＋ → IDEA 式
  「New File」弹窗（名称输入在上、类型列表在下：请求 / 拦截器；回车创建，
  Esc 或点弹窗外取消）→ 创建于该文件夹并打开；输入不带后缀、创建时自动
  补全，名称含 `/` 则创建子目录；后端 `create_new`，已存在即报错
- **新建环境文件**：编辑器工具行（标签下方）的 **Run with: 环境下拉**尾部
  「＋ New environment file…」→ 无需输入，直接在当前 `.http` 文件所在目录
  创建默认 `http-client.env.json` 并打开（已存在则打开现有文件），随后刷新
  各标签的环境列表
- **导入**：**Run with:** 左侧的 **导入** 按钮支持 cURL 命令（可粘贴一条或多条）、
  Postman 集合 v2.0/v2.1（含 Apifox 导出的 Postman）、OpenAPI 3.x / Swagger 2.0
  JSON 或 YAML（含 Apifox 导出的 OpenAPI）以及 HAR 1.2；生成的 `.http` 在
  **可编辑预览**中展示；单请求导入追加到当前文件，多请求可选「新建 .http 文件」
  或「追加」，追加位置（文件开头/末尾）在 设置 → 通用 中配置；Postman 变量默认
  保留为 `{{name}}` 引用，可勾选把变量值写入 `http-client.env.json`（secret 值
  会以明文写入并提示）；不解析 Apifox 原生 `.apifox.json`，请先导出为
  Postman 或 OpenAPI
- **编辑器工具行**（替代原顶部 header）：`Run with:` 环境选择（带图标）+ 橙色
  **Run 分裂按钮**——Run 执行光标所在请求，▾ 列出文件内全部请求与 Run all；
  该行只在 `.http` 标签显示（env/拦截器标签隐藏整行）；
  **单请求执行也可用行号旁 gutter ▶**
- **自动保存（IDEA 式）**：打字不写盘；窗口失焦、执行请求前、关闭窗口和
  全局 `Ctrl+S`（可改键）时保存；可选「空闲 N 秒保存」（0 = 关闭）；每次保存前校验磁盘版本，
  外部修改不会被静默覆盖，而是进入重新加载/合并对话框；保存失败在右下弹错误横幅
  并记入通知面板；关闭仍有未保存修改的标签时弹 Save / Discard / Cancel
- **多文件**：树中点击切换/打开文件；环境文件用 Monaco 官方 JSON 语言
  （语法校验 + 补全），保存后自动刷新 `.http` 标签的环境名列表
- **请求列表**：左栏下方展示当前文件的请求（方法色条 + 名称 + URL）；环境标签显示说明文案
- **Gutter 执行**：编辑器行号区的琥珀 ▶ 与请求行对齐，点击即执行该请求（IDEA 式）
- **编辑器状态行**：语言 chip · 行/列（随光标）· UTF-8 · 内容大小 · **格式化**
  （默认 `Ctrl+Alt+L`，可改键；有选区格式化选区，否则格式化整篇。JSON/JS/TS/HTML/CSS
  走 Monaco 官方语言服务，XML 走 `xml-formatter`，Markdown 走 Prettier；
  `.http` 另有结构规范化规则，见下方「格式化」）
- **响应页签**：Response / Headers / Cookies（Cookies 解析响应
  `Set-Cookie`，属性灰字附注），读出卡常驻各页签；空态带线性文档图形
- **Exchange 合并窗口（Request/Response 同屏）**：上半区展示本次**实际发出**
  的请求——变量替换与 `onRequest` 拦截之后的最终形态（方法色读出卡 +
  环境/标志位 + 请求头 + JSON 美化的 body），下半区展示响应读出卡与
  Response/Headers/Cookies/Logs 页签；两区各有一个整行可点的折叠区头
  （▸/▾，折叠仅会话内生效，手风琴式——任一时刻至少展开一区），中间分隔条可拖动调高（双击复位），
  `Alt+3` 切换整个窗口
- **请求记录栏（Exchange 窗口左侧）**：执行过的接口按**文件分组**持久记录（同文件内
  有 `###` 名称的请求按名称唯一——改方法或 URL 重跑只刷新该行，未命名请求按
  方法+URL 唯一，同名重复块共用一行；上限 200 条），行悬停 × 可删（只删记录、不碰
  `.http` 文件）；Request/Response 两面板**只跟随该面板的选中项**——切换
  文件、点请求列表行不再改变它们；与 Exchange 同窗停靠下左，中间竖向分隔条可
  拖动调宽（双击复位、宽度随 `httpc.layout` 持久化），记录存
  `%APPDATA%\com.httpc.app\history.json`（tmp+rename 原子写，损坏时静默
  回空）
- **底部状态栏**：就绪 / 运行中… / 错误 · 环境（与工具行同一状态
  双向同步，下拉向上弹） · 代理（manual 显示 `host:port`，system 经
  `effective_proxy` 命令读真实系统代理地址，点击打开设置） ·
  在线 / 离线（`navigator.onLine`） · 设置齿轮
- **图标体系**：全应用统一 Tabler 线性图标（工作区头、树文件夹/文件、标签关闭、
  工具窗口停靠条、响应页签、状态栏、设置页），仅保留必要的文字徽标（GET/POST 方法、
  http/json 芯片、脏点）
- **IDEA 式工具窗口（6 贴靠区）**：左上/左下、右上/右下、下左/下右六个停靠区，
  同一区同时只显示一个窗口；三条边各有图标停靠条，图标按所属区分两端分组、
  随停靠位置摆位（点击显示/隐藏，`Alt+1…5` 切换工作区/请求/Exchange/通知/脚本控制台，
  可在设置 → 快捷键改键）；
  **通知面板**只记录失败与警告（成功执行不入列），带未读徽标；脚本控制台在窗口
  隐藏但有新脚本输出时，停靠条图标显示未读圆点；错误/警告同时在
  右下角弹浮动横幅（最多 3 条、向上堆叠，警告 5s 自动关闭、错误需手动关闭，
  多余的排队补位），面板条目可展开查看完整多行详情；
  拖窗口头或按住图标拖动均可换区（拖拽时六块投放区整块高亮、松手即落、
  Esc 取消），或 ⋮ 菜单「移动到 左上…下右/隐藏」；边内上下（或左右）两区
  之间有分隔线可拖调，Exchange 窗口内部的历史/详情也是可拖的左右分栏；悬停亮强调色、双击复位；编辑器恒居中、状态栏恒定；
  布局存 localStorage（`httpc.layout`，启动时自动迁移旧 `httpc.split*` 并删除旧键）
- **Ctrl+点击跳转**：`{{变量}}` 悬停显示下划线，Ctrl+Click 跳到定义——
  优先同文件 `> name =` 提取规则，其次环境文件中的键（含 private/expose-to
  与目录优先级），最后 `.httpc-session.json`；`>> 保存路径` 与 `< body 文件
  引用` 跳到被引用的文件（路径支持 `{{}}` 代入，文件不存在则无动作）；
  `$` 动态变量无定义、不生成链接
- **编辑器**：Monaco（VS Code 同款内核）+ `.http` 专用 Monarch 语法
- **语法检查**：解析错误 → 红色波浪线；未定义变量 / 非法动态变量 → 黄色警告
  （后端 `analyze` 模块，与 CLI/LSP 共享）；`$` 前缀解析失败提示
  `unsupported dynamic variable`（区别于普通变量的 `undefined variable`）
- **语法提示**：按上下文补全——请求行补方法、header 区补常用 header、
  `{{` 内补环境/会话/动态/faker 变量、`> name = ` 后补提取源；
  **前缀匹配默认忽略大小写**（设置页「编辑器」可关闭）
- **设置页**（工作区头部 ⚙）：**Premium Dark** 布局——标题栏 + 152px 线性图标导航
  （Tabler）+ 面板（mono 眉标/主标题/一句话目的/分组卡片）+ 固定底部操作栏，
  对话框独立色板 `--st-*`（强调色跟随当前皮肤）；持久化于 Tauri
  `app_config_dir()/settings.toml`（TOML + serde，缺失/损坏字段自动回默认）——
  - 通用：请求超时秒数、空闲自动保存秒数（0 = 关闭）、**目录拦截器开关 + 脚本缓存清除**、导入追加位置（文件末尾/开头）
  - 语言：**自动（跟随系统）/ English / 简体中文**；保存后生效，后续新增语言从英文标准翻译
  - 外观：**三款皮肤**（控制台 / 机架 / 精密 IDE，点选即存即生效）、等宽字体、字号
    （实时生效）；皮肤为独立模块 `src/skins/`（一皮肤一 CSS 文件 + 注册表，
    `App.css` 零皮肤分支、只消费 token），全应用换肤（`html[data-skin]` +
    Mantine 主题随动），加新皮肤 = 加一个文件 + 一条注册
  - 编辑器：补全忽略大小写、自动换行
  - 代理：**不代理 / 自动（系统）/ 手动（HTTP、SOCKS5，含账号密码）** 三态；
    系统代理 Windows 读 `Internet Settings` 注册表、其他平台回落环境变量；
    **连接测试**：输入地址（默认空）→ 点「测试连接」→ 仪表卡显示状态色顶条、
    **荧光延迟大数**与错误分类（失败给 timeout/dns/tls…），地址持久化并下次回显
  - 安全：**信任所有证书（跳过 TLS 校验）**，默认关、带安全警告（对应 CLI `--insecure`）
  - 工作区：扫描忽略目录列表（保存后立即重扫）；**响应输出**：可选开启的响应体自动保存——开关、默认输出目录与**工作区目录树**（每个目录可设置自己的输出路径；留空继承最近上级目录，离 `.http` 最近的目录优先，默认目录优先级最低）
  - 快捷键：可搜索的快捷键编辑器，覆盖**所有应用级与编辑器命令**——保存、工具窗口开关、工作区删除撤销/重做、运行/格式化/补全，以及 Monaco 的查找/替换/跳转行/注释/行操作；点击输入框后按下组合键即可录制；每个命令支持多个键位（重做默认 `Ctrl+Y` 与 `Ctrl+Shift+Z`）；键位冲突时禁止保存；**`Ctrl+S` 全局生效**（保存当前文件；设置页打开时保存设置草稿）
- **错误可读**：请求失败在右下角弹错误横幅并记入通知面板，面板条目可展开查看
  **完整原因链**（如 `request failed: … : invalid peer certificate: NotValidForName`），
  不再只有 `error sending request for url`
- 编辑器内容**未落盘也可直接执行**（后端按 buffer 解析，路径仅用于定位环境/文件引用）
- 工作区头部 ↥ 可直接打开工作区外的文件（`.http` 与常见代码/文档类型）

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
- **响应输出**（设置 → 工作区，**默认关闭**）：开启后 GUI 每次运行把响应体保存为 `YYYY-MM-DDTHHMMSS.<状态码>.<扩展名>`（本地时间，扩展名按 Content-Type 推断：json/html/xml/txt），目录取配置的输出目录（留空 = 与 `.http` 同目录），并在对应请求块内插入 `<> 文件名` 引用行（最新在上）；目录路径在**工作区所有目录的树**上编辑——路径留空的目录继承最近上级目录，修改上级会立即作用于所有继承的下级，默认输出目录是优先级最低的兜底；输出目录不可写/无法创建只弹警告，不影响请求本身。`<>` 是纯响应引用，不触发保存（CLI 不自动保存，`>>` 仍是其唯一保存通道）；Ctrl+Click 会在所有配置的输出目录中按文件名查找（激活标签时建立索引，`<>` 行变化时刷新）
- `x-www-form-urlencoded` body 按 IDEA 方式自动格式化：`key = value` 分段、去空格、百分号编码（**写原始可读文本，不要预先编码**）
- 不支持（明确报错，不会静默发错请求）：`> {% … %}` JS 响应处理脚本——同文件的
  响应处理请改用下方「目录拦截器」的 `onResponse` 钩子

### 格式化

触发：状态栏「格式化」或 `Ctrl+Alt+L`（设置 → 快捷键可改键）。

- **选区规则**：有选区时，选区完全落在一个 body 内 → 只格式化该 body；否则扩展到与选区相交的完整请求块（最小完整单元）。无选区 → 格式化整篇。
- **`.http` 结构规则**（整篇或块级选区）：
  - 请求行紧邻 `###`/块首注释，headers 紧邻请求行，不插入空行；
  - headers 规范为 `Name: Value`（冒号后恰好 1 个空格，空值为 `Name:`），所有结构行修剪行尾空白；
  - headers 与 body 之间恰好 1 个空行；
  - 请求之间至少 1 个空行，已有的多个空行保留；
  - `###` 后不留空行；文件首尾空行清理，末尾恰好 1 个换行；
  - 同一请求块内被空行隔开的 `<>` 行合并为一组，上下各 1 个空行；格式化覆盖到的 `<>` 组自动折叠；
  - 请求行/header 文本/注释/指令不重排、不改写；缩进的 `###` 属于 body，不提升为分隔符。
- **`.http` body**：JSON 缩进 2 空格；form 按 `key = value` 逐行（发送端负责百分号编码，格式化不编码）；XML 走 `xml-formatter`（2 空格缩进、尊重 `xml:space`）；含 `< file` 引用的 body 跳过；HTML body 暂不支持。
- **其他文件**：JSON/JS/TS/HTML/CSS 用 Monaco 官方语言服务；XML 用 `xml-formatter`；Markdown 用 Prettier（`proseWrap: preserve`，不重排中文）；其他类型明确提示暂不支持。
- 部分 body 无法格式化时保留原文并弹警告通知；整体不可格式化时弹错误通知。多选区只处理主选区（Monaco 内置语言会处理全部选区）。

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
| `$random.email` | 随机邮箱地址 |
| `$historyFolder` | 响应历史目录（`.http` 同级的 `.httpc-history/`），主要用于 `>>` 路径 |

环境/CLI 中定义的同名变量优先（可覆盖动态变量）。

#### Faker 随机数据变量

对齐 IDEA 文档「More dynamic variables」：支持 Java faker 库**无参方法**的
点路径写法，如 `{{$random.name.lastName}}`。由 [`fake`] crate 生成，补全与
执行共用同一张表（`httpc-core/src/faker.rs`），常用类覆盖：

- `name` — `firstName` / `lastName` / `fullName` / `nameWithMiddle` /
  `prefix` / `suffix` / `username`
- `internet` — `emailAddress` / `safeEmailAddress` / `freeEmail` /
  `userName` / `domainName` / `domainWord` / `domainSuffix` /
  `ipAddress` / `ipV4Address` / `ipV6Address` / `macAddress` /
  `userAgent` / `userAgentAny` / `image`
- `address` — `city` / `cityPrefix` / `citySuffix` / `streetName` /
  `streetSuffix` / `streetAddress` / `buildingNumber` /
  `secondaryAddress` / `zipCode` / `country` / `countryCode` / `state` /
  `stateAbbr` / `timeZone` / `latitude` / `longitude`
- `lorem` — `word` / `sentence` / `paragraph`
- `company` — `name` / `suffix` / `catchPhrase` / `bs`
- `phoneNumber` — `phoneNumber` / `cellPhone`
- 其余：`bool.bool`、`color.name` / `color.hex` / `color.rgb`、
  `number.randomDigit`、`job.title` / `job.seniority` / `job.field` /
  `job.position`、`$random.email`

未覆盖的类（beer、shakespeare、superhero、team、university、
`$random.locale.*` 等）明确提示 `unsupported dynamic variable`，不会静默
发错请求；`{{…}}` 内输入时补全同样忽略大小写。

[`fake`]: https://crates.io/crates/fake

## 目录拦截器 `*.interceptor.js|ts`

在 `.http` **同一目录**放入任意数量的 `auth.interceptor.js`、`trace.interceptor.ts` …，
该目录下所有 `.http` 的每次执行都会先经过它们（仅同目录，不向上查找）。
设置页「通用 → 拦截器」可全局停用（停用后脚本连解析都不发生）；CLI 对应 `--no-interceptor`。

新建文件自带模板（工作区 ＋ → 类型选「拦截器」），钩子与导入示例开箱可用：

```js
export function order() { return 10; }                // 可选：执行顺序（升序，缺省 0，平局按文件名）

export async function onRequest(request) {            // 可选：发送前（{{}} 变量替换之后）
  request.headers.Authorization = "Bearer " + token;
  // return { ...request, method: "POST" };           // 也可返回替换对象
}

export async function onResponse(response, request) { // 可选：收到响应后（先于 >> 保存与 > 提取）
  if (response.status === 401) throw new Error("未授权");
  // 或：检测未登录 → 重新登录 → 重发本请求，用重试响应替换本次响应：
  // if (response.status === 401 && response.body.includes("未登录")) {
  //   const login = await runRequest("auth.http", "login");
  //   request.headers.Authorization = "Bearer " + JSON.parse(login.body).token;
  //   return await resendRequest(request); // 重试响应即最终响应（不会再次进入 onResponse）
  // }
}
```

- **对象形状**：请求 `{ name, method, url, headers, body }`；响应
  `{ status, reason, url, headers, body, elapsedMs }`（`elapsedMs` 只读）；
  `headers` 为普通对象（重复名以 `, ` 连接，`set-cookie` 以换行连接、转回时按对拆开）；
  `body` 为字符串——钩子未改动时保留原始字节，改写非 UTF-8 响应会按文本重编码（已知限制）
- **改写语义**：原地修改入参，或返回普通对象（仅 `name/method/url/headers/body`
  参与替换，其余字段保留）；返回其他值则使用修改后的入参；字段类型非法
  （如 `method: 42`）阻断报错，不静默强转
- **导入（Deno 风格）**：`./helper.ts` / `../lib/x.js`（本地，自动剥离类型——
  只去掉类型、**不做类型检查**，`enum`/命名空间等不可擦除语法会明确报错）、
  `https://…`（在线 JS，磁盘缓存）、`npm:包名`（经 esm.sh CDN 解析，需为纯 ESM 包）；
  裸包名不支持（明确报错并提示三种写法）；钩子内可用全局
  `await fetch(url, { method, headers, body })`（超时/代理/TLS 跟随本次运行设置）
- **脚本执行指定请求**：钩子内可用全局 `await runRequest(file, nameOrIndex?)`
  执行**另一个 `.http` 文件中的指定请求**并拿到响应（形状与 `onResponse` 入参一致：
  `{ status, reason, url, headers, body, elapsedMs }`）。`file` 为绝对路径或相对当前
  `.http` 所在目录的路径；第二参数为 `### 名称` 或 0 基索引（省略取文件第一个请求）。
  目标文件**从磁盘读取**（编辑器里未保存的改动不可见）；目标文件的拦截器、`>>` 保存与
  `>` 提取**均不执行**（天然无递归、无副作用），`{{变量}}` 用当前运行的上下文解析
  （`run_all` 中前序请求提取的值可见）；超时/代理/TLS 同样跟随本次运行设置。嵌套请求同样会套用目标文件所在目录链上的请求头规则。
- **重发任意请求**：钩子内可用全局 `await resendRequest(request)` 直接发送脚本构造的
  请求对象（`{ method, url, headers?, body?, name? }`，`method`/`url` 必填）并拿到响应
  （形状与 `onResponse` 入参一致）。不做 `{{变量}}` 替换（钩子入参已替换完毕）；不经过
  任何拦截器、无 `>>` 保存与 `>` 提取；重试响应**不会**再次进入 `onResponse`（循环上限
  由脚本自理）。典型用法：`onResponse` 检测 401/未登录 → `runRequest` 登录 → 回填
  `Authorization` → `return await resendRequest(request)`，`>>` 保存与 `>` 提取拿到的都是
  重试后的响应。注意：整体替换后 `elapsedMs` 仍为原响应值；不携带 `@no-redirect` 等指令
  （始终按全局重定向设置）；非 UTF-8 响应体按文本重编码（同钩子改写限制）
- **缓存**：在线模块与 TS 转译结果落磁盘缓存（`app_cache_dir/httpc-script-cache`），
  **每天首次运行自动清一次**；设置页「清除缓存」按钮随时手动清
- **错误语义**：脚本异常或超时（钩子 5s / 加载 10s）**阻断本次请求**——GUI 右下角
  错误横幅与通知面板、CLI stderr 显示 `interceptor <文件> failed:` + 错误消息 + JS 堆栈
  （`.ts` 报原始行号），绝不静默忽略。失败前已缓冲的控制台输出与追踪记录保留在 GUI 的
  脚本控制台中（CLI 会在错误前先打印它们）。钩子正常返回但字段类型不对属于 Rust 侧校验错误
  （没有 JS 堆栈）：消息会指出字段与实际 JSON 类型，如
  ``onResponse: `body` must be a string (got object)``；`body` 非字符串时还会提示用
  `JSON.stringify` 写回解析后的值
- **结构化诊断**：脚本失败时报告所处阶段、栈顶拦截器帧的 `文件:行:列` 与完整解析后的
  堆栈——GUI 脚本控制台将各帧渲染为可点击链接，直接跳转源码（`.ts` 原始行号）；
  CLI 打印 `文件:行:列` 并尽量附带源码片段与列位脱字符。`console.*` 行在引擎能归属到
  帧时也会带上自己的调用位置（`line`/`column`）
- **执行时间线**：设置 → 通用 → **脚本调试追踪**（CLI `--script-debug`）为每个
  `load`/`order`/`onRequest`/`onResponse` 记录一行——状态、耗时与请求/响应快照
  （方法/URL/状态码、头部数量、正文大小；绝不含正文内容）——在 GUI 脚本控制台中
  按时间线渲染，CLI 则打印 `trace:` 行。默认关闭，普通运行保持精简
- **独立试跑**：拦截器标签页提供「运行脚本」按钮（点击行号槽也可触发），不发送被测
  请求即可执行脚本——存在同目录已打开的 `.http` 时用其选中请求（先保存；否则用合成的
  `GET https://example.com/`）执行 `order()` + `onRequest()`，可选地再以合成的
  `200 {}` 响应执行 `onResponse()`。脚本内的 `fetch` / `runRequest` / `resendRequest`
  保持联网——它们是脚本的显式行为，受运行超时约束。日志、时间线与错误都会进入
  **脚本控制台**工具窗格（右下，默认隐藏，首次使用时出现）
- **脚本控制台**：拦截器 `console.*` 输出统一进入脚本控制台工具窗格，**按请求分组**
  （节头为请求名——未命名则 `METHOD url`——加状态色读出卡，节内是该请求的日志，
  开启脚本调试追踪时还有执行时间线）。成功运行不自动打开窗口：保持用户的开启/关闭
  状态，窗口隐藏时停靠条图标显示未读圆点，打开后清除；失败运行与独立试跑仍会自动
  弹出。日志条目按内容类型渲染（JSON/NDJSON 格式化高亮、XML/HTML 高亮、表单编码
  拆键值、base64 data URI 图片预览），每条可切「格式化/原文」并复制原始输出
- **安全提示**：拦截器是**受信任的本地代码**——可发起网络请求（`fetch`、在线导入），
  只挂载并运行你信任的目录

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
- `.headers.yml` / `.headers.yaml` / `.headers.json` / `.headers.toml` — 目录请求头规则（见下文「目录头文件」）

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

## 目录头文件 `.headers.yml|yaml|json|toml`

与目录拦截器类似，但纯声明式：一个文件为路径下的所有 `.http` 统一添加请求头。四种格式共用同一结构，放在 `.http` 文件所在目录或其**任一祖先目录**（向上查找至文件系统根目录，近者优先）。同一目录只使用一个 `.headers.*` 文件，按此顺序判定：`.headers.yml`、`.headers.yaml`、`.headers.json`、`.headers.toml`。

```yaml
# `.headers.yml` — 本目录及其子目录下所有请求都带上这些头
headers:
  X-Client: httpc

# 条件规则（两个筛选都可省略，省略即不限制）：
rules:
  - method: [POST, PUT, PATCH]          # 字符串或数组，不区分大小写
    url: '^https://api\.example\.com/'  # 正则，对最终 URL 做非锚定搜索
    headers:
      Authorization: 'Bearer {{token}}'
```

同一份内容对应的 JSON 与 TOML 写法：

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

**优先级**（同一请求头名）：远目录 < 近目录 < 文件内靠前的规则 < 靠后的规则 < `.http` 请求自身。若近目录的文件存在但其中没有命中的规则，不会阻断向上查找——该文件命中的头与祖先目录的头仍会合并。

**冲突**：`.http` 请求自身声明的请求头优先，`.headers.*` 只补充缺失的。规则上写 `override: true` 时改为替换请求中的同名头（仅在该规则真正获胜时生效）。

**值**支持 `{{变量}}`（环境文件、会话值，以及 `{{$uuid}}` 等动态变量），按每个请求实时解析——同一文件内前一个请求提取出的变量，后一个请求注入的头可以直接引用。

文件在每次运行时从磁盘读取：请先保存 `.headers.*` 再运行。桌面端可在工作区树的 **＋ 新建文件** 对话框中创建（请求头规则文件名固定为 `.headers.<ext>`，只选择格式）。该对话框会拦截同目录的重复创建——若已存在，直接给出提示，避免写出一个被静默忽略的第二个文件。

以 `{{` 开头的值必须加引号。请勿把真实令牌写进文件，改为引用 private 环境文件里的 `{{token}}`。

## CLI

```text
httpc list <file>
httpc run <file> [--name <请求名>] [--index <n>] [--all] [-e <env>]
                [--var KEY=VALUE]... [--timeout <秒>]
                [--insecure] [--no-follow] [-v] [--no-interceptor]
```

- `--all`：按文件顺序执行全部请求（与 `--name`/`--index` 互斥）
- `--insecure`：接受自签名证书（内网环境）
- `--no-follow`：全局不跟随重定向（单请求级用 `# @no-redirect`）
- `-v`：输出响应头
- `--no-interceptor`：跳过目录拦截器（默认启用同目录 `*.interceptor.js|ts`）

## 计划延后

- multipart/form-data 的 boundary 自动组装（当前按原文发送）
- `$random.locale.*` 地域化变体、beer/shakespeare/superhero 等其余 faker 类
- `> {% … %}` 行内脚本本身仍不支持（有意保持：脚本统一走「目录拦截器」——
  QuickJS 引擎已随该功能落地，行内写法会继续明确报错）
- 设置页：主题深浅切换（当前皮肤均为深色）、完整命令级改键系统；代理对 PAC 脚本 /
  GNOME·macOS 桌面代理设置的解析（当前：Windows 注册表 + 环境变量）；
  机架皮肤的更重拟物细节（螺丝/拨杆等，当前为 token 级质感近似）
- CLI 读取同一份 `settings.toml`（当前 CLI 仍用 `--insecure`/`--timeout` 与环境变量）
- Monaco 自带 UI（右键菜单、查找框等）与拦截器 API hover 文档尚未本地化：Monaco NLS 必须在编辑器模块加载前注入，切换语言需重启/重载编辑器
- 新建拦截器模板的注释暂不随 UI 语言切换
- 繁体中文（zh-TW/zh-Hant）暂无资源，按英文兜底；后续可作为独立语言从英文标准翻译
