/**
 * Monaco 0.57 ships the JSON tokenizer used by its JSON language
 * feature without a declaration file. `editor/logColorize.ts` imports
 * it to register JSON highlighting on first open (the language feature
 * itself registers it lazily, only once a JSON model exists).
 */
declare module "monaco-editor/languages/features/json/tokenization" {
  import type { languages } from "monaco-editor";

  export function createTokenizationSupport(
    supportComments: boolean,
  ): languages.TokensProvider;
}
