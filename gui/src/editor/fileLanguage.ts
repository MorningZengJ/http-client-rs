import { basename } from "../path";

/**
 * Path-derived file classification and Monaco language selection.
 *
 * A tab's `kind` decides app behavior (request list, env selector,
 * interceptor completions); the Monaco language is derived separately
 * from the path so arbitrary external files can be opened and formatted
 * with their real language service instead of being forced to JSON.
 */

/** What kind of editor a tab gets: `.http` requests, env JSON, directory interceptor scripts, directory header rules, or any other opened file. */
export type FileKind = "http" | "env" | "interceptor" | "headers" | "file";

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

/** Extensions a directory header-rule file may take, highest precedence
 *  first (the same order the backend resolves them in). */
export const HEADERS_EXTENSIONS = ["yml", "yaml", "json", "toml"] as const;
export type HeadersExtension = (typeof HEADERS_EXTENSIONS)[number];

/** `.headers.yml|yaml|json|toml` — directory header-rule files. */
export function isHeadersPath(path: string): boolean {
  const lower = basename(path).toLowerCase();
  return HEADERS_EXTENSIONS.some((ext) => lower === `.headers.${ext}`);
}

/** The `.headers.<ext>` file name for an extension. */
export function headersFileName(extension: HeadersExtension): string {
  return `.headers.${extension}`;
}

/**
 * Canonical file name for a new header-rule file. The base name is
 * fixed, so a well-formed `.headers.<ext>` (any case) is normalized to
 * lowercase; anything else falls back to `.headers.yml` — the format
 * with the highest lookup precedence.
 */
export function normalizeHeadersFileName(name: string): string {
  const lower = name.toLowerCase();
  return isHeadersPath(lower) ? lower : headersFileName("yml");
}

/** The format extension of a header-rule file path, or `null`. */
export function headersExtensionOf(path: string): HeadersExtension | null {
  if (!isHeadersPath(path)) return null;
  const lower = basename(path).toLowerCase();
  return HEADERS_EXTENSIONS.find((ext) => lower === headersFileName(ext)) ?? null;
}

/**
 * Starter content for a new header-rule file in `extension`'s format.
 * All four carry the same working rule (an unconditional `X-Client`
 * header) so the file is valid the moment it is created. YAML and TOML
 * support comments and also show the optional fields; JSON cannot, so
 * it only gets the minimal shape.
 */
export function headersTemplate(extension: HeadersExtension): string {
  switch (extension) {
    case "json":
      return [
        "{",
        '  "rules": [',
        "    {",
        '      "headers": {',
        '        "X-Client": "httpc"',
        "      }",
        "    }",
        "  ]",
        "}",
        "",
      ].join("\n");
    case "toml":
      return [
        "# Directory header rules: apply to every .http in this directory and",
        "# below (looked up to the filesystem root; nearer directories win).",
        "# Only one .headers.* file is used per directory (yml > yaml > json > toml).",
        "# Headers the .http file declares win; `override = true` replaces them.",
        "",
        "# [[rules]]",
        '# method = ["POST", "PUT", "PATCH"]   # optional; string or list',
        "# url = '^https://api\\.example\\.com/'  # optional; regex on the final URL",
        "# override = false",
        "# [rules.headers]",
        "# Authorization = 'Bearer {{token}}'",
        "",
        "[[rules]]",
        "[rules.headers]",
        'X-Client = "httpc"',
        "",
      ].join("\n");
    default:
      return [
        "# Directory header rules: apply to every .http in this directory and",
        "# below (looked up to the filesystem root; nearer directories win).",
        "# Only one .headers.* file is used per directory (yml > yaml > json > toml).",
        "# Headers the .http file declares win; `override: true` replaces them.",
        "",
        "rules:",
        "  # - method: [POST, PUT, PATCH]   # optional; string or list",
        "  #   url: '^https://api\\.example\\.com/'  # optional; regex on the final URL",
        "  #   override: false",
        "  #   headers:",
        "  #     Authorization: 'Bearer {{token}}'",
        "  - headers:",
        "      X-Client: httpc",
        "",
      ].join("\n");
  }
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
  // Header rules before env: `.headers.json` is not an env file.
  if (isHeadersPath(path)) return "headers";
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
  // Monaco ships no TOML language; generic `.toml` files keep `ini` as
  // the closest highlighter. `.headers.toml` is special-cased below to
  // the dedicated TOML language (see headersLanguages.ts).
  ".toml": "ini",
};

import i18n from "../i18n";

/** Monaco language id for a path; custom `.http` language for request files. */
export function languageIdForPath(path: string): string {
  if (isHttpPath(path)) return "http";
  const lower = basename(path).toLowerCase();
  // Header rules get the dedicated TOML grammar (hyphenated keys and
  // schema completions); ordinary `.toml` files stay on `ini`.
  if (isHeadersPath(lower) && lower.endsWith(".toml")) return "toml";
  const dot = lower.lastIndexOf(".");
  return (dot >= 0 && EXTENSION_LANGUAGE[lower.slice(dot)]) || "plaintext";
}

/** Short status-bar label for the current file. */
export function displayLanguageForPath(path: string): string {
  if (isHttpPath(path)) return "HTTP";
  if (isInterceptorPath(path)) return i18n.t("editor.languageInterceptor");
  // Header rules keep their real format label (YAML / JSON / TOML).
  const language = languageIdForPath(path);
  if (isEnvPath(path)) return "JSON";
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
    toml: "TOML",
    ini: "INI",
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
