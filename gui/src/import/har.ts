import {
  finishImport,
  type ImportedRequest,
  type ImportParseResult,
  type ImportWarning,
  warn,
} from "./model";
import { isApifoxNative } from "./detect";

/* ---- minimal HAR 1.2 shapes (only what the importer reads) ---- */

interface HarHeader {
  name: string;
  value: string;
}

interface HarCookie {
  name: string;
  value: string;
}

interface HarQuery {
  name: string;
  value: string;
}

interface HarPostParam {
  name: string;
  value?: string;
  fileName?: string;
  contentType?: string;
}

interface HarPostData {
  mimeType?: string;
  text?: string;
  params?: HarPostParam[];
  encoding?: string;
}

export interface HarRequest {
  method?: string;
  url?: string;
  headers?: HarHeader[];
  cookies?: HarCookie[];
  queryString?: HarQuery[];
  postData?: HarPostData;
  _webSocketMessages?: unknown[];
}

interface HarEntry {
  request?: HarRequest;
  _webSocketMessages?: unknown[];
}

interface HarDocument {
  log?: {
    creator?: { name?: string };
    entries?: HarEntry[];
  };
}

/** Headers that describe a transport hop and must not be replayed. */
const HOP_HEADERS = new Set([
  "connection",
  "content-length",
  "proxy-connection",
  "transfer-encoding",
]);

function hasHeader(headers: [string, string][], name: string): boolean {
  return headers.some(([key]) => key.toLowerCase() === name.toLowerCase());
}

function ensureContentType(
  headers: [string, string][],
  mimeType: string | undefined,
): void {
  const type = mimeType?.trim();
  if (!type || hasHeader(headers, "content-type")) return;
  headers.push(["Content-Type", type]);
}

function cookieHeader(cookies: HarCookie[] | undefined): string | null {
  if (!cookies?.length) return null;
  return cookies.map((cookie) => `${cookie.name}=${cookie.value}`).join("; ");
}

/** Decoded HAR query values are re-encoded; `{{vars}}` are left intact. */
function encodeQueryPart(value: string): string {
  return /\{\{[^{}]+\}\}/.test(value) ? value : encodeURIComponent(value);
}

function buildUrl(request: HarRequest): string {
  let url = (request.url ?? "").trim();
  const query = request.queryString ?? [];
  // cURL's HAR generator splits the query off the URL; browser HARs keep
  // the full URL and repeat the queryString. Only rebuild when it is absent.
  if (url !== "" && !url.includes("?") && query.length > 0) {
    const qs = query
      .filter((entry) => entry.name !== "")
      .map((entry) => `${encodeQueryPart(entry.name)}=${encodeQueryPart(entry.value)}`)
      .join("&");
    if (qs) {
      const hash = url.indexOf("#");
      url =
        hash >= 0
          ? `${url.slice(0, hash)}?${qs}${url.slice(hash)}`
          : `${url}?${qs}`;
    }
  }
  return url;
}

function prettyJson(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    return text;
  }
}

/** Media type without parameters, lowercased. */
function baseMime(mime: string): string {
  return mime.split(";")[0].trim().toLowerCase();
}

function formatFormParams(params: HarPostParam[]): {
  body: string;
  ampersand: boolean;
} {
  let ampersand = false;
  const body = params
    .map((param) => {
      const key = param.name ?? "";
      const value = param.value ?? "";
      if (key.includes("&") || value.includes("&")) ampersand = true;
      return `${key} = ${value}`;
    })
    .join(" &\n");
  return { body, ampersand };
}

