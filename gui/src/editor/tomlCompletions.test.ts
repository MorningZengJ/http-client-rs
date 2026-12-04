import { describe, expect, it } from "vitest";
import { tomlCompletionContext, tomlCompletionsAt } from "./tomlCompletions";

function labels(text: string, line: number, column: number): string[] {
  return tomlCompletionsAt(text, line, column).map((item) => item.label);
}

describe("tomlCompletionContext", () => {
  it("tracks the table above the cursor", () => {
    expect(tomlCompletionContext("", 0, 0).table).toBe("root");
    expect(tomlCompletionContext("[[rules]]\n", 1, 0).table).toBe("rule");
    expect(tomlCompletionContext("[[rules]]\n[rules.headers]\n", 2, 0).table).toBe("ruleHeaders");
    expect(tomlCompletionContext("[headers]\n", 1, 0).table).toBe("headers");
    expect(tomlCompletionContext("[other]\n", 1, 0).table).toBe("other");
  });

  it("detects key/value state and unclosed arrays", () => {
    expect(tomlCompletionContext("method = ", 0, 9).valueKey).toBe("method");
    const array = tomlCompletionContext('method = ["PO', 0, 13);
    expect(array.inArray).toBe(true);
    expect(array.quote).toBe('"');
    expect(array.afterEquals).toBe(true);
  });
});

describe("tomlCompletionsAt", () => {
  it("offers table headers at the root", () => {
    expect(labels("", 0, 0)).toEqual(["[headers]", "[[rules]]", "[rules.headers]"]);
    expect(labels("[r", 0, 2)).toEqual(["[[rules]]", "[rules.headers]"]);
    expect(labels("he", 0, 2)).toEqual(["[headers]"]);
  });

  it("offers rule keys inside a rule", () => {
    expect(labels("[[rules]]\n", 1, 0)).toEqual(["method", "url", "override", "[rules.headers]"]);
  });

  it("offers common header names inside header tables", () => {
    const inline = labels("[[rules]]\n[rules.headers]\nCon", 2, 3);
    expect(inline).toEqual(["Connection", "Content-Encoding", "Content-Length", "Content-Type"]);
    expect(labels("[headers]\nContent-T", 1, 9)).toEqual(["Content-Type"]);
  });

  it("offers methods and booleans as values", () => {
    expect(labels("[[rules]]\nmethod = ", 1, 9)).toEqual([
      "GET",
      "POST",
      "PUT",
      "DELETE",
      "PATCH",
      "HEAD",
      "OPTIONS",
      "TRACE",
      "PURGE",
    ]);
    expect(labels('[[rules]]\nmethod = ["PO', 1, 13)).toEqual(["POST"]);
    expect(labels("[[rules]]\noverride = ", 1, 11)).toEqual(["true", "false"]);
  });

  it("does not suggest values for header names", () => {
    expect(labels("[headers]\nContent-Type = ", 1, 15)).toEqual([]);
  });
});
