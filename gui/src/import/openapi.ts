import { detectFormat, isApifoxNative } from "./detect";
import {
  finishImport,
  type ImportedRequest,
  type ImportParseResult,
  type ImportWarning,
  warn,
} from "./model";

type Obj = Record<string, unknown>;

const METHODS = [
  "get",
  "put",
  "post",
  "delete",
  "options",
  "head",
  "patch",
  "trace",
] as const;

function isObj(value: unknown): value is Obj {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function objOf(value: unknown): Obj | null {
  return isObj(value) ? value : null;
}

function arrOf(value: unknown): unknown[] {
  return Array.isArray(value) ? value : [];
}

function textOf(value: unknown): string {
  return typeof value === "string" ? value : "";
}

function has(obj: Obj, key: string): boolean {
  return Object.prototype.hasOwnProperty.call(obj, key);
}

function scalar(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") {
    return String(value);
  }
  return JSON.stringify(value);
}

function hasHeader(headers: [string, string][], name: string): boolean {
  return headers.some(([key]) => key.toLowerCase() === name.toLowerCase());
}

function ensureContentType(headers: [string, string][], type: string): void {
  if (!hasHeader(headers, "content-type")) headers.push(["Content-Type", type]);
}

function mediaBase(type: string): string {
  return type.split(";")[0].trim().toLowerCase();
}

function encodeQueryPart(value: string): string {
  return /\{\{[^{}]+\}\}/.test(value) ? value : encodeURIComponent(value);
}

function variableName(name: string): string {
  const cleaned = name.replace(/[^A-Za-z0-9_]+/g, "_").replace(/^_+|_+$/g, "");
  return cleaned || "apiKey";
}

/* ---- local $ref resolution ---- */

class RefResolver {
  constructor(
    private readonly root: Obj,
    private readonly warnings: ImportWarning[],
  ) {}

  resolve(value: unknown, depth = 0): unknown {
    if (!isObj(value) || depth > 40) return value;
    const ref = value.$ref;
    if (typeof ref !== "string") return value;
    if (!ref.startsWith("#/")) {
      warn(this.warnings, "externalRef", { ref });
      return undefined;
    }
    let current: unknown = this.root;
    for (const raw of ref.slice(2).split("/")) {
      const key = raw.replace(/~1/g, "/").replace(/~0/g, "~");
      if (!isObj(current) || !has(current, key)) {
        warn(this.warnings, "externalRef", { ref });
        return undefined;
      }
      current = current[key];
    }
    return this.resolve(current, depth + 1);
  }
}

/* ---- schema examples ---- */

function exampleFromSchema(
  schema: unknown,
  resolver: RefResolver,
  depth = 0,
): unknown {
  const resolved = objOf(resolver.resolve(schema));
  if (!resolved || depth > 20) return undefined;
  if (has(resolved, "example")) return resolved.example;
  if (isObj(resolved.examples)) {
    const first = Object.values(resolved.examples)[0];
    const entry = objOf(first);
    return entry && has(entry, "value") ? entry.value : first;
  }
  if (has(resolved, "default")) return resolved.default;
  if (Array.isArray(resolved.enum) && resolved.enum.length > 0) {
    return resolved.enum[0];
  }

  const allOf = Array.isArray(resolved.allOf) ? resolved.allOf : null;
  if (allOf) {
    const merged: Obj = {};
    let sawObject = false;
    for (const sub of allOf) {
      const example = exampleFromSchema(sub, resolver, depth + 1);
      if (isObj(example)) {
        Object.assign(merged, example);
        sawObject = true;
      }
    }
    const ownProperties = objOf(resolved.properties);
    if (ownProperties) {
      sawObject = true;
      for (const [key, property] of Object.entries(ownProperties)) {
        merged[key] = exampleFromSchema(property, resolver, depth + 1);
      }
    }
    if (sawObject) return merged;
  }

  if (Array.isArray(resolved.oneOf) && resolved.oneOf.length > 0) {
    return exampleFromSchema(resolved.oneOf[0], resolver, depth + 1);
  }
  if (Array.isArray(resolved.anyOf) && resolved.anyOf.length > 0) {
    return exampleFromSchema(resolved.anyOf[0], resolver, depth + 1);
  }

  let type: unknown = resolved.type;
  if (Array.isArray(type)) type = type.find((entry) => entry !== "null") ?? type[0];
  const properties = objOf(resolved.properties);
  if (type === "object" || properties) {
    const out: Obj = {};
    for (const [key, property] of Object.entries(properties ?? {})) {
      out[key] = exampleFromSchema(property, resolver, depth + 1);
    }
    if (Object.keys(out).length === 0 && isObj(resolved.additionalProperties)) {
      out.key = exampleFromSchema(resolved.additionalProperties, resolver, depth + 1);
    }
    return out;
  }
  if (type === "array") {
    const item = exampleFromSchema(resolved.items, resolver, depth + 1);
    return item === undefined ? [] : [item];
  }
  if (type === "integer" || type === "number") return 0;
  if (type === "boolean") return false;
  if (type === "string") {
    switch (textOf(resolved.format)) {
      case "date-time":
        return "1970-01-01T00:00:00Z";
      case "date":
        return "1970-01-01";
      case "uuid":
        return "00000000-0000-0000-0000-000000000000";
      case "email":
        return "user@example.com";
      default:
        return "string";
    }
  }
  return undefined;
}

