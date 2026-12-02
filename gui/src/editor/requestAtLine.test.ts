import { describe, expect, it } from "vitest";
import type { RequestSummary } from "../types";
import { requestAtLine } from "./requestAtLine";

function request(index: number, line: number): RequestSummary {
  return { index, name: `r${index}`, method: "GET", url: "http://x/", line };
}

// Lines mirror: 1 `### a` · 2 request · 3 blank · 4 body · 5 blank ·
// 6 `### b` · 7 request
const requests = [request(0, 2), request(1, 7)];

describe("requestAtLine", () => {
  it("matches only exact request lines", () => {
    expect(requestAtLine(requests, 2)).toBe(requests[0]);
    expect(requestAtLine(requests, 7)).toBe(requests[1]);
  });

  it("returns null on separator, blank, body and out-of-range lines", () => {
    expect(requestAtLine(requests, 1)).toBeNull(); // `### a`
    expect(requestAtLine(requests, 3)).toBeNull(); // blank
    expect(requestAtLine(requests, 4)).toBeNull(); // body of request 1
    expect(requestAtLine(requests, 6)).toBeNull(); // `### b`
    expect(requestAtLine(requests, 8)).toBeNull();
    expect(requestAtLine(requests, 0)).toBeNull();
  });

  it("never walks back to the nearest request above the cursor", () => {
    // A body line must not resolve to the request above it (that is
    // run_request's rule, deliberately not this one).
    expect(requestAtLine(requests, 5)).toBeNull();
  });

  it("handles an empty request list", () => {
    expect(requestAtLine([], 2)).toBeNull();
  });
});
