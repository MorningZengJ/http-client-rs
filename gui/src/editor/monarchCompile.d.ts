declare module "monaco-editor/editor/standalone/common/monarch/monarchCompile" {
  import type { IMonarchLanguage } from "monaco-editor";

  /** Compile a Monarch language definition; throws on invalid rules. */
  export function compile(
    languageId: string,
    json: IMonarchLanguage,
  ): unknown;
}

declare module "monaco-editor/editor/standalone/common/monarch/monarchLexer" {
  export interface MonarchToken {
    offset: number;
    type: string;
    language: string;
  }

  export interface MonarchTokenizationResult {
    tokens: MonarchToken[];
    endState: unknown;
  }

  /**
   * The standalone Monarch tokenizer. Tests drive the classic `tokenize`
   * path with stub services; no DOM or editor instance is needed.
   */
  export class MonarchTokenizer {
    constructor(
      languageService: unknown,
      standaloneThemeService: unknown,
      languageId: string,
      lexer: unknown,
      configurationService: unknown,
    );
    getInitialState(): unknown;
    tokenize(
      line: string,
      hasEOL: boolean,
      lineState: unknown,
    ): MonarchTokenizationResult;
  }
}
