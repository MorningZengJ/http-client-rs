import { describe, expect, it } from "vitest";

import { formatBytes, formatElapsed, statusClass, tryPrettyJson } from "./format";

describe("formatBytes", () => {
  it("uses raw bytes below 1 KiB", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1)).toBe("1 B");
    expect(formatBytes(1023)).toBe("1023 B");
  });

  it("uses one decimal for KiB and above", () => {
    expect(formatBytes(1024)).toBe("1.0 KB");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(10 * 1024 * 1024)).toBe("10240.0 KB");
  });
});

describe("formatElapsed", () => {
  it("rounds sub-second durations to milliseconds", () => {
    expect(formatElapsed({ secs: 0, nanos: 0 })).toBe("0 ms");
    expect(formatElapsed({ secs: 0, nanos: 87_000_000 })).toBe("87 ms");
    expect(formatElapsed({ secs: 0, nanos: 999_400_000 })).toBe("999 ms");
  });

  it("switches to seconds at exactly 1000 ms", () => {
    expect(formatElapsed({ secs: 1, nanos: 0 })).toBe("1.00 s");
    expect(formatElapsed({ secs: 1, nanos: 240_000_000 })).toBe("1.24 s");
  });
});

describe("statusClass", () => {
  it("maps each HTTP status family", () => {
    expect(statusClass(200)).toBe("status-2xx");
    expect(statusClass(299)).toBe("status-2xx");
    expect(statusClass(300)).toBe("status-3xx");
    expect(statusClass(399)).toBe("status-3xx");
    expect(statusClass(400)).toBe("status-4xx");
    expect(statusClass(499)).toBe("status-4xx");
    expect(statusClass(500)).toBe("status-5xx");
    expect(statusClass(599)).toBe("status-5xx");
  });

  it("falls back to the network class outside 2xx-5xx", () => {
    expect(statusClass(0)).toBe("status-net");
    expect(statusClass(100)).toBe("status-net");
    expect(statusClass(199)).toBe("status-net");
  });
});

describe("tryPrettyJson", () => {
  it("pretty-prints valid JSON", () => {
    expect(tryPrettyJson('{"a":1}')).toEqual({
      pretty: '{\n  "a": 1\n}',
      ok: true,
    });
  });

  it("returns the original text unchanged when parsing fails", () => {
    expect(tryPrettyJson("not json")).toEqual({ pretty: "not json", ok: false });
    expect(tryPrettyJson("")).toEqual({ pretty: "", ok: false });
  });
});
