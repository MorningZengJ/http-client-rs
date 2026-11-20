import { monaco } from "./setup";

const LANGUAGE_ID = "http";

let registered = false;

/**
 * Register the `.http` language: Monarch tokenizer + basic language
 * configuration (comments, brackets, auto-closing pairs).
 */
export function registerHttpLanguage(): void {
  if (registered) return;
  registered = true;

  monaco.languages.register({ id: LANGUAGE_ID });

  monaco.languages.setLanguageConfiguration(LANGUAGE_ID, {
    comments: { lineComment: "#" },
    brackets: [
      ["{", "}"],
      ["[", "]"],
      ["(", ")"],
    ],
    autoClosingPairs: [
      { open: "{", close: "}" },
      { open: "[", close: "]" },
      { open: "(", close: ")" },
      { open: '"', close: '"', notIn: ["string"] },
      { open: "{{", close: "}}" },
    ],
    surroundingPairs: [
      { open: "{", close: "}" },
      { open: "[", close: "]" },
      { open: "(", close: ")" },
      { open: '"', close: '"' },
    ],
  });

  monaco.languages.setMonarchTokensProvider(LANGUAGE_ID, {
    defaultToken: "",
    tokenizer: {
      root: [
        // `###` request separator (before the `#` comment rule).
        [/###.*$/, "separator"],
        [/#.*$/, "comment"],
        [/\/\/.*$/, "comment"],
        // Response-save directives: >> path / >>! path
        [/>>[!]?[^\n]*/, "annotation"],
        // Variable placeholders
        [/\{\{[^{}]*\}\}/, "variable"],
        // HTTP methods (word-bounded so URLs never match)
        [
          /\b(?:GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS|TRACE|PURGE)\b/,
          "keyword",
        ],
        // File body references: < ./file.json
        [/<[ \t]+\S+/, "string"],
        // Header names: token followed by a colon on the same line
        [/[A-Za-z][A-Za-z0-9-]*(?=:)/, "attribute.name"],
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
    },
  } as monaco.languages.IMonarchLanguage);

  monaco.editor.defineTheme("httpc-dark", {
    base: "vs-dark",
    inherit: true,
    rules: [
      { token: "separator", foreground: "4EC9B0", fontStyle: "bold" },
      { token: "annotation", foreground: "C586C0" },
      { token: "variable", foreground: "9CDCFE" },
      { token: "attribute.name", foreground: "D7BA7D" },
    ],
    colors: {
      "editor.background": "#1E1E1E",
    },
  });
}

export { LANGUAGE_ID };