/* ---- media type selection ---- */

interface MediaChoice {
  type: string;
  media: Obj;
}

function pickMedia(content: Obj): MediaChoice | null {
  const entries = Object.entries(content).filter(([, value]) => isObj(value)) as [
    string,
    Obj,
  ][];
  if (entries.length === 0) return null;
  const predicates: ((type: string) => boolean)[] = [
    (type) => type === "application/json",
    (type) => type.endsWith("+json"),
    (type) => type === "application/x-www-form-urlencoded",
    (type) => type.startsWith("multipart/form-data"),
    (type) => type === "text/plain",
    (type) => type === "application/xml" || type === "text/xml",
    (type) => type.endsWith("+xml"),
  ];
  for (const predicate of predicates) {
    const hit = entries.find(([type]) => predicate(mediaBase(type)));
    if (hit) return { type: hit[0], media: hit[1] };
  }
  const [type, media] = entries[0];
  return { type, media };
}

function mediaExample(media: Obj, resolver: RefResolver): unknown {
  if (has(media, "example")) return media.example;
  const examples = objOf(media.examples);
  if (examples) {
    for (const entry of Object.values(examples)) {
      const wrapped = objOf(entry);
      return wrapped && has(wrapped, "value") ? wrapped.value : entry;
    }
  }
  return exampleFromSchema(media.schema, resolver);
}

function formBodyFromExample(
  example: unknown,
  requestName: string,
  warnings: ImportWarning[],
): string | null {
  if (!isObj(example)) return null;
  const entries = Object.entries(example);
  if (entries.length === 0) return null;
  let ampersand = false;
  const lines = entries.map(([key, value]) => {
    const text = scalar(value);
    if (key.includes("&") || text.includes("&")) ampersand = true;
    return `${key} = ${text}`;
  });
  if (ampersand) warn(warnings, "formValueAmpersand", { request: requestName });
  return lines.join(" &\n");
}

function formBodyFromSchema(
  schema: unknown,
  resolver: RefResolver,
  requestName: string,
  warnings: ImportWarning[],
): string | null {
  const resolved = objOf(resolver.resolve(schema));
  if (!resolved) return null;
  const example = exampleFromSchema(resolved, resolver);
  const fromExample = formBodyFromExample(example, requestName, warnings);
  if (fromExample !== null) return fromExample;
  const properties = objOf(resolved.properties);
  if (!properties) return null;
  return formBodyFromExample(
    Object.fromEntries(
      Object.entries(properties).map(([key, property]) => [
        key,
        exampleFromSchema(property, resolver),
      ]),
    ),
    requestName,
    warnings,
  );
}

/* ---- URL helpers ---- */

function joinUrl(base: string, path: string): string {
  if (!base) return path;
  if (!path) return base;
  return `${base.replace(/\/+$/, "")}/${path.replace(/^\/+/, "")}`;
}

function appendQuery(url: string, key: string, value: string): string {
  const separator = url.includes("?") ? "&" : "?";
  const pair = `${encodeQueryPart(key)}=${encodeQueryPart(value)}`;
  const hash = url.indexOf("#");
  if (hash >= 0) {
    return `${url.slice(0, hash)}${separator}${pair}${url.slice(hash)}`;
  }
  return `${url}${separator}${pair}`;
}

