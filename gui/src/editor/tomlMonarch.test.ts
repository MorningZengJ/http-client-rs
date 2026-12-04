import { describe, expect, it } from "vitest";
import { compile } from "monaco-editor/editor/standalone/common/monarch/monarchCompile";
import { MonarchTokenizer } from "monaco-editor/editor/standalone/common/monarch/monarchLexer";
import { tomlMonarchTokenizer } from "./tomlMonarch";

const noopDisposable = { dispose() {} };
const configurationService = {
  getValue: () => 20000,
  onDidChangeConfiguration: () => noopDisposable,
};

function createLexer() {
  return new MonarchTokenizer(
    {},
    {},
    "toml",
    compile("toml", tomlMonarchTokenizer),
    configurationService,
  );
}

type Lexer = ReturnType<typeof createLexer>;

function tokensOf(lexer: Lexer, line: string) {
  return lexer
    .tokenize(line, true, lexer.getInitialState())
    .tokens.filter((token) => token.type !== "")
    .map((token) => [token.offset, token.type] as const);
}

describe("tomlMonarchTokenizer", () => {
  it("compiles under Monaco's Monarch compiler", () => {
    expect(() => compile("toml", tomlMonarchTokenizer)).not.toThrow();
  });

  it("highlights tables and array-of-tables", () => {
    const lexer = createLexer();
    expect(tokensOf(lexer, "[rules.headers]")).toEqual([[0, "metatag.toml"]]);
    expect(tokensOf(lexer, "[[rules]]")).toEqual([[0, "metatag.toml"]]);
  });

  it("highlights hyphenated header keys, delimiters and values", () => {
    const lexer = createLexer();
    expect(tokensOf(lexer, 'X-Client = "httpc"')).toEqual([
      [0, "key.toml"],
      [9, "delimiter.toml"],
      [11, "string.toml"],
    ]);
    expect(tokensOf(lexer, "override = true")).toEqual([
      [0, "key.toml"],
      [9, "delimiter.toml"],
      [11, "keyword.constant.toml"],
    ]);
  });

  it("highlights method arrays", () => {
    const lexer = createLexer();
    expect(tokensOf(lexer, 'method = ["POST", "PUT"]')).toEqual([
      [0, "key.toml"],
      [7, "delimiter.toml"],
      [9, "punctuation.bracket.toml"],
      [10, "string.toml"],
      [16, "punctuation.bracket.toml"],
      [18, "string.toml"],
      [23, "punctuation.bracket.toml"],
    ]);
  });

  it("treats a full-line hash as a comment", () => {
    const lexer = createLexer();
    expect(tokensOf(lexer, '# [[rules]] "x" = true')).toEqual([[0, "comment.toml"]]);
  });
});
