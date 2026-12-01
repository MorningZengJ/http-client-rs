import { monaco } from "./setup";
import { foldingRangesFor } from "./httpFolding";
import { httpMonarchTokenizer } from "./httpMonarch";
import { ensureDefaultHttpTheme } from "./httpThemeRuntime";

const LANGUAGE_ID = "http";

let registered = false;

/**
 * Register the `.http` language: Monarch tokenizer, language
 * configuration, folding, and the built-in `httpc-dark` theme.
 * User color overrides are applied later through `applyHttpTheme`.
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

  // Header values are one `attribute.value` token; see httpMonarch.ts.
  monaco.languages.setMonarchTokensProvider(LANGUAGE_ID, httpMonarchTokenizer);

  // Theme defaults live in httpTheme.ts; saved overrides are applied by
  // `applyHttpTheme` at startup and after Settings saves. This call must
  // not overwrite colors that were applied before a late registration.
  ensureDefaultHttpTheme();
}

export { LANGUAGE_ID };