function serverUrl(
  servers: unknown,
  resolver: RefResolver,
  warnings: ImportWarning[],
): string {
  const first = objOf(resolver.resolve(arrOf(servers)[0]));
  const template = textOf(first?.url);
  if (!template) {
    warn(warnings, "missingServer", { baseUrl: "baseUrl" });
    return "{{baseUrl}}";
  }
  const variables = objOf(first?.variables) ?? {};
  const expanded = template.replace(/\{([^}]+)\}/g, (_, rawName: string) => {
    const definition = objOf(resolver.resolve(variables[rawName]));
    const fallback = definition ? definition.default : undefined;
    return fallback === undefined ? `{{${rawName}}}` : scalar(fallback);
  });
  return expanded;
}

function swaggerBase(root: Obj, warnings: ImportWarning[]): string {
  const host = textOf(root.host);
  if (!host) {
    warn(warnings, "missingServer", { baseUrl: "baseUrl" });
    return "{{baseUrl}}";
  }
  const scheme = textOf(arrOf(root.schemes)[0]) || "https";
  return `${scheme}://${host}${textOf(root.basePath)}`;
}

/* ---- parameters ---- */

function collectParameters(
  pathItem: Obj,
  operation: Obj,
  resolver: RefResolver,
): Obj[] {
  const merged = new Map<string, Obj>();
  for (const list of [pathItem.parameters, operation.parameters]) {
    for (const raw of arrOf(list)) {
      const parameter = objOf(resolver.resolve(raw));
      if (!parameter) continue;
      const key = `${textOf(parameter.in)}:${textOf(parameter.name)}`;
      merged.set(key, parameter);
    }
  }
  return [...merged.values()];
}

function parameterValue(parameter: Obj, resolver: RefResolver): unknown {
  if (has(parameter, "example")) return parameter.example;
  if (has(parameter, "default")) return parameter.default;
  if (Array.isArray(parameter.enum) && parameter.enum.length > 0) {
    return parameter.enum[0];
  }
  const schema = objOf(resolver.resolve(parameter.schema));
  if (!schema) return undefined;
  if (has(schema, "example")) return schema.example;
  if (has(schema, "default")) return schema.default;
  if (Array.isArray(schema.enum) && schema.enum.length > 0) {
    return schema.enum[0];
  }
  return undefined;
}

function appendParameter(
  url: string,
  name: string,
  value: unknown,
  parameter: Obj,
  requestName: string,
  warnings: ImportWarning[],
  swagger: boolean,
): string {
  const style = textOf(parameter.style) || "form";
  const collectionFormat = textOf(parameter.collectionFormat);
  // Swagger 2 arrays default to csv when collectionFormat is omitted.
  const effectiveFormat = collectionFormat || (swagger ? "csv" : "");
  const explode = parameter.explode !== false;
  let next = url;
  const add = (key: string, item: unknown) => {
    next = appendQuery(next, key, scalar(item));
  };

  if (Array.isArray(value)) {
    if (effectiveFormat) {
      if (effectiveFormat === "multi") {
        for (const item of value) add(name, item);
      } else if (["csv", "ssv", "tsv", "pipes"].includes(effectiveFormat)) {
        const separator =
          effectiveFormat === "ssv"
            ? " "
            : effectiveFormat === "tsv"
              ? "\t"
              : effectiveFormat === "pipes"
                ? "|"
                : ",";
        add(name, value.map(scalar).join(separator));
      } else {
        warn(warnings, "parameterStyle", {
          request: requestName,
          style: effectiveFormat,
        });
        add(name, value.map(scalar).join(","));
      }
    } else if (style === "form" && explode) {
      for (const item of value) add(name, item);
    } else if (style === "spaceDelimited") {
      add(name, value.map(scalar).join(" "));
    } else if (style === "pipeDelimited") {
      add(name, value.map(scalar).join("|"));
    } else if (style === "form") {
      add(name, value.map(scalar).join(","));
    } else {
      warn(warnings, "parameterStyle", { request: requestName, style });
      add(name, value.map(scalar).join(","));
    }
    return next;
  }

  if (isObj(value)) {
    const entries = Object.entries(value);
    if (style === "deepObject") {
      for (const [key, item] of entries) add(`${name}[${key}]`, item);
    } else if (style === "form" && explode) {
      for (const [key, item] of entries) add(key, item);
    } else if (style === "form") {
      add(name, entries.map(([key, item]) => `${key},${scalar(item)}`).join(","));
    } else {
      warn(warnings, "parameterStyle", { request: requestName, style });
      add(name, entries.map(([key, item]) => `${key}=${scalar(item)}`).join(","));
    }
    return next;
  }

  add(name, value);
  return next;
}

