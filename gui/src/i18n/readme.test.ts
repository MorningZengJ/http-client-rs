import fs from "node:fs";
import { describe, expect, it } from "vitest";

const root = new URL("../../../", import.meta.url);
const BASE = "README.md";

/** Structure-only signature: heading levels + code-fence count. */
function structure(path: URL): { headings: number[]; fences: number } {
  const text = fs.readFileSync(path, "utf8");
  const headings = [...text.matchAll(/^(#{1,6})\s+/gm)].map(
    (match) => match[1].length,
  );
  const fences = (text.match(/^```/gm) ?? []).length;
  return { headings, fences };
}

describe("README translations", () => {
  it("mirror the English structure", () => {
    const base = structure(new URL(BASE, root));
    const translations = fs
      .readdirSync(root)
      .filter((name) => /^README\.[A-Za-z0-9-]+\.md$/.test(name));
    expect(translations.length).toBeGreaterThan(0);
    for (const name of translations) {
      const translated = structure(new URL(name, root));
      expect(translated.headings, name).toEqual(base.headings);
      expect(translated.fences, name).toEqual(base.fences);
    }
  });
});
