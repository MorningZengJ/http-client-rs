import { detectFormat, isApifoxNative } from "./detect";
import {
  finishImport,
  type ImportedRequest,
  type ImportedVariable,
  type ImportParseResult,
  type ImportWarning,
  warn,
} from "./model";

/* ---- minimal Postman Collection v2.0/v2.1 shapes ---- */

interface PostmanVariable {
  key?: string;
  value?: unknown;
  type?: string;
}

interface PostmanHeader {
  key?: string;
  value?: unknown;
  disabled?: boolean;
}

interface PostmanQuery {
  key?: string;
  value?: unknown;
  disabled?: boolean;
}

interface PostmanUrl {
  raw?: string;
  protocol?: string;
  host?: string[] | string;
  port?: string;
  path?: string[] | string;
  query?: PostmanQuery[];
  variable?: PostmanVariable[];
}

interface PostmanFormParam {
  key?: string;
  value?: unknown;
  disabled?: boolean;
  type?: string;
  src?: unknown;
}

interface PostmanBody {
  mode?: string;
  raw?: string;
  urlencoded?: PostmanFormParam[];
  formdata?: PostmanFormParam[];
  graphql?: { query?: string; variables?: string };
  file?: { src?: string };
  options?: { raw?: { language?: string } };
}

interface PostmanAuthParam {
  key?: string;
  value?: unknown;
  in?: string;
}

interface PostmanAuth {
  type?: string;
  bearer?: PostmanAuthParam[];
  basic?: PostmanAuthParam[];
  apikey?: PostmanAuthParam[];
  oauth2?: PostmanAuthParam[];
}

interface PostmanRequest {
  method?: string;
  header?: PostmanHeader[] | string;
  url?: string | PostmanUrl;
  body?: PostmanBody;
  auth?: PostmanAuth;
  event?: unknown[];
}

interface PostmanItem {
  name?: string;
  item?: PostmanItem[];
  request?: PostmanRequest | string;
  auth?: PostmanAuth;
  variable?: PostmanVariable[];
  event?: unknown[];
}

interface PostmanCollection {
  info?: { name?: string; schema?: string };
  item?: PostmanItem[];
  auth?: PostmanAuth;
  variable?: PostmanVariable[];
  variables?: PostmanVariable[];
  event?: unknown[];
}

/* ---- helpers ---- */

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function scalar(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") {
    return String(value);
  }
  return "";
}

function hasHeader(headers: [string, string][], name: string): boolean {
  return headers.some(([key]) => key.toLowerCase() === name.toLowerCase());
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function prettyJson(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    return text;
  }
}