function applyParameters(
  parameters: Obj[],
  url: string,
  headers: [string, string][],
  resolver: RefResolver,
  requestName: string,
  warnings: ImportWarning[],
  swagger: boolean,
): string {
  let nextUrl = url;
  const cookies: string[] = [];
  for (const parameter of parameters) {
    const where = textOf(parameter.in);
    const name = textOf(parameter.name);
    if (!name || where === "body" || where === "formData") continue;
    const required = parameter.required === true;
    const value = parameterValue(parameter, resolver);

    if (where === "path") {
      const resolved = value === undefined ? `{{${name}}}` : scalar(value);
      if (value === undefined) {
        warn(warnings, "pathParameter", { name });
      }
      nextUrl = nextUrl.split(`{${name}}`).join(resolved);
    } else if (where === "query") {
      if (value === undefined && !required) continue;
      nextUrl = appendParameter(
        nextUrl,
        name,
        value === undefined ? `{{${name}}}` : value,
        parameter,
        requestName,
        warnings,
        swagger,
      );
    } else if (where === "header") {
      if (value === undefined && !required) continue;
      if (!hasHeader(headers, name)) {
        headers.push([name, value === undefined ? `{{${name}}}` : scalar(value)]);
      }
    } else if (where === "cookie") {
      if (value === undefined && !required) continue;
      cookies.push(`${name}=${value === undefined ? `{{${name}}}` : scalar(value)}`);
    }
  }
  if (cookies.length > 0) headers.push(["Cookie", cookies.join("; ")]);
  return nextUrl;
}

/* ---- request bodies ---- */

function openApiBody(
  operation: Obj,
  resolver: RefResolver,
  headers: [string, string][],
  requestName: string,
  warnings: ImportWarning[],
): string | null {
  const requestBody = objOf(resolver.resolve(operation.requestBody));
  const content = objOf(requestBody?.content);
  if (!content) return null;
  const choice = pickMedia(content);
  if (!choice) return null;
  const base = mediaBase(choice.type);
  const example = mediaExample(choice.media, resolver);

  if (base === "application/json" || base.endsWith("+json")) {
    if (example === undefined) return null;
    ensureContentType(headers, choice.type);
    return JSON.stringify(example, null, 2);
  }
  if (base === "application/x-www-form-urlencoded") {
    const body =
      formBodyFromExample(example, requestName, warnings) ??
      formBodyFromSchema(choice.media.schema, resolver, requestName, warnings);
    if (body === null) return null;
    ensureContentType(headers, "application/x-www-form-urlencoded");
    return body;
  }
  if (base.startsWith("multipart/form-data")) {
    warn(warnings, "multipartSkipped", { request: requestName });
    return null;
  }
  if (base.startsWith("text/")) {
    if (example === undefined) return null;
    ensureContentType(headers, choice.type);
    return scalar(example);
  }
  if (base === "application/xml" || base === "text/xml" || base.endsWith("+xml")) {
    if (typeof example === "string") {
      ensureContentType(headers, choice.type);
      return example;
    }
    warn(warnings, "unsupportedMedia", { request: requestName, type: choice.type });
    return null;
  }
  warn(warnings, "unsupportedMedia", { request: requestName, type: choice.type });
  return null;
}

function swaggerBody(
  parameters: Obj[],
  operation: Obj,
  root: Obj,
  resolver: RefResolver,
  headers: [string, string][],
  requestName: string,
  warnings: ImportWarning[],
): string | null {
  const consumes = arrOf(operation.consumes ?? root.consumes)
    .map((entry) => mediaBase(textOf(entry)));
  const formParameters = parameters.filter(
    (parameter) => textOf(parameter.in) === "formData",
  );
  if (formParameters.length > 0) {
    const multipart =
      consumes.some((type) => type.includes("multipart")) ||
      formParameters.some((parameter) => textOf(parameter.type) === "file");
    if (multipart) {
      warn(warnings, "multipartSkipped", { request: requestName });
      return null;
    }
    let ampersand = false;
    const lines = formParameters.map((parameter) => {
      const name = textOf(parameter.name);
      const value = parameterValue(parameter, resolver);
      const text = value === undefined ? `{{${name}}}` : scalar(value);
      if (name.includes("&") || text.includes("&")) ampersand = true;
      return `${name} = ${text}`;
    });
    if (ampersand) {
      warn(warnings, "formValueAmpersand", { request: requestName });
    }
    ensureContentType(headers, "application/x-www-form-urlencoded");
    return lines.join(" &\n");
  }

  const bodyParameter = parameters.find(
    (parameter) => textOf(parameter.in) === "body",
  );
  if (!bodyParameter) return null;
  const example =
    has(bodyParameter, "example")
      ? bodyParameter.example
      : exampleFromSchema(bodyParameter.schema, resolver);
  if (example === undefined) return null;
  const type = consumes[0] || "application/json";
  if (type.startsWith("text/") || type.endsWith("xml")) {
    ensureContentType(headers, type);
    return typeof example === "string" ? example : scalar(example);
  }
  if (type === "application/x-www-form-urlencoded") {
    const body = formBodyFromExample(example, requestName, warnings);
    if (body !== null) {
      ensureContentType(headers, type);
      return body;
    }
  }
  ensureContentType(headers, type);
  return JSON.stringify(example, null, 2);
}