function buildBody(
  request: HarRequest,
  name: string,
  headers: [string, string][],
  warnings: ImportWarning[],
  fromCurl: boolean,
): string | null {
  const post = request.postData;
  if (!post) return null;
  const mime = (post.mimeType ?? "").toLowerCase();

  if (post.encoding === "base64") {
    warn(warnings, "binaryBodySkipped", { request: name });
    return null;
  }

  const multipart =
    mime.includes("multipart/form-data") ||
    post.params?.some((param) => param.fileName || param.contentType) === true;
  if (multipart) {
    warn(warnings, "multipartSkipped", { request: name });
    return null;
  }

  if (post.params?.length) {
    const { body, ampersand } = formatFormParams(post.params);
    if (ampersand) warn(warnings, "formValueAmpersand", { request: name });
    if (!hasHeader(headers, "content-type")) {
      headers.push(["Content-Type", "application/x-www-form-urlencoded"]);
    }
    return body;
  }

  const text = post.text ?? null;
  if (text === null) return null;

  // Browser HARs often carry an already-encoded urlencoded body without
  // `params`. The executor re-encodes form bodies, so decode it into the
  // human-readable layout instead of double-encoding `%xx`.
  if (baseMime(mime) === "application/x-www-form-urlencoded") {
    const params = [...new URLSearchParams(text)].map(([name, value]) => ({
      name,
      value,
    }));
    if (params.length > 0) {
      const { body, ampersand } = formatFormParams(params);
      if (ampersand) warn(warnings, "formValueAmpersand", { request: name });
      ensureContentType(headers, "application/x-www-form-urlencoded");
      return body;
    }
  }

  if (
    baseMime(mime).startsWith("image/") ||
    baseMime(mime).startsWith("audio/") ||
    baseMime(mime).startsWith("video/") ||
    baseMime(mime) === "application/octet-stream" ||
    baseMime(mime) === "application/pdf" ||
    baseMime(mime) === "application/zip"
  ) {
    warn(warnings, "binaryBodySkipped", { request: name });
    return null;
  }

  if (fromCurl && text.startsWith("@")) {
    // curl's `--data @file` / `--data-binary @file`; the file content is
    // not in the converted HAR, so importing the marker would be wrong.
    warn(warnings, "fileBodySkipped", { request: name });
    return null;
  }

  ensureContentType(headers, post.mimeType);
  const trimmed = text.trim();
  const looksJson =
    mime.includes("json") || trimmed.startsWith("{") || trimmed.startsWith("[");
  const body = looksJson ? prettyJson(text) : text;
  return body.replace(/\r\n|\r/g, "\n").replace(/\n+$/, "");
}

function requestName(method: string, url: string): string {
  try {
    const parsed = new URL(url);
    const path = `${parsed.pathname}${parsed.search}`;
    return `${method} ${path === "/" ? parsed.host : path}`;
  } catch {
    return `${method} ${url}`;
  }
}

/**
 * Map one HAR request to the format-neutral model. Shared by HAR-file
 * import and cURL (curlconverter emits HAR as its intermediate format).
 * Returns `null` for entries with no URL.
 */
export function harRequestToImported(
  request: HarRequest,
  warnings: ImportWarning[],
  options: { fromCurl?: boolean } = {},
): ImportedRequest | null {
  const method = (request.method ?? "GET").trim().toUpperCase() || "GET";
  const url = buildUrl(request);
  if (!url) return null;

  const headers: [string, string][] = [];
  for (const header of request.headers ?? []) {
    const name = (header.name ?? "").trim();
    if (name === "" || name.startsWith(":")) continue;
    if (HOP_HEADERS.has(name.toLowerCase())) continue;
    headers.push([name, header.value ?? ""]);
  }
  if (!hasHeader(headers, "cookie")) {
    const cookies = cookieHeader(request.cookies);
    if (cookies) headers.push(["Cookie", cookies]);
  }

  const name = requestName(method, url);
  const body = buildBody(request, name, headers, warnings, Boolean(options.fromCurl));
  return { name, method, url, headers, body };
}

/** Map every usable HAR entry; `null` means the document shape is invalid. */
export function harEntriesToRequests(
  doc: unknown,
  warnings: ImportWarning[],
  options: { fromCurl?: boolean } = {},
): ImportedRequest[] | null {
  const entries = (doc as HarDocument | null)?.log?.entries;
  if (!Array.isArray(entries)) return null;
  const requests: ImportedRequest[] = [];
  for (const entry of entries) {
    if (!entry || entry._webSocketMessages || entry.request?._webSocketMessages) {
      continue;
    }
    if (!entry.request) continue;
    const mapped = harRequestToImported(entry.request, warnings, options);
    if (mapped) requests.push(mapped);
  }
  return requests;
}

/** Import a HAR 1.2 document (browser DevTools, Charles, Insomnia export…). */
export function parseHar(text: string, fileName?: string): ImportParseResult {
  const source = text.replace(/^\uFEFF/, "");
  if (source.trim() === "") {
    return { ok: false, error: { code: "emptyInput" } };
  }
  let doc: HarDocument;
  try {
    doc = JSON.parse(source) as HarDocument;
  } catch (error) {
    return {
      ok: false,
      error: { code: "invalidJson", detail: String(error) },
    };
  }
  if (isApifoxNative(doc, fileName)) {
    return { ok: false, error: { code: "apifoxNative" } };
  }

  const warnings: ImportWarning[] = [];
  const requests = harEntriesToRequests(doc, warnings);
  if (requests === null) {
    return { ok: false, error: { code: "invalidDocument" } };
  }

  return finishImport({
    source: "har",
    title: doc.log?.creator?.name || "har-import",
    requests,
    warnings,
  });
}
