import type * as Monaco from "monaco-editor";

/**
 * Monarch grammar for `.http` files.
 *
 * Header values are one semantic unit: the header-name rule pushes the
 * `headerValue` state, and every value rule pops with `@eos` when it
 * reaches the end of the logical line. That keeps wrapped values, digits,
 * quotes, `#` and `//` from being re-tokenized as comments/numbers/strings.
 * `{{...}}` stays a `variable` token so interpolation keeps its accent.
 */
export const httpMonarchTokenizer: Monaco.languages.IMonarchLanguage = {
  defaultToken: "",
  tokenizer: {
    root: [
      // `###` request separator (before the `#` comment rule).
      [/###.*$/, "separator"],
      [/#.*$/, "comment"],
      [/\/\/.*$/, "comment"],
      // Response-save directives: >> path / >>! path
      [/>>[!]?[^\n]*/, "annotation"],
      // Response references: <> path (auto-saved body markers)
      [/<>[ \t]+\S+[^\n]*/, "annotation"],
      // Variable placeholders
      [/\{\{[^{}]*\}\}/, "variable"],
      // Empty-value header (`Name:`), consumed whole; no value state.
      [/^[ \t]*[A-Za-z][A-Za-z0-9-]*:[ \t]*$/, "attribute.name"],
      // Header with a value. The `(?!\/\/)` guard keeps a bare
      // `https://...` request line from being read as a header.
      [
        /^[ \t]*[A-Za-z][A-Za-z0-9-]*:(?!\/\/)/,
        { token: "attribute.name", next: "@headerValue" },
      ],
      // HTTP methods (word-bounded so URLs never match)
      [
        /\b(?:GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS|TRACE|PURGE)\b/,
        "keyword",
      ],
      // File body references: < ./file.json
      [/<[ \t]+\S+/, "string"],
      // Extraction rules: > name = source
      [/>[ \t]*\w+[ \t]*=/, "annotation"],
      // Quoted strings
      [/"([^"\\]|\\.)*"/, "string"],
      [/'([^'\\]|\\.)*'/, "string"],
      // Numbers (JSON bodies)
      [/-?\d+(\.\d+)?([eE][+-]?\d+)?/, "number"],
      // Booleans / null in JSON bodies
      [/\b(?:true|false|null)\b/, "keyword.constant"],
    ],
    headerValue: [
      // Interpolation stays a variable token inside the value.
      [
        /\{\{[^{}]*\}\}/,
        {
          cases: {
            "@eos": { token: "variable", next: "@pop" },
            "@default": "variable",
          },
        },
      ],
      // Everything else — spaces, words, digits, quotes, `#`, `//` — is
      // one attribute-value run; `@eos` closes the state at line end.
      [
        /[^{}]+/,
        {
          cases: {
            "@eos": { token: "attribute.value", next: "@pop" },
            "@default": "attribute.value",
          },
        },
      ],
      // Lone/unbalanced braces are still value text.
      [
        /\{/,
        {
          cases: {
            "@eos": { token: "attribute.value", next: "@pop" },
            "@default": "attribute.value",
          },
        },
      ],
      [
        /\}/,
        {
          cases: {
            "@eos": { token: "attribute.value", next: "@pop" },
            "@default": "attribute.value",
          },
        },
      ],
    ],
  },
};
