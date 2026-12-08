import { beforeEach, describe, expect, it, vi } from "vitest";

let bridge: typeof import("./themeBridge");

beforeEach(async () => {
  vi.resetModules();
  bridge = await import("./themeBridge");
});

describe("theme bridge", () => {
  it("queues colors until the editor runtime registers", () => {
    const applier = vi.fn();
    bridge.applyThemeSafely({ background: "#000" } as never);
    expect(applier).not.toHaveBeenCalled();

    bridge.registerThemeApplier(applier);
    expect(applier).toHaveBeenCalledWith({ background: "#000" });

    applier.mockClear();
    bridge.applyThemeSafely({ foreground: "#fff" } as never);
    expect(applier).toHaveBeenCalledWith({ foreground: "#fff" });
  });

  it("queues undefined colors and applies them on registration", () => {
    const applier = vi.fn();
    bridge.applyThemeSafely();
    bridge.registerThemeApplier(applier);
    expect(applier).toHaveBeenCalledWith(null);
  });

  it("stops applying and queues again after the applier unregisters", () => {
    const first = vi.fn();
    bridge.registerThemeApplier(first);
    bridge.applyThemeSafely({ accent: "#f00" } as never);
    expect(first).toHaveBeenCalledWith({ accent: "#f00" });

    bridge.registerThemeApplier(null);
    const second = vi.fn();
    bridge.applyThemeSafely({ accent: "#0f0" } as never);
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).not.toHaveBeenCalled();

    bridge.registerThemeApplier(second);
    expect(second).toHaveBeenCalledWith({ accent: "#0f0" });
  });
});
