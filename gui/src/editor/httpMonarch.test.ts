import { describe, expect, it } from "vitest";
import { compile } from "monaco-editor/editor/standalone/common/monarch/monarchCompile";
import { MonarchTokenizer } from "monaco-editor/editor/standalone/common/monarch/monarchLexer";
import { httpMonarchTokenizer } from "./httpMonarch";

const noopDisposable = { dispose() {} };
const configurationService = {
  getValue: () => 20000,
  onDidChangeConfiguration: () => noopDisposable,
};

function createLexer() {
  return new MonarchTokenizer(
    {},
    {},
    "http",
    compile("http", httpMonarchTokenizer),
    configurationService,
  );
}

type Lexer = ReturnType<typeof createLexer>;

function tokensOf(lexer: Lexer, line: string) {
  return lexer
    .tokenize(line, true, lexer.getInitialState())
    .tokens.map((token) => [token.offset, token.type] as const);
}

describe("httpMonarchTokenizer", () => {
  it("compiles under Monaco's Monarch compiler", () => {
    expect(() => compile("http", httpMonarchTokenizer)).not.toThrow();
  });

  it("declares the header value state and enters it from the root", () => {
    expect(httpMonarchTokenizer.tokenizer.headerValue).toBeDefined();
    expect(httpMonarchTokenizer.tokenizer.headerValue.length).toBeGreaterThan(0);

    const actions = httpMonarchTokenizer.tokenizer.root.map((rule) =>
      Array.isArray(rule) ? rule[1] : rule.action,
    );
    const pushesHeaderValue = actions.some(
      (action) =>
        action !== null &&
        typeof action === "object" &&
        !Array.isArray(action) &&
        action.next === "@headerValue",
    );
    expect(pushesHeaderValue).toBe(true);
  });

  it("emits one attribute.value token for the whole header value", () => {
    const lexer = createLexer();
    expect(tokensOf(lexer, "Content-Type: application/json")).toEqual([
      [0, "attribute.name.http"],
      [13, "attribute.value.http"],
    ]);
    // `#`, spaces and digits inside the value are not comment/number tokens.
    expect(tokensOf(lexer, "Cookie: a#b 123")).toEqual([
      [0, "attribute.name.http"],
      [7, "attribute.value.http"],
    ]);
  });

  it("keeps variables highlighted inside the value", () => {
    const lexer = createLexer();
    expect(tokensOf(lexer, "Cookie: {{A}} //x")).toEqual([
      [0, "attribute.name.http"],
      [7, "attribute.value.http"],
      [8, "variable.http"],
      [13, "attribute.value.http"],
    ]);
    expect(tokensOf(lexer, "Cookie: x {{A}}")).toEqual([
      [0, "attribute.name.http"],
      [7, "attribute.value.http"],
      [10, "variable.http"],
    ]);
  });

  it("does not treat JSON lines, bare URLs or methods as headers", () => {
    const lexer = createLexer();
    expect(tokensOf(lexer, '"key": 1').some(([, type]) => type.startsWith("attribute."))).toBe(
      false,
    );
    expect(
      tokensOf(lexer, "https://example.com").some(([, type]) => type === "attribute.name.http"),
    ).toBe(false);
    expect(tokensOf(lexer, "GET /path")[0]).toEqual([0, "keyword.http"]);
  });

  it("pops the value state at the end of the header line", () => {
    const lexer = createLexer();
    for (const header of ["Cookie: x", "Cookie: {{A}}"]) {
      const first = lexer.tokenize(header, true, lexer.getInitialState());
      const next = lexer.tokenize("### next", true, first.endState);
      expect(next.tokens[0]?.type).toBe("separator.http");
    }
  });

  it("keeps handler script internals out of .http tokens", () => {
    const lexer = createLexer();
    const first = lexer.tokenize("> {%", true, lexer.getInitialState());
    expect(first.tokens[0]?.type).toBe("annotation.http");

    const body = lexer.tokenize("client.log('{{x}} # y');", true, first.endState);
    expect(body.tokens.length).toBeGreaterThan(0);
    expect(body.tokens.every((token) => token.type === "source.js.http")).toBe(true);

    const close = lexer.tokenize("%}", true, body.endState);
    expect(close.tokens[0]?.type).toBe("annotation.http");
    const next = lexer.tokenize("### next", true, close.endState);
    expect(next.tokens[0]?.type).toBe("separator.http");
  });
});