function base64Utf8(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

/** Encode a query part while keeping `{{variables}}` readable. */
function encodeQueryPart(value: string): string {
  return /\{\{[^{}]+\}\}/.test(value) ? value : encodeURIComponent(value);
}

function readVariables(
  list: PostmanVariable[] | undefined,
): Map<string, ImportedVariable> {
  const map = new Map<string, ImportedVariable>();
  for (const variable of list ?? []) {
    const name = scalar(variable.key).trim();
    const value = scalar(variable.value);
    if (!name) continue;
    map.set(name, { name, value, secret: variable.type === "secret" });
  }
  return map;
}

function mergeVariables(
  base: Map<string, ImportedVariable>,
  extra: Map<string, ImportedVariable>,
): Map<string, ImportedVariable> {
  const merged = new Map(base);
  for (const [name, variable] of extra) merged.set(name, variable);
  return merged;
}

/* ---- URL ---- */

function buildUrl(
  rawUrl: string | PostmanUrl | undefined,
  variables: Map<string, ImportedVariable>,
): string {
  if (typeof rawUrl === "string") return rawUrl.trim();
  if (!rawUrl) return "";

  for (const [name, variable] of readVariables(rawUrl.variable)) {
    variables.set(name, variable);
  }

  let url = scalar(rawUrl.raw).trim();
  if (!url) {
    const protocol = scalar(rawUrl.protocol).trim() || "http";
    const host = Array.isArray(rawUrl.host)
      ? rawUrl.host.join(".")
      : scalar(rawUrl.host);
    const hostHasVariable = /\{\{[^{}]+\}\}/.test(host);
    const port = scalar(rawUrl.port).trim();
    const path = Array.isArray(rawUrl.path)
      ? `/${rawUrl.path.join("/")}`
      : scalar(rawUrl.path).replace(/^\/?/, "/");
    const query = (rawUrl.query ?? [])
      .filter((entry) => !entry.disabled && scalar(entry.key) !== "")
      .map(
        (entry) =>
          `${encodeQueryPart(scalar(entry.key))}=${encodeQueryPart(scalar(entry.value))}`,
      )
      .join("&");
    const base = hostHasVariable
      ? host
      : `${protocol}://${host}${port ? `:${port}` : ""}`;
    url = `${base}${path === "/" ? "" : path}`;
    if (query) url += `?${query}`;
  }

  // Postman path variables (`:id`) become .http `{{id}}` references.
  for (const name of readVariables(rawUrl.variable).keys()) {
    const pattern = new RegExp(`:${escapeRegExp(name)}(?=[/?#]|$)`, "g");
    url = url.replace(pattern, `{{${name}}}`);
  }

  return url;
}

/* ---- headers / body / auth ---- */

function readHeaders(
  header: PostmanHeader[] | string | undefined,
): [string, string][] {
  if (typeof header === "string") {
    return header
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line !== "" && line.includes(":"))
      .map((line) => {
        const colon = line.indexOf(":");
        return [line.slice(0, colon).trim(), line.slice(colon + 1).trim()];
      });
  }
  const out: [string, string][] = [];
  for (const entry of header ?? []) {
    if (entry.disabled) continue;
    const name = scalar(entry.key).trim();
    if (!name) continue;
    out.push([name, scalar(entry.value)]);
  }
  return out;
}

function languageContentType(language: string | undefined): string | null {
  switch ((language ?? "").toLowerCase()) {
    case "json":
      return "application/json";
    case "xml":
      return "application/xml";
    case "html":
      return "text/html";
    case "text":
      return "text/plain";
    case "javascript":
      return "application/javascript";
    default:
      return null;
  }
}

function convertBody(
  body: PostmanBody | undefined,
  headers: [string, string][],
  requestName: string,
  warnings: ImportWarning[],
): string | null {
  if (!body) return null;
  switch (body.mode) {
    case "raw": {
      const language = body.options?.raw?.language;
      if (!hasHeader(headers, "content-type")) {
        const type = languageContentType(language);
        if (type) headers.push(["Content-Type", type]);
      }
      const raw = body.raw ?? "";
      if (raw.trim() === "") return null;
      const looksJson =
        language === "json" ||
        raw.trimStart().startsWith("{") ||
        raw.trimStart().startsWith("[");
      return looksJson ? prettyJson(raw) : raw;
    }
    case "urlencoded": {
      const pairs = (body.urlencoded ?? []).filter(
        (entry) => !entry.disabled && scalar(entry.key) !== "",
      );
      if (pairs.length === 0) return null;
      if (
        pairs.some(
          (entry) =>
            scalar(entry.key).includes("&") || scalar(entry.value).includes("&"),
        )
      ) {
        warn(warnings, "formValueAmpersand", { request: requestName });
      }
      if (!hasHeader(headers, "content-type")) {
        headers.push(["Content-Type", "application/x-www-form-urlencoded"]);
      }
      return pairs
        .map((entry) => `${scalar(entry.key)} = ${scalar(entry.value)}`)
        .join(" &\n");
    }
    case "graphql": {
      const query = body.graphql?.query ?? "";
      if (query.trim() === "") return null;
      let variables: unknown = {};
      const rawVariables = body.graphql?.variables ?? "";
      if (rawVariables.trim() !== "") {
        try {
          variables = JSON.parse(rawVariables);
        } catch {
          variables = {};
        }
      }
      if (!hasHeader(headers, "content-type")) {
        headers.push(["Content-Type", "application/json"]);
      }
      return JSON.stringify({ query, variables }, null, 2);
    }
    case "formdata":
      warn(warnings, "multipartSkipped", { request: requestName });
      return null;
    case "file":
      warn(warnings, "fileBodySkipped", { request: requestName });
      return null;
    case "binary":
      warn(warnings, "binaryBodySkipped", { request: requestName });
      return null;
    default:
      return null;
  }
}

