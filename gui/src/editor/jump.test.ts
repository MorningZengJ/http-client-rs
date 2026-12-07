import { describe, expect, it } from "vitest";
import {
  isResponseReferenceLine,
  tokenAt,
  tokensInLine,
  variableTokenAt,
  variableTokensInLine,
} from "./jump";

describe("variableTokensInLine", () => {
  it("finds variables inside quoted values in every headers format", () => {
    const cases = [
      ['    "Authorization": "Bearer {{token}}",', "token"],
      ['  X-Client: "{{client}}"', "client"],
      ["Authorization = 'Bearer {{token}}'", "token"],
    ] as const;
    for (const [line, name] of cases) {
      const tokens = variableTokensInLine(line);
      expect(tokens).toHaveLength(1);
      expect(tokens[0]).toMatchObject({ kind: "variable", name });
      expect(line.slice(tokens[0].start, tokens[0].end)).toBe(`{{${name}}}`);
    }
  });

  it("skips dynamic and empty placeholders", () => {
    expect(variableTokensInLine("{{$uuid}} {{ $timestamp }} {{}}")).toEqual([]);
  });

  it("never treats .http file refs as variables", () => {
    expect(variableTokensInLine(">> out.json")).toEqual([]);
    expect(variableTokensInLine("< ./body.json")).toEqual([]);
  });
});

describe("variableTokenAt", () => {
  const line = "  Authorization: Bearer {{token}}";

  it("returns the token inside its span", () => {
    expect(variableTokenAt(line, line.indexOf("token"))?.name).toBe("token");
  });

  it("returns null outside the span", () => {
    expect(variableTokenAt(line, line.indexOf("Bearer"))).toBeNull();
  });
});

describe("isResponseReferenceLine", () => {
  it("recognises only <> response references", () => {
    expect(isResponseReferenceLine("<> 2026-11-27T120000.200.json")).toBe(true);
    expect(isResponseReferenceLine("  <> out.json")).toBe(true);
    expect(isResponseReferenceLine(">> out.json")).toBe(false);
    expect(isResponseReferenceLine(">>! out.json")).toBe(false);
    expect(isResponseReferenceLine("< ./body.json")).toBe(false);
    expect(isResponseReferenceLine("<>\n")).toBe(false);
    expect(isResponseReferenceLine("<>x.json")).toBe(false);
    expect(isResponseReferenceLine("body <> x.json")).toBe(false);
  });

  it("agrees with the jump token for the same line", () => {
    const line = "  <>  2026-11-27T120000.200.json";
    const token = tokenAt(line, line.indexOf("2026"));
    expect(token).toMatchObject({ kind: "fileRef" });
    expect(isResponseReferenceLine(line)).toBe(true);
    expect(tokensInLine(line)).toHaveLength(1);
  });
});

describe("common block file references", () => {
  it("links = helper.js and ignores inline ={% blocks", () => {
    const line = "= scripts/helper.js";
    expect(tokenAt(line, line.indexOf("helper"))).toMatchObject({
      kind: "fileRef",
      ref: "scripts/helper.js",
    });
    expect(tokensInLine("={%")).toEqual([]);
  });
});