/* ---- security ---- */

function applySecurity(
  operation: Obj,
  root: Obj,
  resolver: RefResolver,
  url: string,
  headers: [string, string][],
  requestName: string,
  warnings: ImportWarning[],
): string {
  const security = operation.security ?? root.security;
  const requirements = arrOf(security)
    .map(objOf)
    .filter((entry): entry is Obj => entry !== null);
  if (requirements.length === 0) return url;
  const components = objOf(resolver.resolve(root.components));
  const schemes = objOf(
    resolver.resolve(components?.securitySchemes ?? root.securityDefinitions),
  );
  if (!schemes) return url;

  let nextUrl = url;
  const hasAuthorization = hasHeader(headers, "authorization");
  for (const schemeName of Object.keys(requirements[0])) {
    const scheme = objOf(resolver.resolve(schemes[schemeName]));
    if (!scheme) continue;
    const type = textOf(scheme.type).toLowerCase();
    if (type === "apikey") {
      const key = textOf(scheme.name) || schemeName;
      const where = textOf(scheme.in) || "header";
      const variable = variableName(schemeName);
      const placeholder = `{{${variable}}}`;
      warn(warnings, "securityPlaceholder", {
        request: requestName,
        name: variable,
      });
      if (where === "query") {
        nextUrl = appendQuery(nextUrl, key, placeholder);
      } else if (where === "cookie") {
        const existing = headers.find(
          ([name]) => name.toLowerCase() === "cookie",
        );
        if (existing) existing[1] = `${existing[1]}; ${key}=${placeholder}`;
        else headers.push(["Cookie", `${key}=${placeholder}`]);
      } else if (!hasHeader(headers, key)) {
        headers.push([key, placeholder]);
      }
      continue;
    }
    if (type === "http") {
      const httpScheme = textOf(scheme.scheme).toLowerCase();
      if (httpScheme === "basic") {
        if (!hasAuthorization) {
          headers.push(["Authorization", "Basic {{credentials}}"]);
          warn(warnings, "securityPlaceholder", {
            request: requestName,
            name: "credentials",
          });
        }
      } else if (httpScheme === "bearer" || httpScheme === "") {
        if (!hasAuthorization) {
          headers.push(["Authorization", "Bearer {{token}}"]);
          warn(warnings, "securityPlaceholder", {
            request: requestName,
            name: "token",
          });
        }
      } else {
        warn(warnings, "unsupportedAuth", {
          request: requestName,
          type: `http ${httpScheme}`,
        });
      }
      continue;
    }
    if (type === "basic") {
      if (!hasAuthorization) {
        headers.push(["Authorization", "Basic {{credentials}}"]);
        warn(warnings, "securityPlaceholder", {
          request: requestName,
          name: "credentials",
        });
      }
      continue;
    }
    if (type === "oauth2" || type === "openidconnect") {
      if (!hasAuthorization) {
        headers.push(["Authorization", "Bearer {{token}}"]);
        warn(warnings, "securityPlaceholder", {
          request: requestName,
          name: "token",
        });
      }
      continue;
    }
    warn(warnings, "unsupportedAuth", { request: requestName, type });
  }
  return nextUrl;
}

/* ---- operations ---- */

function requestNameOf(
  operation: Obj,
  method: string,
  path: string,
): string {
  const tags = arrOf(operation.tags).map(textOf).filter(Boolean);
  const summary =
    textOf(operation.summary).trim() || textOf(operation.operationId).trim();
  if (tags.length > 0 && summary) return `${tags[0]} / ${summary}`;
  if (summary) return summary;
  if (tags.length > 0) return `${tags[0]} / ${method} ${path}`;
  return `${method} ${path}`;
}

