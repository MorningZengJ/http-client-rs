import { describe, expect, it } from "vitest";
import { mergeImportEnvironment } from "./envFile";

describe("mergeImportEnvironment", () => {
  it("creates a new environment file", () => {
    const result = mergeImportEnvironment(null, "Demo", {
      baseUrl: "https://api.test",
    });
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(JSON.parse(result.text)).toEqual({
      Demo: { baseUrl: "https://api.test" },
    });
    expect(result.text.endsWith("\n")).toBe(true);
  });

  it("merges into the target environment and preserves others", () => {
    const existing = JSON.stringify({
      dev: { host: "https://dev.test", token: "old" },
      prod: { host: "https://prod.test" },
    });
    const result = mergeImportEnvironment(existing, "dev", {
      token: "new",
      apiKey: "k",
    });
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(JSON.parse(result.text)).toEqual({
      dev: {
        host: "https://dev.test",
        token: "new",
        apiKey: "k",
      },
      prod: { host: "https://prod.test" },
    });
  });

  it("adds a new environment without touching existing ones", () => {
    const result = mergeImportEnvironment(
      JSON.stringify({ dev: { host: "https://dev.test" } }),
      "imported",
      { a: "1" },
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(JSON.parse(result.text)).toEqual({
      dev: { host: "https://dev.test" },
      imported: { a: "1" },
    });
  });

  it("refuses to overwrite invalid JSON", () => {
    const result = mergeImportEnvironment("{not json", "dev", { a: "1" });
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.reason).toBe("invalidJson");
  });

  it("rejects non-object documents and environments", () => {
    const doc = mergeImportEnvironment("[]", "dev", { a: "1" });
    expect(doc.ok).toBe(false);
    if (!doc.ok) expect(doc.reason).toBe("invalidDocument");

    const env = mergeImportEnvironment(
      JSON.stringify({ dev: "not an object" }),
      "dev",
      { a: "1" },
    );
    expect(env.ok).toBe(false);
    if (!env.ok) expect(env.reason).toBe("invalidEnvironment");
  });
});
