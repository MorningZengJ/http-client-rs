import en from "./en";
import zhCN from "./zh-CN";

/** English is the source language; every other locale derives from it. */
export const DEFAULT_LANGUAGE = "en" as const;

export interface LanguageEntry {
  code: string;
  /** Shown in the language picker in that language's own script. */
  nativeName: string;
  resource: typeof en;
  /** Exact locale aliases that should resolve to this language. */
  aliases: readonly string[];
  /** Prefixes (e.g. `en-`) that should resolve to this language. */
  prefixes: readonly string[];
}

/**
 * The single registry for adding a language. Adding a locale = one
 * resource file + one entry here; the settings picker, locale matching,
 * i18next supported languages and key-parity tests all read this list.
 */
export const LANGUAGES = [
  {
    code: "en",
    nativeName: "English",
    resource: en,
    aliases: [],
    prefixes: ["en-"],
  },
  {
    code: "zh-CN",
    nativeName: "简体中文",
    resource: zhCN,
    aliases: ["zh", "zh-Hans", "zh-Hans-CN", "zh-SG"],
    prefixes: ["zh-Hans-"],
  },
] as const satisfies readonly LanguageEntry[];

export type LanguageCode = (typeof LANGUAGES)[number]["code"];
/** Persisted setting: `auto` follows the system language. */
export type UiLanguage = "auto" | LanguageCode;
