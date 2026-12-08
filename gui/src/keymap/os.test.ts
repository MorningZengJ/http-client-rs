import { afterEach, describe, expect, it, vi } from "vitest";

import { detectOs } from "./os";

function stubNavigator(platform: string, userAgent: string): void {
  vi.stubGlobal("navigator", { platform, userAgent });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("detectOs", () => {
  it("detects macOS from the platform string", () => {
    stubNavigator("MacIntel", "Mozilla/5.0");
    expect(detectOs()).toBe("mac");
  });

  it("detects macOS from the user agent when the platform is empty", () => {
    stubNavigator("", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)");
    expect(detectOs()).toBe("mac");
  });

  it("detects Linux from the platform string", () => {
    stubNavigator("Linux x86_64", "Mozilla/5.0");
    expect(detectOs()).toBe("linux");
  });

  it("detects Linux from the user agent when the platform is empty", () => {
    stubNavigator("", "Mozilla/5.0 (X11; Linux x86_64)");
    expect(detectOs()).toBe("linux");
  });

  it("defaults to Windows for Windows and unknown platforms", () => {
    stubNavigator("Win32", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    expect(detectOs()).toBe("windows");
    stubNavigator("", "");
    expect(detectOs()).toBe("windows");
  });

  it("defaults to Windows when navigator is unavailable", () => {
    vi.stubGlobal("navigator", undefined);
    expect(detectOs()).toBe("windows");
  });
});
