import { configureMonacoYaml } from "monaco-yaml";
import { isHeadersPath } from "./fileLanguage";
import { HEADERS_SCHEMA, HEADERS_SCHEMA_URI } from "./headersSchema";
import {
  encodeSemanticTokens,
  headerKeyRangesFromToml,
  headerKeyRangesFromYamlOrJson,
} from "./headersSemanticRanges";
import { monaco } from "./setup";
import { tomlCompletionsAt, type TomlSuggestionKind } from "./tomlCompletions";
import { tomlMonarchTokenizer } from "./tomlMonarch";

const TOML_LANGUAGE_ID = "toml";

let registered = false;

/**
 * Editor tooling for directory header-rule files:
 *
 * - `.headers.json` uses Monaco's official JSON language service with
 *   the rule schema (completion, validation, hover).
 * - `.headers.yml/.yaml` use monaco-yaml with the same schema.
 * - `.headers.toml` gets a small custom language + completion provider,
 *   because Monaco ships no TOML and the INI grammar cannot tokenize
 *   hyphenated header names.
 * - A semantic token provider marks common header names differently
 *   from custom ones in all three formats.
 *
 * Idempotent, like `registerHttpLanguage`; called once from the editor
 * chunk before the first model is created.
 */
export function registerHeadersTooling(): void {
  if (registered) return;
  registered = true;

  registerJsonSchema();
  registerYamlSchema();
  registerTomlLanguage();
  registerSemanticHighlighting();
}

function registerJsonSchema(): void {
  const defaults = monaco.json.jsonDefaults;
  // `setDiagnosticsOptions` replaces the whole object; keep any existing
  // schemas a caller may have configured.
  defaults.setDiagnosticsOptions({
    ...defaults.diagnosticsOptions,
    validate: true,
    schemas: [
      ...(defaults.diagnosticsOptions.schemas ?? []).filter(
        (schema) => schema.uri !== HEADERS_SCHEMA_URI,
      ),
      { uri: HEADERS_SCHEMA_URI, fileMatch: ["**/.headers.json"], schema: HEADERS_SCHEMA },
    ],
  });
}

function registerYamlSchema(): void {
  configureMonacoYaml(monaco, {
    enableSchemaRequest: false,
    // The app formats YAML through its own action (currently "none");
    // do not let the language service take that over.
    format: { enable: false },
    validate: true,
    hover: true,
    completion: true,
    schemas: [
      {
        uri: HEADERS_SCHEMA_URI,
        fileMatch: ["**/.headers.yml", "**/.headers.yaml"],
        schema: HEADERS_SCHEMA,
      },
    ],
  });
}

function completionKind(kind: TomlSuggestionKind): monaco.languages.CompletionItemKind {
  switch (kind) {
    case "table":
      return monaco.languages.CompletionItemKind.Module;
    case "keyword":
      return monaco.languages.CompletionItemKind.Keyword;
    case "property":
      return monaco.languages.CompletionItemKind.Property;
  }
}

function registerTomlLanguage(): void {
  monaco.languages.register({
    id: TOML_LANGUAGE_ID,
    aliases: ["TOML", "toml"],
    extensions: [".toml"],
    mimetypes: ["text/x-toml"],
  });

  monaco.languages.setLanguageConfiguration(TOML_LANGUAGE_ID, {
    comments: { lineComment: "#" },
    brackets: [
      ["[", "]"],
      ["{", "}"],
      ["(", ")"],
    ],
    autoClosingPairs: [
      { open: "[", close: "]" },
      { open: "{", close: "}" },
      { open: "(", close: ")" },
      { open: '"', close: '"', notIn: ["string"] },
      { open: "'", close: "'", notIn: ["string"] },
    ],
    surroundingPairs: [
      { open: "[", close: "]" },
      { open: "{", close: "}" },
      { open: "(", close: ")" },
      { open: '"', close: '"' },
      { open: "'", close: "'" },
    ],
  });

  monaco.languages.setMonarchTokensProvider(TOML_LANGUAGE_ID, tomlMonarchTokenizer);

  monaco.languages.registerCompletionItemProvider(TOML_LANGUAGE_ID, {
    triggerCharacters: ["[", "]", ".", "=", " ", '"', "'", "-"],
    provideCompletionItems(model, position) {
      if (!isHeadersPath(model.uri.path)) return { suggestions: [] };
      const items = tomlCompletionsAt(
        model.getValue(),
        position.lineNumber - 1,
        position.column - 1,
      );
      return {
        suggestions: items.map((item) => ({
          label: item.label,
          kind: completionKind(item.kind),
          insertText: item.insertText,
          detail: item.detail,
          range: {
            startLineNumber: position.lineNumber,
            endLineNumber: position.lineNumber,
            startColumn: item.replaceStart + 1,
            endColumn: item.replaceEnd + 1,
          },
        })),
      };
    },
  });
}

const HEADER_SEMANTIC_LEGEND: monaco.languages.SemanticTokensLegend = {
  tokenTypes: ["knownHeader", "customHeader"],
  tokenModifiers: [],
};

function registerSemanticHighlighting(): void {
  monaco.languages.registerDocumentSemanticTokensProvider(["yaml", "json", TOML_LANGUAGE_ID], {
    getLegend: () => HEADER_SEMANTIC_LEGEND,
    provideDocumentSemanticTokens(model) {
      // Cheap guard: every YAML/JSON model reaches this provider.
      if (!isHeadersPath(model.uri.path)) return { data: new Uint32Array() };
      const text = model.getValue();
      const ranges =
        model.getLanguageId() === TOML_LANGUAGE_ID
          ? headerKeyRangesFromToml(text)
          : headerKeyRangesFromYamlOrJson(text);
      return { data: encodeSemanticTokens(text, ranges) };
    },
    releaseDocumentSemanticTokens() {
      // Monaco owns the returned buffers; nothing to release.
    },
  });
}
