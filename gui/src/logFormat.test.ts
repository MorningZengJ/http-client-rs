import { describe, expect, it } from "vitest";
import { analyzeLogMessage, MAX_FORMAT_CHARS } from "./logFormat";

describe("analyzeLogMessage", () => {
  describe("JSON", () => {
    it("pretty-prints a whole object", () => {
      const result = analyzeLogMessage('{"a":1}');
      expect(result.kind).toBe("json");
      expect(result.prefix).toBe("");
      expect(result.language).toBe("json");
      expect(result.formatted).toBe('{\n  "a": 1\n}');
      expect(result.canToggle).toBe(true);
      expect(result.tooLarge).toBe(false);
    });

    it("pretty-prints a whole array", () => {
      const result = analyzeLogMessage("[1, 2]");
      expect(result.kind).toBe("json");
      expect(result.formatted).toBe("[\n  1,\n  2\n]");
    });

    it("ignores surrounding whitespace", () => {
      expect(analyzeLogMessage('  {"a":1}\n ').kind).toBe("json");
    });

    it("does not treat JSON scalars as JSON", () => {
      expect(analyzeLogMessage("42").kind).toBe("text");
      expect(analyzeLogMessage("true").kind).toBe("text");
      expect(analyzeLogMessage('"hello"').kind).toBe("text");
    });

    it("leaves malformed JSON as text", () => {
      expect(analyzeLogMessage('{"a":1').kind).toBe("text");
    });

    it("extracts a trailing object after a prefix", () => {
      const result = analyzeLogMessage('hello 42 {"a":1}');
      expect(result.kind).toBe("json");
      expect(result.prefix).toBe("hello 42");
      expect(result.formatted).toBe('{\n  "a": 1\n}');
    });

    it("skips invalid brace candidates inside the prefix", () => {
      const result = analyzeLogMessage('x {y} {"a":1}');
      expect(result.kind).toBe("json");
      expect(result.prefix).toBe("x {y}");
    });

    it("does not treat braces inside a URL as candidates", () => {
      const result = analyzeLogMessage('GET https://x/{id}/y {"a":1}');
      expect(result.kind).toBe("json");
      expect(result.prefix).toBe("GET https://x/{id}/y");
    });

    it("does not format a JSON value with trailing text", () => {
      expect(analyzeLogMessage('{"a":1} trailing').kind).toBe("text");
    });

    it("formats the last of two object arguments and keeps the first as prefix", () => {
      const result = analyzeLogMessage('{"a":1} {"b":2}');
      expect(result.kind).toBe("json");
      expect(result.prefix).toBe('{"a":1}');
      expect(result.formatted).toBe('{\n  "b": 2\n}');
    });
  });

  describe("NDJSON", () => {
    it("pretty-prints every record with a blank line between", () => {
      const result = analyzeLogMessage('{"a":1}\n{"b":2}');
      expect(result.kind).toBe("ndjson");
      expect(result.language).toBe("json");
      expect(result.formatted).toBe(
        '{\n  "a": 1\n}\n\n{\n  "b": 2\n}',
      );
    });

    it("ignores blank lines and CRLF", () => {
      const result = analyzeLogMessage('{"a":1}\r\n\r\n{"b":2}\r\n');
      expect(result.kind).toBe("ndjson");
    });

    it("handles array records", () => {
      const result = analyzeLogMessage("[1]\n[2]");
      expect(result.kind).toBe("ndjson");
      expect(result.formatted).toBe("[\n  1\n]\n\n[\n  2\n]");
    });

    it("treats a single record as plain JSON", () => {
      expect(analyzeLogMessage('{"a":1}').kind).toBe("json");
    });

    it("falls back to text when one line is not JSON", () => {
      expect(analyzeLogMessage('{"a":1}\nnot json').kind).toBe("text");
    });

    it("does not mistake pretty-printed JSON for NDJSON", () => {
      expect(analyzeLogMessage('{\n  "a": 1\n}').kind).toBe("json");
    });

    it("does not treat numeric lines as NDJSON", () => {
      expect(analyzeLogMessage("1\n2").kind).toBe("text");
    });
  });

  describe("XML / HTML", () => {
    it("detects XML", () => {
      const result = analyzeLogMessage('<user id="1">x</user>');
      expect(result.kind).toBe("xml");
      expect(result.language).toBe("xml");
      expect(result.formatted).toBe('<user id="1">x</user>');
    });

    it("detects self-closing XML", () => {
      expect(analyzeLogMessage("<root/>").kind).toBe("xml");
    });

    it("detects an XML declaration", () => {
      expect(
        analyzeLogMessage('<?xml version="1.0"?><root/>').kind,
      ).toBe("xml");
    });

    it("detects HTML documents", () => {
      expect(
        analyzeLogMessage("<html><body>x</body></html>").kind,
      ).toBe("html");
      expect(
        analyzeLogMessage(
          "<!DOCTYPE html><html><body>x</body></html>",
        ).kind,
      ).toBe("html");
    });

    it("extracts a trailing element after a prefix", () => {
      const result = analyzeLogMessage("resp <user>1</user>");
      expect(result.kind).toBe("xml");
      expect(result.prefix).toBe("resp");
      expect(result.formatted).toBe("<user>1</user>");
    });

    it("does not treat prose comparisons as markup", () => {
      expect(analyzeLogMessage("a < b and c > d").kind).toBe("text");
    });

    it("does not treat unclosed tags as markup", () => {
      expect(analyzeLogMessage("<not markup").kind).toBe("text");
      expect(analyzeLogMessage("<div>foo").kind).toBe("text");
    });
  });

  describe("form encoding", () => {
    it("splits and decodes percent escapes", () => {
      const result = analyzeLogMessage("a=1&b=hello%20world");
      expect(result.kind).toBe("form");
      expect(result.pairs).toEqual([
        ["a", "1"],
        ["b", "hello world"],
      ]);
    });

    it("decodes plus as space", () => {
      expect(
        analyzeLogMessage("name=Ada+Lovelace&role=admin").pairs,
      ).toEqual([
        ["name", "Ada Lovelace"],
        ["role", "admin"],
      ]);
    });

    it("keeps = inside values", () => {
      expect(analyzeLogMessage("a=1&b=c=d").pairs).toEqual([
        ["a", "1"],
        ["b", "c=d"],
      ]);
    });

    it("allows empty values", () => {
      expect(analyzeLogMessage("a=1&b=").pairs).toEqual([
        ["a", "1"],
        ["b", ""],
      ]);
    });

    it("falls back to the raw component on malformed escapes", () => {
      expect(analyzeLogMessage("a=1&b=%ZZ").pairs).toEqual([
        ["a", "1"],
        ["b", "%ZZ"],
      ]);
    });

    it("decodes percent-encoded keys", () => {
      expect(analyzeLogMessage("%E4%B8%AD=1&b=2").pairs).toEqual([
        ["中", "1"],
        ["b", "2"],
      ]);
    });

    it("does not treat a single pair as a form", () => {
      expect(analyzeLogMessage("a=1").kind).toBe("text");
    });

    it("does not treat a URL query as a form", () => {
      expect(analyzeLogMessage("https://x?a=1&b=2").kind).toBe("text");
    });

    it("does not treat prose with & as a form", () => {
      expect(analyzeLogMessage("Tom & Jerry").kind).toBe("text");
    });

    it("does not treat whitespace-containing text as a form", () => {
      expect(analyzeLogMessage("a=1&b=2 3").kind).toBe("text");
    });
  });

  describe("data URI images", () => {
    it("detects a base64 PNG", () => {
      const src = "data:image/png;base64,iVBORw0KGgo=";
      const result = analyzeLogMessage(src);
      expect(result.kind).toBe("image");
      expect(result.imageSrc).toBe(src);
      expect(result.canToggle).toBe(true);
    });

    it("is case-insensitive", () => {
      const result = analyzeLogMessage("DATA:IMAGE/PNG;BASE64,AAAA");
      expect(result.kind).toBe("image");
      expect(result.imageSrc?.endsWith(";base64,AAAA")).toBe(true);
    });

    it("keeps MIME parameters", () => {
      const result = analyzeLogMessage(
        "data:image/svg+xml;charset=utf-8;base64,AAAA",
      );
      expect(result.kind).toBe("image");
      expect(result.imageSrc).toBe(
        "data:image/svg+xml;charset=utf-8;base64,AAAA",
      );
    });

    it("strips whitespace from the payload", () => {
      const result = analyzeLogMessage("data:image/png;base64,AA AA\nAA");
      expect(result.kind).toBe("image");
      expect(result.imageSrc).toBe("data:image/png;base64,AAAAAA");
    });

    it("ignores non-image data URIs", () => {
      expect(
        analyzeLogMessage("data:text/plain;base64,AAAA").kind,
      ).toBe("text");
    });

    it("requires a payload", () => {
      expect(analyzeLogMessage("data:image/png;base64,").kind).toBe("text");
    });
  });

  describe("toggle contract", () => {
    it("is enabled for every formatted kind", () => {
      const messages = [
        '{"a":1}',
        '{"a":1}\n{"b":2}',
        "<root/>",
        "<html></html>",
        "a=1&b=2",
        "data:image/png;base64,AAAA",
      ];
      for (const message of messages) {
        expect(analyzeLogMessage(message).canToggle).toBe(true);
      }
    });

    it("is disabled for text", () => {
      expect(analyzeLogMessage("hello").canToggle).toBe(false);
    });
  });

  describe("guards", () => {
    it("treats empty messages as text", () => {
      expect(analyzeLogMessage("").kind).toBe("text");
      expect(analyzeLogMessage("   ").kind).toBe("text");
    });

    it("shows oversized messages raw with a flag", () => {
      const huge = `{"a":"${"x".repeat(MAX_FORMAT_CHARS)}"}`;
      const result = analyzeLogMessage(huge);
      expect(result.kind).toBe("text");
      expect(result.tooLarge).toBe(true);
      expect(result.canToggle).toBe(false);
      expect(result.formatted).toBe("");
    });

    it("keeps plain multi-line text as text", () => {
      expect(analyzeLogMessage("line1\nline2").kind).toBe("text");
    });
  });
});
