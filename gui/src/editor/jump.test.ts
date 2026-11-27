import { describe, expect, it } from "vitest";
import { isResponseReferenceLine, tokenAt, tokensInLine } from "./jump";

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
