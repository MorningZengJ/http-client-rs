import { api } from "../../api";
import {
  HEADERS_EXTENSIONS,
  headersExtensionOf,
  headersFileName,
  headersTemplate,
  normalizeHeadersFileName,
} from "../../editor/fileLanguage";
import i18n from "../../i18n";
import { samePath } from "../../path";
import type { NewFileKind } from "../types";

export function joinPath(dir: string, name: string): string {
  const sep = dir.includes("\\") ? "\\" : "/";
  return dir.endsWith("/") || dir.endsWith("\\") ? dir + name : dir + sep + name;
}

/** Append the canonical extension for a kind; interceptors normalize
 *  `auth` → `auth.interceptor.js`, `auth.ts` → `auth.interceptor.ts`,
 *  and pass `auth.interceptor.ts` through untouched. */
export function normalizeNewFileName(kind: NewFileKind, name: string): string {
  if (kind === "http") {
    return /\.(http|rest)$/i.test(name) ? name : `${name}.http`;
  }
  if (kind === "env") {
    return /\.json$/i.test(name) ? name : `${name}.json`;
  }
  if (kind === "headers") {
    // The base name is fixed; only the format extension is free.
    return normalizeHeadersFileName(name);
  }
  if (/\.interceptor\.(js|ts)$/i.test(name)) return name;
  const scripted = name.match(/^(.*)\.(js|ts)$/i);
  if (scripted) {
    return `${scripted[1]}.interceptor.${scripted[2].toLowerCase()}`;
  }
  return `${name}.interceptor.js`;
}

/**
 * Validate a New File name and resolve its absolute path. `a/b/name`
 * creates intermediate directories; empty segments, `.` and `..` are
 * rejected so the name cannot escape `dir`.
 */
export function resolveNewFilePath(
  kind: NewFileKind,
  dir: string,
  fileName: string,
): { path: string } | { error: string } {
  const raw = fileName.trim();
  if (!raw) return { error: i18n.t("store.fileNameRequired") };
  const segments = raw.split(/[\\/]/).map((segment) => segment.trim());
  if (segments.some((segment) => segment === "" || segment === "." || segment === "..")) {
    return { error: i18n.t("store.fileNameInvalid") };
  }
  const lastRaw = segments.pop();
  if (lastRaw === undefined) {
    return { error: i18n.t("store.fileNameInvalid") };
  }
  const last = normalizeNewFileName(kind, lastRaw);
  const nestedDir = segments.reduce((acc, segment) => joinPath(acc, segment), dir);
  return { path: joinPath(nestedDir, last) };
}

const HTTP_TEMPLATE = "### New request\nGET https://example.com\n\n";
const ENV_TEMPLATE = '{\n  "dev": {\n    "host": "https://example.com"\n  }\n}\n';

/** Starter content for a new file of `kind` at `path`. */
export function templateForNewFile(kind: NewFileKind, path: string): string {
  switch (kind) {
    case "http":
      return HTTP_TEMPLATE;
    case "env":
      return ENV_TEMPLATE;
    case "headers":
      // Unknown extensions never reach here: the name is normalized first.
      return headersTemplate(headersExtensionOf(path) ?? "yml");
    default:
      // The extension is already normalized: *.interceptor.js|ts.
      return /\.ts$/i.test(path) ? INTERCEPTOR_TEMPLATE_TS : INTERCEPTOR_TEMPLATE_JS;
  }
}

/**
 * The `.headers.*` file already present in `dir`, if any — checked on
 * disk (the tree may be stale or the folder not mounted). `exceptPath`
 * is the file about to be created; an existing file there is left to
 * `createFile` to report as a normal "already exists" collision.
 */
export async function findExistingHeadersFile(
  dir: string,
  exceptPath: string,
): Promise<string | null> {
  for (const ext of HEADERS_EXTENSIONS) {
    const candidate = joinPath(dir, headersFileName(ext));
    if (samePath(candidate, exceptPath)) continue;
    try {
      // `readFile` resolves null when the file does not exist.
      if ((await api.readFile(candidate)) !== null) return candidate;
    } catch {
      // Unreadable (not missing): treat as present so we never add a
      // second file next to one we cannot inspect.
      return candidate;
    }
  }
  return null;
}
/**
 * Interceptor stub: working pass-through hooks plus commented examples
 * for every supported import style (Deno-style locals, https, npm:).
 *
 * Split by extension because the editor's Monaco TS service reads
 * types differently per language: the JS variant types hook params
 * via JSDoc (`@param {HttpRequest}`), the TS variant annotates them
 * (`request: HttpRequest`) — both resolve against the global API
 * declarations from `editor/interceptorTypes.ts`. Keep the shared
 * header in sync between the two.
 */
