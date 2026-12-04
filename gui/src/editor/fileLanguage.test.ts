import { afterAll, beforeAll, describe, expect, it } from "vitest";
import i18n from "../i18n";
import {
  displayLanguageForPath,
  formatterKindForPath,
  HEADERS_EXTENSIONS,
  headersExtensionOf,
  headersFileName,
  headersTemplate,
  isEnvPath,
  isHeadersPath,
  isHttpPath,
  isInterceptorPath,
  kindForPath,
  languageIdForPath,
  normalizeHeadersFileName,
  SUPPORTED_OPEN_EXTENSIONS,
} from "./fileLanguage";

describe("fileLanguage", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });
  afterAll(async () => {
    await i18n.changeLanguage("en");
  });
  it("classifies request, interceptor, env, header-rule, and generic files", () => {
    expect(kindForPath("C:\\w\\api.http")).toBe("http");
    expect(kindForPath("/w/api.rest")).toBe("http");
    expect(kindForPath("C:\\w\\auth.interceptor.js")).toBe("interceptor");
    expect(kindForPath("auth.interceptor.ts")).toBe("interceptor");
    expect(kindForPath("http-client.env.json")).toBe("env");
    expect(kindForPath("dev.env.json")).toBe("env");
    expect(kindForPath("http-client.private.env.json")).toBe("env");
    expect(kindForPath(".httpc-session.json")).toBe("env");
    expect(kindForPath("C:\\w\\src\\main.ts")).toBe("file");
    expect(kindForPath("README.md")).toBe("file");
  });

  it("classifies header-rule files in every format", () => {
    for (const ext of ["yml", "yaml", "json", "toml"]) {
      expect(kindForPath(`C:\\w\\.headers.${ext}`)).toBe("headers");
      expect(kindForPath(`/w/sub/.headers.${ext}`)).toBe("headers");
    }
    // Case-insensitive, like the other predicates.
    expect(kindForPath(".HEADERS.YML")).toBe("headers");
    expect(isHeadersPath(".Headers.Json")).toBe(true);
  });

  it("does not mistake look-alikes for header-rule files", () => {
    // `.headers.json` is a header-rule file, not an environment file.
    expect(isEnvPath(".headers.json")).toBe(false);
    // A prefix or extra suffix breaks the reserved name.
    expect(isHeadersPath("headers.yml")).toBe(false);
    expect(isHeadersPath("my.headers.yml")).toBe(false);
    expect(isHeadersPath(".headers.yml.bak")).toBe(false);
    expect(isHeadersPath(".headers.txt")).toBe(false);
    expect(kindForPath(".headers.yml.bak")).toBe("file");
    // Ordinary config files of the same formats stay generic.
    expect(kindForPath("config.yaml")).toBe("file");
    expect(kindForPath("Cargo.toml")).toBe("file");
  });

  it("builds header-rule file names from the extension list", () => {
    expect(HEADERS_EXTENSIONS).toEqual(["yml", "yaml", "json", "toml"]);
    for (const ext of HEADERS_EXTENSIONS) {
      expect(headersFileName(ext)).toBe(`.headers.${ext}`);
      expect(isHeadersPath(headersFileName(ext))).toBe(true);
    }
  });

  it("normalizes new header-rule file names", () => {
    // Well-formed names are kept, lowercased.
    expect(normalizeHeadersFileName(".headers.json")).toBe(".headers.json");
    expect(normalizeHeadersFileName(".Headers.TOML")).toBe(".headers.toml");
    expect(normalizeHeadersFileName(".headers.yaml")).toBe(".headers.yaml");
    // Anything else falls back to the top-precedence format.
    expect(normalizeHeadersFileName(".headers.txt")).toBe(".headers.yml");
    expect(normalizeHeadersFileName("headers")).toBe(".headers.yml");
    expect(normalizeHeadersFileName("")).toBe(".headers.yml");
  });

  it("extracts the format of a header-rule file", () => {
    expect(headersExtensionOf("C:\\w\\.headers.yml")).toBe("yml");
    expect(headersExtensionOf("/w/sub/.HEADERS.json")).toBe("json");
    expect(headersExtensionOf(".headers.yaml")).toBe("yaml");
    expect(headersExtensionOf(".headers.toml")).toBe("toml");
    expect(headersExtensionOf("config.yml")).toBeNull();
    expect(headersExtensionOf("api.http")).toBeNull();
  });

  it("ships a starter template per format that names the fixed schema", () => {
    const json = headersTemplate("json");
    // The JSON template must parse: a freshly created file has to work.
    expect(JSON.parse(json)).toEqual({
      rules: [{ headers: { "X-Client": "httpc" } }],
    });
    // Every template injects the same header and documents the knobs.
    for (const ext of HEADERS_EXTENSIONS) {
      const text = headersTemplate(ext);
      expect(text).toContain("X-Client");
      // The optional fields are shown as comments or left out (JSON
      // has no comments), never emitted as active keys.
      expect(text.endsWith("\n")).toBe(true);
    }
    const yaml = headersTemplate("yml");
    expect(yaml).toContain("#   override: false");
    expect(yaml).toContain("  - headers:");
    expect(headersTemplate("yaml")).toBe(yaml);
    const toml = headersTemplate("toml");
    expect(toml).toContain("[[rules]]");
    expect(toml).toContain("# override = false");
  });

  it("matches path predicates case-insensitively", () => {
    expect(isHttpPath("API.HTTP")).toBe(true);
    expect(isInterceptorPath("AUTH.INTERCEPTOR.TS")).toBe(true);
    expect(isEnvPath("DEV.ENV.JSON")).toBe(true);
    expect(isEnvPath("package.json")).toBe(false);
  });

  it("maps extensions to Monaco languages", () => {
    expect(languageIdForPath("api.http")).toBe("http");
    expect(languageIdForPath("auth.interceptor.js")).toBe("javascript");
    expect(languageIdForPath("auth.interceptor.ts")).toBe("typescript");
    expect(languageIdForPath("http-client.env.json")).toBe("json");
    expect(languageIdForPath("src/App.tsx")).toBe("typescript");
    expect(languageIdForPath("index.HTML")).toBe("html");
    expect(languageIdForPath("styles.css")).toBe("css");
    expect(languageIdForPath("theme.scss")).toBe("scss");
    expect(languageIdForPath("data.xml")).toBe("xml");
    expect(languageIdForPath("logo.svg")).toBe("xml");
    expect(languageIdForPath("README.md")).toBe("markdown");
    expect(languageIdForPath("ci.yml")).toBe("yaml");
    expect(languageIdForPath("notes.txt")).toBe("plaintext");
    expect(languageIdForPath("Makefile")).toBe("plaintext");
  });

  it("gives each header-rule format its real language", () => {
    expect(languageIdForPath(".headers.yml")).toBe("yaml");
    expect(languageIdForPath(".headers.yaml")).toBe("yaml");
    expect(languageIdForPath(".headers.json")).toBe("json");
    // Header rules get the dedicated TOML grammar; plain `.toml` keeps INI.
    expect(languageIdForPath(".headers.toml")).toBe("toml");
    expect(languageIdForPath("Cargo.toml")).toBe("ini");
  });

  it("picks formatter engines by language", () => {
    expect(formatterKindForPath("api.http")).toBe("http");
    expect(formatterKindForPath("a.js")).toBe("monaco");
    expect(formatterKindForPath("a.ts")).toBe("monaco");
    expect(formatterKindForPath("a.json")).toBe("monaco");
    expect(formatterKindForPath("a.html")).toBe("monaco");
    expect(formatterKindForPath("a.css")).toBe("monaco");
    expect(formatterKindForPath("a.xml")).toBe("xml");
    expect(formatterKindForPath("a.md")).toBe("markdown");
    expect(formatterKindForPath("a.yaml")).toBe("none");
    expect(formatterKindForPath("a.txt")).toBe("none");
    // No formatter for TOML or YAML rules; JSON keeps Monaco's.
    expect(formatterKindForPath(".headers.toml")).toBe("none");
    expect(formatterKindForPath(".headers.yml")).toBe("none");
    expect(formatterKindForPath(".headers.json")).toBe("monaco");
  });

  it("labels the status bar chip", () => {
    expect(displayLanguageForPath("api.http")).toBe("HTTP");
    expect(displayLanguageForPath("auth.interceptor.ts")).toBe("拦截器");
    expect(displayLanguageForPath("http-client.env.json")).toBe("JSON");
    expect(displayLanguageForPath("main.ts")).toBe("TS");
    expect(displayLanguageForPath("index.html")).toBe("HTML");
    expect(displayLanguageForPath("README.md")).toBe("MD");
    expect(displayLanguageForPath("data.xml")).toBe("XML");
    expect(displayLanguageForPath("notes.txt")).toBe("TXT");
  });

  it("labels header-rule files by format, not as INI", () => {
    expect(displayLanguageForPath(".headers.yml")).toBe("YAML");
    expect(displayLanguageForPath(".headers.yaml")).toBe("YAML");
    expect(displayLanguageForPath(".headers.json")).toBe("JSON");
    expect(displayLanguageForPath(".headers.toml")).toBe("TOML");
  });

  it("lists supported extensions for the external picker", () => {
    for (const extension of ["js", "ts", "html", "css", "xml", "md", "json"]) {
      expect(SUPPORTED_OPEN_EXTENSIONS).toContain(extension);
    }
    // `toml` stays out: it is only reachable through `.headers.toml`,
    // so ordinary TOML files do not compete for the external budget.
    expect(SUPPORTED_OPEN_EXTENSIONS).not.toContain("toml");
  });
});
