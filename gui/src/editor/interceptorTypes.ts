import * as monaco from "monaco-editor";

/**
 * Monaco TypeScript/JavaScript service setup for interceptor scripts.
 *
 * Injects the httpc script API (globals `runRequest`, `fetch`, the
 * `HttpRequest` / `HttpResponse` shapes, Deno-style import wildcards)
 * as an extra `.d.ts`, so interceptor tabs get completions, hover
 * docs, signature help, and type diagnostics straight from Monaco's
 * official TS service — no custom completion provider needed.
 *
 * Registered once from `setup.ts` before any interceptor tab opens.
 */
const INTERCEPTOR_API_DTS = `/** httpc 目录拦截器脚本 API（编辑器提示用声明）。 */

/** onRequest 的入参：即将发出的请求。 */
interface HttpRequest {
  /** \`### 名称\`，未命名时为 null。 */
  name: string | null;
  /** HTTP 方法（GET/POST/…）。 */
  method: string;
  /** 请求 URL（{{变量}} 已替换）。 */
  url: string;
  /** 请求头（普通对象；重复名已合并）。 */
  headers: Record<string, string>;
  /** 请求体；无请求体时为 null。 */
  body: string | null;
}

/** onResponse 的入参与 runRequest / resendRequest 的返回值。 */
interface HttpResponse {
  /** 状态码，如 200。 */
  status: number;
  /** 状态短语，如 OK；服务端未发送时为空串。 */
  reason: string;
  /** 重定向后的最终 URL。 */
  url: string;
  /** 响应头（普通对象；重复名以 ", " 连接，set-cookie 以换行连接）。 */
  headers: Record<string, string>;
  /** 响应体文本（UTF-8 lossy）。 */
  body: string;
  /** 耗时（毫秒，只读信息）。 */
  elapsedMs: number;
}

/** 全局 fetch 的返回值（与 HttpResponse 形状不同）。 */
interface FetchResponse {
  status: number;
  statusText: string;
  /** 2xx 时为 true。 */
  ok: boolean;
  url: string;
  headers: Record<string, string>;
  text(): Promise<string>;
  json(): Promise<any>;
}

interface FetchInit {
  method?: string;
  headers?: Record<string, string>;
  body?: string;
}

/**
 * 发起一次独立 HTTP 请求（超时/代理/TLS 跟随本次运行设置）。
 * HTTP 错误状态（404/500…）不算失败：resolve 时 ok 为 false。
 */
declare function fetch(url: string, init?: FetchInit): Promise<FetchResponse>;

/**
 * 拦截器引擎提供的 console（非浏览器实现，仅这 5 个级别）：
 * 输出写入本次运行日志（GUI 日志区 / 脚本控制台 / CLI stderr 可见），
 * 字符串原样、Error 转 name: message、对象 JSON 序列化后拼接。
 * 每行尽量附带调用位置（文件:行:列），失败时错误也带结构化堆栈。
 */
interface Console {
  log(...args: any[]): void;
  info(...args: any[]): void;
  warn(...args: any[]): void;
  error(...args: any[]): void;
  debug(...args: any[]): void;
}
declare var console: Console;

/**
 * 执行另一个 .http 文件中的指定请求并拿到其响应。
 *
 * - 目标文件的拦截器、\`>>\` 保存与 \`>\` 提取均不执行（无递归、无副作用）
 * - \`{{变量}}\` 用当前运行的上下文解析（run_all 中前序提取的值可见）
 * - 相对路径按当前 .http 文件所在目录解析；目标文件从磁盘读取
 * - HTTP 状态码不是失败；文件/请求/变量/传输错误会抛异常并阻断本次运行
 *
 * @param file 目标 .http 文件（绝对路径，或相对当前 .http 目录）
 * @param nameOrIndex \`### 名称\`（字符串）或 0 基索引（数字）；省略取第一个请求
 */
declare function runRequest(
  file: string,
  nameOrIndex?: string | number,
): Promise<HttpResponse>;

/**
 * 直接发送脚本构造的请求对象并拿到其响应（形状与 onResponse 入参一致）。
 *
 * - \`method\` / \`url\` 必填；\`name\` / \`headers\` / \`body\` 可选；未知字段忽略
 * - 不做 \`{{变量}}\` 替换（钩子入参已替换完毕）
 * - 不经过任何拦截器、无 \`>>\` 保存与 \`>\` 提取（无递归、无副作用）
 * - 重试响应不会再次进入 onResponse；循环上限由脚本自行控制
 * - 超时/代理/TLS 跟随本次运行设置
 *
 * 典型用途：onResponse 检测 401/未登录 → runRequest 登录 → 回填
 * Authorization → \`return await resendRequest(request)\`。
 */
declare function resendRequest(request: HttpRequest): Promise<HttpResponse>;

/** Deno 风格在线 JS 模块（磁盘缓存，每天自动清一次）。 */
declare module "https://*";
/** Deno 风格 npm 导入（经 esm.sh CDN 解析为纯 ESM 包）。 */
declare module "npm:*";
`;

let registered = false;

export function registerInterceptorScriptTypes(): void {
  if (registered) return;
  registered = true;

  // monaco 0.57: `languages.typescript` is deprecated — the service
  // lives in the top-level `typescript` namespace now.
  const compilerOptions: monaco.typescript.CompilerOptions = {
    // Monaco defaults (setCompilerOptions replaces, not merges).
    allowNonTsExtensions: true,
    target: 99 /* ScriptTarget.Latest */,
    // Scripts run on QuickJS, not a browser: exclude the DOM lib so
    // window/document/setTimeout/fetch (DOM flavour) are never
    // suggested — they don't exist in the engine. `fetch` and
    // `console` live in the DOM lib, but the engine provides its own,
    // so the precise declarations above are the only overloads.
    lib: ["lib.esnext.d.ts"],
    // The template recommends `./helper.ts` imports; requires noEmit.
    allowImportingTsExtensions: true,
    noEmit: true,
    allowJs: true,
  };
  // Semantic diagnostics stay on (real type errors keep their
  // squiggles); "cannot find module" is ignored because the TS worker
  // only knows *open* tabs' models — a relative import whose target
  // isn't open would false-positive (observed as TS2792 under this
  // compiler config, TS2307 in others), and the backend already
  // reports genuinely missing modules at load time.
  const diagnosticsOptions: monaco.typescript.DiagnosticsOptions = {
    diagnosticCodesToIgnore: [2307, 2792],
  };

  for (const defaults of [
    monaco.typescript.typescriptDefaults,
    monaco.typescript.javascriptDefaults,
  ]) {
    defaults.addExtraLib(INTERCEPTOR_API_DTS, "httpc-interceptor.d.ts");
    defaults.setCompilerOptions(compilerOptions);
    defaults.setDiagnosticsOptions(diagnosticsOptions);
  }
}
