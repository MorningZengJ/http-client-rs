// @vitest-environment node
import { afterEach, describe, expect, it, vi } from "vitest";

const { readStorage, readStorageJson, removeStorage, writeStorage, writeStorageJson } =
  await import("./storage");

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("safe storage helpers", () => {
  it("round-trips strings and JSON", () => {
    const data = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => void data.set(k, v),
      removeItem: (k: string) => void data.delete(k),
    });

    expect(writeStorage("a", "value")).toBe(true);
    expect(readStorage("a")).toBe("value");
    expect(writeStorageJson("b", { n: 1 })).toBe(true);
    expect(readStorageJson("b", { n: 0 })).toEqual({ n: 1 });
    removeStorage("a");
    expect(readStorage("a")).toBeNull();
  });

  it("falls back on missing or corrupt JSON", () => {
    const data = new Map<string, string>([["bad", "{not json"]]);
    vi.stubGlobal("localStorage", {
      getItem: (k: string) => data.get(k) ?? null,
      setItem: () => undefined,
      removeItem: () => undefined,
    });

    expect(readStorageJson("missing", { ok: true })).toEqual({ ok: true });
    expect(readStorageJson("bad", { ok: true })).toEqual({ ok: true });
  });

  it("never throws when storage is unavailable", () => {
    vi.stubGlobal("localStorage", {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("quota");
      },
      removeItem: () => {
        throw new Error("denied");
      },
    });

    expect(readStorage("a")).toBeNull();
    expect(readStorageJson("a", [])).toEqual([]);
    expect(writeStorage("a", "v")).toBe(false);
    expect(writeStorageJson("a", { v: 1 })).toBe(false);
    expect(() => removeStorage("a")).not.toThrow();
  });
});