function authParam(
  group: PostmanAuthParam[] | undefined,
  key: string,
): string {
  return scalar(group?.find((entry) => entry.key === key)?.value);
}

function appendQuery(url: string, key: string, value: string): string {
  if (!key) return url;
  const pattern = new RegExp(`([?&])${escapeRegExp(key)}=`);
  if (pattern.test(url)) return url;
  const separator = url.includes("?") ? "&" : "?";
  const hash = url.indexOf("#");
  const query = `${encodeQueryPart(key)}=${encodeQueryPart(value)}`;
  if (hash >= 0) {
    return `${url.slice(0, hash)}${separator}${query}${url.slice(hash)}`;
  }
  return `${url}${separator}${query}`;
}

/** Apply Postman auth; returns the (possibly query-augmented) URL. */
function applyAuth(
  auth: PostmanAuth | undefined,
  url: string,
  headers: [string, string][],
  requestName: string,
  warnings: ImportWarning[],
): string {
  const type = auth?.type;
  if (!type || type === "noauth" || type === "inherit") return url;

  const hasAuthorization = hasHeader(headers, "authorization");

  switch (type) {
    case "basic": {
      const username = authParam(auth.basic, "username");
      const password = authParam(auth.basic, "password");
      if (!hasAuthorization) {
        const hasVariables = /\{\{[^{}]+\}\}/.test(`${username}:${password}`);
        if ((username || password) && !hasVariables) {
          const encoded = base64Utf8(`${username}:${password}`);
          headers.push(["Authorization", `Basic ${encoded}`]);
        } else {
          // Variables cannot be base64-encoded before substitution.
          headers.push(["Authorization", "Basic {{credentials}}"]);
          warn(warnings, "securityPlaceholder", {
            request: requestName,
            name: "credentials",
          });
        }
      }
      return url;
    }
    case "bearer": {
      const token = authParam(auth.bearer, "token");
      if (!hasAuthorization) {
        if (token) {
          headers.push(["Authorization", `Bearer ${token}`]);
        } else {
          headers.push(["Authorization", "Bearer {{token}}"]);
          warn(warnings, "securityPlaceholder", {
            request: requestName,
            name: "token",
          });
        }
      }
      return url;
    }
    case "apikey": {
      const key = authParam(auth.apikey, "key");
      const value = authParam(auth.apikey, "value");
      const location = authParam(auth.apikey, "in") || "header";
      if (!key) {
        warn(warnings, "unsupportedAuth", {
          request: requestName,
          type,
        });
        return url;
      }
      const resolved = value || `{{${key}}}`;
      if (!value) {
        warn(warnings, "securityPlaceholder", {
          request: requestName,
          name: key,
        });
      }
      if (location === "query") {
        return appendQuery(url, key, resolved);
      }
      if (location === "cookie") {
        const existing = headers.find(([name]) => name.toLowerCase() === "cookie");
        if (existing) {
          existing[1] = `${existing[1]}; ${key}=${resolved}`;
        } else {
          headers.push(["Cookie", `${key}=${resolved}`]);
        }
        return url;
      }
      if (!hasHeader(headers, key)) headers.push([key, resolved]);
      return url;
    }
    default:
      warn(warnings, "unsupportedAuth", { request: requestName, type });
      return url;
  }
}

/* ---- traversal ---- */

interface WalkContext {
  prefix: string[];
  auth?: PostmanAuth;
  variables: Map<string, ImportedVariable>;
}

interface ConvertState {
  events: number;
  variables: Map<string, ImportedVariable>;
  warnings: ImportWarning[];
  requests: ImportedRequest[];
}

