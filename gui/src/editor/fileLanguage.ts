import { basename } from "../path";

/**
 * Path-derived file classification and Monaco language selection.
 *
 * A tab's `kind` decides app behavior (request list, env selector,
 * interceptor completions); the Monaco language is derived separately
 * from the path so arbitrary external files can be opened and formatted
 * with their real language service instead of being forced to JSON.
 */

/** What kind of editor a tab gets: `.http` requests, env JSON, directory interceptor scripts, or any other opened file. */
export type FileKind = "http" | "env" | "interceptor" | "file";

/** `.http` / `.rest` request buffers. */
export function isHttpPath(path: string): boolean {
  const lower = basename(path).toLowerCase();
  return lower.endsWith(".http") || lower.endsWith(".rest");
}

/** `auth.interceptor.js|ts` — directory interceptor scripts. */
export function isInterceptorPath(path: string): boolean {
  const lower = basename(path).toLowerCase();
  return lower.endsWith(".interceptor.js") || lower.endsWith(".interceptor.ts");
}

/** Environment / session configuration JSON (the files the env selector reads). */
export function isEnvPath(path: string): boolean {
  const lower = basename(path).toLowerCase();
  return (
    lower === "http-client.env.json" ||
    lower === "http-client.private.env.json" ||
    lower === ".httpc-session.json" ||
    lower.endsWith(".env.json")
  );
}

export function kindForPath(path: string): FileKind {
  if (isHttpPath(path)) return "http";
  if (isInterceptorPath(path)) return "interceptor";
  if (isEnvPath(path)) return "env";
  return "file";
}

/** Extension → Monaco language id. Kept free of `monaco-editor` imports so tests can run in Node. */
const EXTENSION_LANGUAGE: Record<string, string> = {
  ".json": "json",
  ".jsonc": "json",
  ".js": "javascript",
  ".jsx": "javascript",
  ".mjs": "javascript",
  ".cjs": "javascript",
  ".ts": "typescript",
  ".tsx": "typescript",
  ".mts": "typescript",
  ".cts": "typescript",
  ".html": "html",
  ".htm": "html",
  ".css": "css",
  ".scss": "scss",
  ".less": "less",
  ".xml": "xml",
  ".svg": "xml",
  ".xsl": "xml",
  ".xsd": "xml",
  ".plist": "xml",
  ".md": "markdown",
  ".markdown": "markdown",
  ".yaml": "yaml",
  ".yml": "yaml",
};

import i18n from "../i18n";

/** Monaco language id for a path; custom `.http` language for request files. */
export function languageIdForPath(path: string): string {
  if (isHttpPath(path)) return "http";
  const lower = basename(path).toLowerCase();
  const dot = lower.lastIndexOf(".");
  return (dot >= 0 && EXTENSION_LANGUAGE[lower.slice(dot)]) || "plaintext";
}

/** Short status-bar label for the current file. */
export function displayLanguageForPath(path: string): string {
  if (isHttpPath(path)) return "HTTP";
  if (isInterceptorPath(path)) return i18n.t("editor.languageInterceptor");
  if (isEnvPath(path)) return "JSON";
  const language = languageIdForPath(path);
  const labels: Record<string, string> = {
    json: "JSON",
    javascript: "JS",
    typescript: "TS",
    html: "HTML",
    css: "CSS",
    scss: "SCSS",
    less: "LESS",
    xml: "XML",
    markdown: "MD",
    yaml: "YAML",
    plaintext: "TXT",
  };
  return labels[language] ?? language.toUpperCase();
}

/** How the format action handles a file. */
export type FormatterKind = "http" | "monaco" | "xml" | "markdown" | "none";

/** Monaco languages whose installed language services provide formatting (document or range). */
export const MONACO_FORMATTER_LANGUAGES = new Set([
  "json",
  "javascript",
  "typescript",
  "html",
  "css",
  "scss",
  "less",
]);

export function formatterKindForPath(path: string): FormatterKind {
  const language = languageIdForPath(path);
  if (language === "http") return "http";
  if (language === "xml") return "xml";
  if (language === "markdown") return "markdown";
  if (MONACO_FORMATTER_LANGUAGES.has(language)) return "monaco";
  return "none";
}

/**
 * Extensions offered by the external-file picker and the workspace
 * scanner. Kept in sync with `is_external_text_file` in
 * `crates/httpc-core/src/workspace.rs`.
 */
export const SUPPORTED_OPEN_EXTENSIONS = [
  "json",
  "jsonc",
  "js",
  "mjs",
  "cjs",
  "jsx",
  "ts",
  "mts",
  "cts",
  "tsx",
  "html",
  "htm",
  "css",
  "scss",
  "less",
  "xml",
  "svg",
  "md",
  "markdown",
  "yaml",
  "yml",
];
