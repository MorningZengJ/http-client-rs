import { describe, expect, it } from "vitest";
import {
  describeRunError,
  formatFrame,
  isLocalFrame,
  traceSummaryText,
} from "./scriptDebug";
import type { RunErrorDto, ScriptFrame } from "./types";

const frame = (over: Partial<ScriptFrame> = {}): ScriptFrame => ({
  file: "C:/work/a.interceptor.js",
  line: 12,
  column: 5,
  ...over,
});

describe("describeRunError", () => {
  it("prefixes interceptor errors with file and failed message", () => {
    const error: RunErrorDto = {
      kind: "interceptor",
      message: "onRequest: nope",
      file: "C:/work/a.interceptor.js",
      phase: "onRequest",
      position: { line: 12, column: 5 },
      stack: [frame({ function: "onRequest" })],
    };
    expect(describeRunError(error)).toBe(
      "interceptor C:/work/a.interceptor.js failed: onRequest: nope\n" +
        "    at onRequest (C:/work/a.interceptor.js:12:5)",
    );
  });

  it("renders other errors as their message without a fake prefix", () => {
    const error: RunErrorDto = {
      kind: "other",
      message: "failed to parse x.http: unexpected token",
      stack: [],
    };
    expect(describeRunError(error)).toBe(
      "failed to parse x.http: unexpected token",
    );
  });
});

describe("formatFrame", () => {
  it("keeps the function wrapper when present", () => {
    expect(formatFrame(frame({ function: "onRequest" }))).toBe(
      "    at onRequest (C:/work/a.interceptor.js:12:5)",
    );
  });

  it("drops the wrapper for file-only frames", () => {
    expect(formatFrame(frame())).toBe(
      "    at C:/work/a.interceptor.js:12:5",
    );
  });
});

describe("isLocalFrame", () => {
  it("accepts interceptor sources", () => {
    expect(isLocalFrame(frame())).toBe(true);
  });

  it("rejects internal and remote frames", () => {
    expect(isLocalFrame(frame({ file: "eval_script" }))).toBe(false);
    expect(isLocalFrame(frame({ file: "<eval>" }))).toBe(false);
    expect(isLocalFrame(frame({ file: "https://esm.sh/x.js" }))).toBe(false);
  });
});

describe("traceSummaryText", () => {
  it("formats request summaries", () => {
    expect(
      traceSummaryText({
        method: "GET",
        url: "http://x.test/",
        status: null,
        headers: 3,
        body_bytes: 128,
      }),
    ).toBe("GET http://x.test/ (3 headers, 128 B)");
  });

  it("formats response summaries without a method", () => {
    expect(
      traceSummaryText({
        method: null,
        url: "http://x.test/",
        status: 200,
        headers: 1,
        body_bytes: 2,
      }),
    ).toBe("200 http://x.test/ (1 headers, 2 B)");
  });

  it("returns null when there is nothing to show", () => {
    expect(
      traceSummaryText({
        method: null,
        url: null,
        status: null,
        headers: 0,
        body_bytes: 0,
      }),
    ).toBeNull();
  });
});
