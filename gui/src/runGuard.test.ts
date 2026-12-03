import { describe, expect, it } from "vitest";

import { guardRun } from "./runGuard";

describe("guardRun", () => {
  it("returns running even when offline (a busy run wins)", () => {
    expect(guardRun({ running: true, offline: true, hasTarget: true, tabIsHttp: true })).toBe(
      "running",
    );
  });

  it("returns no-target before offline when there is nothing to run", () => {
    expect(guardRun({ running: false, offline: true, hasTarget: false, tabIsHttp: false })).toBe(
      "no-target",
    );
  });

  it("returns offline for an .http tab while offline", () => {
    expect(guardRun({ running: false, offline: true, hasTarget: false, tabIsHttp: true })).toBe(
      "offline",
    );
  });

  it("returns offline for a history target while offline", () => {
    expect(guardRun({ running: false, offline: true, hasTarget: true, tabIsHttp: false })).toBe(
      "offline",
    );
  });

  it("returns no-target without a target or an .http tab", () => {
    expect(guardRun({ running: false, offline: false, hasTarget: false, tabIsHttp: false })).toBe(
      "no-target",
    );
  });

  it("allows a run from an .http tab", () => {
    expect(guardRun({ running: false, offline: false, hasTarget: false, tabIsHttp: true })).toBe(
      "allow",
    );
  });

  it("allows a run with an explicit target even without an .http tab", () => {
    expect(guardRun({ running: false, offline: false, hasTarget: true, tabIsHttp: false })).toBe(
      "allow",
    );
  });
});
