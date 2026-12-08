import { beforeEach, describe, expect, it, vi } from "vitest";

import {
  findExistingHeadersFile,
  joinPath,
  normalizeNewFileName,
  resolveNewFilePath,
  templateForNewFile,
} from "./newFile";

const { readFileMock } = vi.hoisted(() => ({ readFileMock: vi.fn() }));

vi.mock("../../api", () => ({ api: { readFile: readFileMock } }));

beforeEach(() => {
  readFileMock.mockReset();
});

describe("joinPath", () => {
  it("keeps the directory's separator and does not double it", () => {
    expect(joinPath("C:\\ws", "a.http")).toBe("C:\\ws\\a.http");
    expect(joinPath("C:\\ws\\", "a.http")).toBe("C:\\ws\\a.http");
    expect(joinPath("/home/ws", "a.http")).toBe("/home/ws/a.http");
    expect(joinPath("/home/ws/", "a.http")).toBe("/home/ws/a.http");
  });
});

describe("normalizeNewFileName", () => {
  it("appends the canonical extension per kind", () => {
    expect(normalizeNewFileName("http", "api")).toBe("api.http");
    expect(normalizeNewFileName("http", "api.rest")).toBe("api.rest");
    expect(normalizeNewFileName("env", "dev")).toBe("dev.json");
    expect(normalizeNewFileName("env", "dev.JSON")).toBe("dev.JSON");
  });

  it("normalizes header-rule names to the fixed base name", () => {
    expect(normalizeNewFileName("headers", ".headers.toml")).toBe(".headers.toml");
    expect(normalizeNewFileName("headers", ".HEADERS.JSON")).toBe(".headers.json");
    expect(normalizeNewFileName("headers", "anything")).toBe(".headers.yml");
  });

  it("normalizes interceptor names and preserves a given script extension", () => {
    expect(normalizeNewFileName("interceptor", "auth")).toBe("auth.interceptor.js");
    expect(normalizeNewFileName("interceptor", "auth.js")).toBe("auth.interceptor.js");
    expect(normalizeNewFileName("interceptor", "auth.ts")).toBe("auth.interceptor.ts");
    expect(normalizeNewFileName("interceptor", "auth.JS")).toBe("auth.interceptor.js");
    expect(normalizeNewFileName("interceptor", "auth.interceptor.ts")).toBe("auth.interceptor.ts");
    expect(normalizeNewFileName("interceptor", "a.b.ts")).toBe("a.b.interceptor.ts");
  });
});

describe("resolveNewFilePath", () => {
  it("rejects empty names and path traversal segments", () => {
    expect(resolveNewFilePath("http", "/ws", "   ")).toEqual({ error: expect.any(String) });
    expect(resolveNewFilePath("http", "/ws", "a/../b")).toEqual({ error: expect.any(String) });
    expect(resolveNewFilePath("http", "/ws", "a//b")).toEqual({ error: expect.any(String) });
    expect(resolveNewFilePath("http", "/ws", "./a")).toEqual({ error: expect.any(String) });
    expect(resolveNewFilePath("http", "/ws", "a/")).toEqual({ error: expect.any(String) });
  });

  it("creates nested directories and normalizes the final name", () => {
    expect(resolveNewFilePath("http", "C:\\ws", "sub/dir/api")).toEqual({
      path: "C:\\ws\\sub\\dir\\api.http",
    });
    expect(resolveNewFilePath("headers", "/ws", ".headers.json")).toEqual({
      path: "/ws/.headers.json",
    });
  });
});

describe("templateForNewFile", () => {
  it("returns a starter buffer for every kind", () => {
    expect(templateForNewFile("http", "/ws/a.http")).toContain("### New request");
    expect(templateForNewFile("env", "/ws/dev.json")).toContain('"dev"');
    expect(templateForNewFile("headers", "/ws/.headers.json")).toContain('"X-Client"');
    expect(templateForNewFile("headers", "/ws/.headers.yml")).toContain("X-Client");
    expect(templateForNewFile("interceptor", "/ws/auth.interceptor.js").length).toBeGreaterThan(0);
    expect(templateForNewFile("interceptor", "/ws/auth.interceptor.ts").length).toBeGreaterThan(0);
  });
});

describe("findExistingHeadersFile", () => {
  it("returns the first present candidate in lookup order", async () => {
    readFileMock.mockImplementation(async (path: string) =>
      path.endsWith(".headers.yml") ? "headers: {}" : null,
    );
    await expect(findExistingHeadersFile("/ws", "/ws/new.http")).resolves.toBe("/ws/.headers.yml");
  });

  it("skips the file about to be created", async () => {
    readFileMock.mockImplementation(async (path: string) =>
      path.endsWith(".headers.json") ? "{}" : null,
    );
    await expect(findExistingHeadersFile("/ws", "/ws/.headers.yml")).resolves.toBe(
      "/ws/.headers.json",
    );
    expect(readFileMock).not.toHaveBeenCalledWith("/ws/.headers.yml");
  });

  it("returns null when no candidate exists", async () => {
    readFileMock.mockResolvedValue(null);
    await expect(findExistingHeadersFile("/ws", "/ws/new.http")).resolves.toBeNull();
  });

  it("treats an unreadable candidate as present so a second file is never added", async () => {
    readFileMock.mockRejectedValue(new Error("denied"));
    await expect(findExistingHeadersFile("/ws", "/ws/new.http")).resolves.toBe("/ws/.headers.yml");
  });
});