function collectRequests(
  root: Obj,
  resolver: RefResolver,
  warnings: ImportWarning[],
  swagger: boolean,
): ImportedRequest[] {
  const paths = objOf(root.paths);
  if (!paths) return [];
  const requests: ImportedRequest[] = [];

  for (const [path, rawPathItem] of Object.entries(paths)) {
    const pathItem = objOf(resolver.resolve(rawPathItem));
    if (!pathItem) continue;
    for (const method of METHODS) {
      const operation = objOf(resolver.resolve(pathItem[method]));
      if (!operation) continue;
      const methodUpper = method.toUpperCase();
      const requestName = requestNameOf(operation, methodUpper, path);
      if (operation.deprecated === true) {
        warn(warnings, "deprecatedOperation", { name: requestName });
      }

      const headers: [string, string][] = [];
      const parameters = collectParameters(pathItem, operation, resolver);
      const base = swagger
        ? swaggerBase(root, warnings)
        : serverUrl(
            operation.servers ?? pathItem.servers ?? root.servers,
            resolver,
            warnings,
          );
      let url = joinUrl(base, path);
      url = applyParameters(
        parameters,
        url,
        headers,
        resolver,
        requestName,
        warnings,
        swagger,
      );
      const body = swagger
        ? swaggerBody(
            parameters,
            operation,
            root,
            resolver,
            headers,
            requestName,
            warnings,
          )
        : openApiBody(operation, resolver, headers, requestName, warnings);
      url = applySecurity(
        operation,
        root,
        resolver,
        url,
        headers,
        requestName,
        warnings,
      );
      requests.push({
        name: requestName,
        method: methodUpper,
        url,
        headers,
        body,
      });
    }
  }
  return requests;
}

/* ---- document parsing ---- */

interface ParsedDocument {
  ok: true;
  doc: unknown;
}

type DocumentResult =
  | ParsedDocument
  | { ok: false; error: { code: "emptyInput" | "invalidJson" | "invalidYaml"; detail?: string } };

async function parseDocument(
  text: string,
  fileName: string | undefined,
): Promise<DocumentResult> {
  const source = text.replace(/^\uFEFF/, "");
  if (source.trim() === "") return { ok: false, error: { code: "emptyInput" } };

  const trimmed = source.trimStart();
  const jsonLike =
    trimmed.startsWith("{") ||
    trimmed.startsWith("[") ||
    fileName?.toLowerCase().endsWith(".json") === true;
  if (jsonLike) {
    try {
      return { ok: true, doc: JSON.parse(source) };
    } catch (error) {
      if (fileName?.toLowerCase().endsWith(".json")) {
        return {
          ok: false,
          error: { code: "invalidJson", detail: String(error) },
        };
      }
    }
  }
  try {
    const { parse } = await import("yaml");
    return { ok: true, doc: parse(source) };
  } catch (error) {
    return {
      ok: false,
      error: { code: "invalidYaml", detail: String(error) },
    };
  }
}

/** Import an OpenAPI 3.x or Swagger 2.0 document (JSON or YAML). */
export async function parseOpenApi(
  text: string,
  fileName?: string,
): Promise<ImportParseResult> {
  const parsed = await parseDocument(text, fileName);
  if (!parsed.ok) return parsed;

  const doc = objOf(parsed.doc);
  if (!doc) return { ok: false, error: { code: "invalidDocument" } };
  if (isApifoxNative(doc, fileName)) {
    return { ok: false, error: { code: "apifoxNative" } };
  }

  const swagger = doc.swagger === "2.0";
  const openapi = typeof doc.openapi === "string" && doc.openapi.startsWith("3.");
  if (!swagger && !openapi) {
    const detected = detectFormat(doc);
    return {
      ok: false,
      error:
        detected && detected !== "openapi" && detected !== "swagger"
          ? { code: "sourceMismatch", detail: detected }
          : { code: "unrecognizedFormat" },
    };
  }

  const warnings: ImportWarning[] = [];
  const resolver = new RefResolver(doc, warnings);
  const requests = collectRequests(doc, resolver, warnings, swagger);
  const info = objOf(resolver.resolve(doc.info));
  return finishImport({
    source: "openapi",
    title: textOf(info?.title) || "openapi-import",
    requests,
    warnings,
  });
}