function childAuth(
  auth: PostmanAuth | undefined,
  inherited: PostmanAuth | undefined,
): PostmanAuth | undefined {
  if (!auth) return inherited;
  if (auth.type === "inherit") return inherited;
  return auth;
}

function convertRequest(
  request: PostmanRequest | string,
  name: string,
  context: WalkContext,
  state: ConvertState,
): void {
  const req: PostmanRequest =
    typeof request === "string" ? { url: request } : request;
  const method = (scalar(req.method).trim() || "GET").toUpperCase();
  const variables = new Map(context.variables);
  const requestName = name || `${method} ${scalar(req.url)}`;

  let url = buildUrl(req.url, variables);
  const headers = readHeaders(req.header);
  const body = convertBody(req.body, headers, requestName, state.warnings);
  const auth = req.auth
    ? req.auth.type === "inherit"
      ? context.auth
      : req.auth
    : context.auth;
  url = applyAuth(auth, url, headers, requestName, state.warnings);

  if (!url.trim()) {
    warn(state.warnings, "emptyUrl", { request: requestName });
    return;
  }

  for (const [key, value] of variables) state.variables.set(key, value);
  state.requests.push({ name: requestName, method, url, headers, body });
}

function walkItems(
  items: PostmanItem[] | undefined,
  context: WalkContext,
  state: ConvertState,
): void {
  for (const item of items ?? []) {
    state.events += Array.isArray(item.event) ? item.event.length : 0;
    const name = scalar(item.name).trim();
    const folderVariables = mergeVariables(
      context.variables,
      readVariables(item.variable),
    );
    const auth = childAuth(item.auth, context.auth);

    if (Array.isArray(item.item)) {
      walkItems(
        item.item,
        {
          prefix: name ? [...context.prefix, name] : context.prefix,
          auth,
          variables: folderVariables,
        },
        state,
      );
      continue;
    }
    if (item.request === undefined) continue;
    const requestName = [...context.prefix, name].filter(Boolean).join(" / ");
    convertRequest(
      item.request,
      requestName,
      { prefix: context.prefix, auth, variables: folderVariables },
      state,
    );
  }
}

/** Import a Postman Collection v2.0/v2.1 JSON file. */
export function parsePostman(
  text: string,
  fileName?: string,
): ImportParseResult {
  const source = text.replace(/^\uFEFF/, "");
  if (source.trim() === "") {
    return { ok: false, error: { code: "emptyInput" } };
  }
  let doc: unknown;
  try {
    doc = JSON.parse(source);
  } catch (error) {
    return {
      ok: false,
      error: { code: "invalidJson", detail: String(error) },
    };
  }

  if (isApifoxNative(doc, fileName)) {
    return { ok: false, error: { code: "apifoxNative" } };
  }
  if (!isRecord(doc) || !Array.isArray(doc.item)) {
    const detected = detectFormat(doc);
    return {
      ok: false,
      error:
        detected && detected !== "postman"
          ? { code: "sourceMismatch", detail: detected }
          : { code: "unrecognizedFormat" },
    };
  }

  const collection = doc as PostmanCollection;
  const state: ConvertState = {
    events: Array.isArray(collection.event) ? collection.event.length : 0,
    variables: new Map(),
    warnings: [],
    requests: [],
  };
  walkItems(
    collection.item,
    {
      prefix: [],
      auth: childAuth(collection.auth, undefined),
      variables: readVariables(collection.variable ?? collection.variables),
    },
    state,
  );

  if (state.events > 0) {
    warn(state.warnings, "scriptsIgnored", { count: state.events });
  }
  const secretCount = [...state.variables.values()].filter(
    (variable) => variable.secret && variable.value !== "",
  ).length;
  if (secretCount > 0) {
    warn(state.warnings, "secretVariables", { count: secretCount });
  }

  return finishImport({
    source: "postman",
    title: collection.info?.name || "postman-import",
    requests: state.requests,
    variables: [...state.variables.values()],
    warnings: state.warnings,
  });
}