const INTERCEPTOR_TEMPLATE_COMMON = `// 目录拦截器：本文件对同目录下所有 .http 生效（仅同目录，不向上查找）。
// 执行顺序由 order() 返回值升序决定（缺省 0，平局按文件名）。
// 任一钩子抛异常或超时（5s）会阻断本次请求，并显示文件名；JS 异常附堆栈，
// 字段类型校验错误（如 body 被改成对象）则显示字段与实际 JSON 类型。
//
// 导入（Deno 风格，按需取消注释）：
// import { helper } from "./helper.ts";                 // 本地 TS/JS（自动剥离类型）
// import { fmt } from "../lib/format.js";               // 上级目录的本地 JS
// import * as remote from "https://example.com/mod.js"; // 在线 JS（磁盘缓存，每天自动清一次）
// import { z } from "npm:zod";                          // 经 esm.sh CDN 解析；裸包名不支持
// 钩子内可用全局异步 fetch(url, { method, headers, body })。
// 钩子内还可 await runRequest("auth.http", "login") 执行另一 .http 中的指定请求，
// 返回 { status, reason, url, headers, body, elapsedMs }；目标文件的拦截器、>> 保存与 > 提取均不执行。
// 钩子内还可 await resendRequest({ method, url, headers, body }) 直接发送脚本构造的请求
// 并拿到响应——典型用途：onResponse 检测未登录 → 登录后重发本请求（见下方示例）。
// 编辑器提供代码提示：悬停 runRequest / resendRequest / fetch / console / 钩子参数可查看文档与类型。
`;

const INTERCEPTOR_TEMPLATE_JS = `${INTERCEPTOR_TEMPLATE_COMMON}
/** 执行顺序：数值越小越先执行；缺省 0；可 async。 */
// export function order() { return 10; }

/**
 * 发送前拦截：原地修改 request，或返回替换对象（name/method/url/headers/body）；可 async。
 * @param {HttpRequest} request - 即将发送的请求
 */
export function onRequest(request) {
  // request.headers.Authorization = "Bearer <token>";
  // if (!request.url.startsWith("https://")) throw new Error("仅允许 https");
  return request;
}

/**
 * 收到响应后执行（先于 >> 保存与 > 提取）；可 async。
 * @param {HttpResponse} response - 收到的响应（elapsedMs 只读）
 * @param {HttpRequest} request - 对应的请求
 */
export function onResponse(response, request) {
  // if (response.status === 401) throw new Error("未授权：" + request.url);
  // response.headers["X-Debug"] = request.url;
  // 未登录自动重试（把钩子改为 async）：登录拿 token → 重发本请求 → 用重试响应替换本次响应。
  // 重试响应不会再次进入 onResponse；>> 保存与 > 提取拿到的都是重试后的响应。
  // if (response.status === 401 && response.body.includes("未登录") && !request.headers.Authorization) {
  //   const login = await runRequest("auth.http", "login");
  //   request.headers.Authorization = "Bearer " + JSON.parse(login.body).token;
  //   return await resendRequest(request);
  // }
}
`;

const INTERCEPTOR_TEMPLATE_TS = `${INTERCEPTOR_TEMPLATE_COMMON}
/** 执行顺序：数值越小越先执行；缺省 0；可 async。 */
// export function order(): number { return 10; }

/** 发送前拦截：原地修改 request，或返回替换对象（name/method/url/headers/body）；可 async。 */
export function onRequest(request: HttpRequest) {
  // request.headers.Authorization = "Bearer <token>";
  // if (!request.url.startsWith("https://")) throw new Error("仅允许 https");
  return request;
}

/** 收到响应后执行（先于 >> 保存与 > 提取）；可 async。 */
export function onResponse(response: HttpResponse, request: HttpRequest) {
  // if (response.status === 401) throw new Error("未授权：" + request.url);
  // response.headers["X-Debug"] = request.url;
  // 未登录自动重试（把钩子改为 async）：登录拿 token → 重发本请求 → 用重试响应替换本次响应。
  // 重试响应不会再次进入 onResponse；>> 保存与 > 提取拿到的都是重试后的响应。
  // if (response.status === 401 && response.body.includes("未登录") && !request.headers.Authorization) {
  //   const login = await runRequest("auth.http", "login");
  //   request.headers.Authorization = "Bearer " + JSON.parse(login.body).token;
  //   return await resendRequest(request);
  // }
}
`;
