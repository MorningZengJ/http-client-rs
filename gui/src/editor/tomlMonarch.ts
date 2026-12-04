import type * as Monaco from "monaco-editor";

/**
 * Monarch grammar for TOML, used by `.headers.toml`.
 *
 * Monaco ships no TOML language and the INI tokenizer only accepts
 * `\w+` keys, so `X-Client`/`Content-Type` would not be highlighted.
 * This grammar covers the shapes the header-rule template uses:
 * `[[rules]]`, `[rules.headers]`, `[headers]`, `key = value`, strings,
 * numbers, booleans and comments. Multiline strings, inline tables and
 * dotted keys are only approximated — acceptable for a small config file.
 */
export const tomlMonarchTokenizer: Monaco.languages.IMonarchLanguage = {
  defaultToken: "",
  tokenPostfix: ".toml",
  comments: { lineComment: "#" },
  brackets: [
    { open: "{", close: "}", token: "punctuation.bracket" },
    { open: "[", close: "]", token: "punctuation.bracket" },
    { open: "(", close: ")", token: "punctuation.bracket" },
  ],
  tokenizer: {
    root: [
      [/#.*$/, "comment"],
      // Array-of-tables before the single-bracket rule.
      [/^\s*\[\[[^\]]*\]\]/, "metatag"],
      [/^\s*\[[^\]]*\]/, "metatag"],
      // Strings (single-line basic/literal).
      [/"([^"\\]|\\.)*"/, "string"],
      [/'[^']*'/, "string"],
      // Keys, including quoted keys and hyphenated header names.
      [/(?:[A-Za-z0-9_-]+|"(?:[^"\\]|\\.)*"|'[^']*')(?=\s*=)/, "key"],
      [/[=]/, "delimiter"],
      [/[\[\]{},]/, "punctuation.bracket"],
      [/-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/, "number"],
      [/\b(?:true|false)\b/, "keyword.constant"],
    ],
  },
};
