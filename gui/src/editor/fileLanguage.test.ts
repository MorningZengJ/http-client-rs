import { afterAll, beforeAll, describe, expect, it } from "vitest";
import i18n from "../i18n";
import {
  displayLanguageForPath,
  formatterKindForPath,
  isEnvPath,
  isHttpPath,
  isInterceptorPath,
  kindForPath,
  languageIdForPath,
  SUPPORTED_OPEN_EXTENSIONS,
} from "./fileLanguage";

describe("fileLanguage", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("zh-CN");
  });
  afterAll(async () => {
    await i18n.changeLanguage("en");
  });
  it("classifies request, interceptor, env, and generic files", () => {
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

  it("lists supported extensions for the external picker", () => {
    for (const extension of ["js", "ts", "html", "css", "xml", "md", "json"]) {
      expect(SUPPORTED_OPEN_EXTENSIONS).toContain(extension);
    }
  });
});
