import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import {
  DEFAULT_LANGUAGE,
  LANGUAGES,
  type LanguageCode,
  type UiLanguage,
} from "./languages";

export { DEFAULT_LANGUAGE, LANGUAGES };
export type { LanguageCode, UiLanguage };

/** First-paint cache only; `settings.toml` remains the source of truth. */
export const LS_LANGUAGE = "httpc.language";

/** Exact locale/alias/prefix match; `null` when no shipped resource fits. */
function findLanguage(locale: string | null | undefined): LanguageCode | null {
  if (!locale) return null;
  const lower = locale.toLowerCase();
  for (const entry of LANGUAGES) {
    if (entry.code.toLowerCase() === lower) return entry.code;
    if (entry.aliases.some((alias) => alias.toLowerCase() === lower)) {
      return entry.code;
    }
  }
  const prefixes = LANGUAGES.flatMap((entry) =>
    entry.prefixes.map((prefix) => ({
      prefix: prefix.toLowerCase(),
      code: entry.code,
    })),
  ).sort((a, b) => b.prefix.length - a.prefix.length);
  for (const { prefix, code } of prefixes) {
    if (lower.startsWith(prefix)) return code;
  }
  return null;
}

/**
 * Map an OS/WebView locale to a shipped language. Unmatched locales
 * (including `zh-TW`/`zh-Hant` until a resource exists) fall back to
 * English, the source language.
 */
export function normalizeLocale(
  locale: string | null | undefined,
): LanguageCode {
  return findLanguage(locale) ?? DEFAULT_LANGUAGE;
}

/** First-paint guess from the webview; the OS locale refines it later. */
export function detectSystemLanguage(): LanguageCode {
  if (typeof navigator === "undefined") return DEFAULT_LANGUAGE;
  return normalizeLocale(navigator.languages?.[0] ?? navigator.language);
}

export function isRegisteredLanguage(
  value: string | null | undefined,
): value is LanguageCode {
  return !!value && LANGUAGES.some((entry) => entry.code === value);
}

/**
 * Resolve the persisted setting. `auto` and unknown values use the OS
 * locale when provided, otherwise the webview language; unsupported
 * languages fall back to English.
 */
export function resolveLanguage(
  setting: string | null | undefined,
  osLocale?: string | null,
): LanguageCode {
  if (setting && setting !== "auto" && isRegisteredLanguage(setting)) {
    return setting;
  }
  const fallback =
    osLocale ??
    (typeof navigator === "undefined"
      ? null
      : (navigator.languages?.[0] ?? navigator.language));
  return normalizeLocale(fallback);
}

let cachedSystemLocale: string | null = null;

/** Remember the OS locale fetched once at startup (reused on save). */
export function rememberSystemLocale(locale: string | null): void {
  cachedSystemLocale = locale;
}

export function getCachedSystemLocale(): string | null {
  return cachedSystemLocale;
}

/**
 * Apply a language setting: switch i18next, update `<html lang>`, and
 * cache the resolved language for the next first paint. Idempotent.
 */
export function applyLanguage(
  setting: string | null | undefined,
  osLocale?: string | null,
): LanguageCode {
  const resolved = resolveLanguage(setting, osLocale);
  if (i18n.language !== resolved) {
    void i18n.changeLanguage(resolved);
  }
  if (typeof document !== "undefined") {
    document.documentElement.lang = resolved;
  }
  try {
    localStorage.setItem(LS_LANGUAGE, resolved);
  } catch {
    // Storage may be unavailable in embedded/private contexts; the
    // in-memory language still applies.
  }
  return resolved;
}

function readCachedLanguage(): LanguageCode | null {
  try {
    const raw = localStorage.getItem(LS_LANGUAGE);
    return isRegisteredLanguage(raw) ? raw : null;
  } catch {
    return null;
  }
}

const initialLanguage = readCachedLanguage() ?? detectSystemLanguage();
const resources = Object.fromEntries(
  LANGUAGES.map((entry) => [entry.code, { translation: entry.resource }]),
);

void i18n.use(initReactI18next).init({
  resources,
  lng: initialLanguage,
  // i18next v27 dropped the implicit 'dev' fallback.
  fallbackLng: DEFAULT_LANGUAGE,
  supportedLngs: LANGUAGES.map((entry) => entry.code),
  // Inline resources + sync init so the first React render is translated.
  initAsync: false,
  interpolation: { escapeValue: false },
  react: { useSuspense: false },
});

applyLanguage(initialLanguage);

export default i18n;
