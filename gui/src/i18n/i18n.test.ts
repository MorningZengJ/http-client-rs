import { describe, expect, it } from "vitest";
import en from "./en";
import i18n, {
  DEFAULT_LANGUAGE,
  LANGUAGES,
  normalizeLocale,
  resolveLanguage,
} from "./index";

function flatten(value: unknown, prefix = ""): string[] {
  if (value === null || typeof value !== "object") {
    return prefix ? [prefix] : [];
  }
  return Object.entries(value as Record<string, unknown>).flatMap(
    ([key, child]) => {
      const path = prefix ? `${prefix}.${key}` : key;
      return flatten(child, path);
    },
  );
}

/** `key_one`/`key_other` are locale-specific plural forms. */
function normalizeKeys(keys: string[]): string[] {
  return keys
    .map((key) => key.replace(/_(zero|one|two|few|many|other)$/, ""))
    .sort();
}

describe("i18n", () => {
  it("normalizes locale tags and falls back to English", () => {
    expect(normalizeLocale("en-US")).toBe("en");
    expect(normalizeLocale("en-GB")).toBe("en");
    expect(normalizeLocale("zh")).toBe("zh-CN");
    expect(normalizeLocale("zh-CN")).toBe("zh-CN");
    expect(normalizeLocale("zh-Hans-CN")).toBe("zh-CN");
    expect(normalizeLocale("zh-Hans-HK")).toBe("zh-CN");
    expect(normalizeLocale("zh-SG")).toBe("zh-CN");
    expect(normalizeLocale("zh-TW")).toBe("en");
    expect(normalizeLocale("zh-Hant")).toBe("en");
    expect(normalizeLocale("ja-JP")).toBe("en");
    expect(normalizeLocale("fr-FR")).toBe("en");
    expect(normalizeLocale(null)).toBe("en");
    expect(normalizeLocale(undefined)).toBe("en");
  });

  it("resolves auto and manual settings", () => {
    expect(resolveLanguage("auto", "zh-CN")).toBe("zh-CN");
    expect(resolveLanguage("auto", "zh-TW")).toBe("en");
    expect(resolveLanguage("auto", "zh-Hans")).toBe("zh-CN");
    expect(resolveLanguage("auto", "ja-JP")).toBe("en");
    expect(resolveLanguage("en", "zh-CN")).toBe("en");
    expect(resolveLanguage("zh-CN", null)).toBe("zh-CN");
    expect(resolveLanguage("fr", "zh-CN")).toBe("zh-CN");
    expect(resolveLanguage(undefined, "ja-JP")).toBe(DEFAULT_LANGUAGE);
  });

  it("registers unique language codes and native names", () => {
    const codes = LANGUAGES.map((entry) => entry.code);
    expect(new Set(codes).size).toBe(codes.length);
    for (const entry of LANGUAGES) {
      expect(entry.nativeName.length).toBeGreaterThan(0);
    }
  });

  it("keeps every locale key-aligned with English", () => {
    const englishKeys = normalizeKeys(flatten(en));
    expect(englishKeys.length).toBeGreaterThan(0);
    for (const entry of LANGUAGES) {
      expect(normalizeKeys(flatten(entry.resource)), entry.code).toEqual(
        englishKeys,
      );
    }
  });

  it("switches locale at runtime and keeps English as fallback", async () => {
    expect(i18n.options.fallbackLng).toEqual(["en"]);
    await i18n.changeLanguage("zh-CN");
    expect(i18n.t("common.copy")).toBe("复制");
    await i18n.changeLanguage("en");
    expect(i18n.t("common.copy")).toBe("Copy");
  });
});
