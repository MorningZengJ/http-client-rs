import { monaco } from "./setup";
import { foldingRangesFor } from "./httpFolding";

const LANGUAGE_ID = "http";

let registered = false;

/**
 * Register the `.http` language: Monarch tokenizer, language
 * configuration, and the `httpc-dark` theme derived from the App.css
 * palette (lamp amber for separators and variables, quiet greys for
 * structure, blue for methods).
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

  // Fold runs of `<>` response references as Imports-kind ranges so
  // `foldingImportsByDefault` collapses them when the file opens.
  monaco.languages.registerFoldingRangeProvider(LANGUAGE_ID, {
    provideFoldingRanges: (model) =>
      foldingRangesFor(model.getValue()).map((range) => ({
        ...range,
        kind: monaco.languages.FoldingRangeKind.Imports,
      })),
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
        // Response references: <> path (auto-saved body markers)
        [/<>[ \t]+\S+[^\n]*/, "annotation"],
        // Variable placeholders
        [/\{\{[^{}]*\}\}/, "variable"],
        // HTTP methods (word-bounded so URLs never match)
        [
          /\b(?:GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS|TRACE|PURGE)\b/,
          "keyword",
        ],
        // File body references: < ./file.json
        [/<[ \t]+\S+/, "string"],
        // Header names (consume the colon — Monarch lookaheads are
        // unreliable; the colon reads as part of the label).
        [/[A-Za-z][A-Za-z0-9-]*:/, "attribute.name"],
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
    // Not inheriting: with `inherit: true` the base theme's rules win
    // for standard token names (string/number/…), which would ignore
    // the palette. Every token we emit is listed below; the rest fall
    // back to the foreground color.
    base: "vs-dark",
    inherit: false,
    rules: [
      // separator: ### in lamp amber — ties the editor to the brand
      { token: "separator", foreground: "F2A93B", fontStyle: "bold" },
      { token: "comment", foreground: "5F6675", fontStyle: "italic" },
      { token: "keyword", foreground: "6BA3F7", fontStyle: "bold" },
      { token: "variable", foreground: "F2A93B" },
      { token: "annotation", foreground: "A78BFA" },
      { token: "attribute.name", foreground: "8B93A3" },
      { token: "string", foreground: "5BD69A" },
      { token: "number", foreground: "FF9F43" },
      { token: "keyword.constant", foreground: "FF9F43" },
    ],
    colors: {
      "editor.background": "#0E1116",
      "editor.foreground": "#E7E9EE",
      "editor.lineHighlightBackground": "#161B24",
      "editorLineNumber.foreground": "#3A4254",
      "editorLineNumber.activeForeground": "#8B93A3",
      "editorCursor.foreground": "#F2A93B",
      "editor.selectionBackground": "#2A3548",
      "editor.inactiveSelectionBackground": "#1E2633",
      "editorIndentGuide.background1": "#1E242F",
      "editorIndentGuide.activeBackground1": "#2A3140",
      "editorWidget.background": "#1A1F29",
      "editorWidget.border": "#262C38",
      "editorSuggestWidget.background": "#1A1F29",
      "editorSuggestWidget.border": "#262C38",
      "editorSuggestWidget.selectedBackground": "#2A3140",
      "input.background": "#13171E",
      "input.border": "#262C38",
      "focusBorder": "#F2A93B",
      "scrollbarSlider.background": "#2A314066",
      "scrollbarSlider.hoverBackground": "#3A4254AA",
      "scrollbarSlider.activeBackground": "#3A4254DD",
    },
  });
}

export { LANGUAGE_ID };

