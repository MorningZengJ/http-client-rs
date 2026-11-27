import { describe, expect, it } from "vitest";
import { isPathWithin, normalizePath, samePath } from "./path";

describe("normalizePath", () => {
  it("normalizes separators and trailing slashes", () => {
    expect(normalizePath("C:\\ws\\sub\\a.http")).toBe("c:/ws/sub/a.http");
    expect(normalizePath("C:/ws/")).toBe("c:/ws");
    expect(normalizePath("C:/")).toBe("c:");
    expect(normalizePath("/tmp/ws/")).toBe("/tmp/ws");
    expect(normalizePath("/")).toBe("/");
  });

  it("strips the Windows verbatim prefix", () => {
    expect(normalizePath("\\\\?\\C:\\ws\\a.http")).toBe("c:/ws/a.http");
    expect(normalizePath("\\\\?\\UNC\\server\\share\\a.http")).toBe(
      "//server/share/a.http",
    );
  });
});

describe("samePath", () => {
  it("is case-insensitive for Windows paths", () => {
    expect(samePath("C:\\WS\\a.http", "c:/ws/a.http")).toBe(true);
  });

  it("keeps POSIX paths case-sensitive", () => {
    expect(samePath("/tmp/WS", "/tmp/ws")).toBe(false);
  });
});

describe("isPathWithin", () => {
  it("accepts equal paths", () => {
    expect(isPathWithin("C:\\ws\\a.http", "C:/ws/a.http")).toBe(true);
  });

  it("checks component boundaries", () => {
    expect(isPathWithin("C:/ws/a.http", "C:/ws")).toBe(true);
    expect(isPathWithin("C:/ws", "C:/ws")).toBe(true);
    expect(isPathWithin("C:/workspace/a.http", "C:/ws")).toBe(false);
    expect(isPathWithin("C:/ws2/a.http", "C:/ws")).toBe(false);
  });

  it("treats every absolute POSIX path as inside /", () => {
    expect(isPathWithin("/tmp/a.http", "/")).toBe(true);
    expect(isPathWithin("/", "/")).toBe(true);
  });
});
