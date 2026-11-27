import { describe, expect, it } from "vitest";
import { classifyExternalChange } from "./externalChange";

const tab = (patch: Partial<Parameters<typeof classifyExternalChange>[0]> = {}) => ({
  content: "buffer",
  dirty: false,
  mergeBase: "base",
  lastDiskContent: "base" as string | null,
  ...patch,
});

describe("classifyExternalChange", () => {
  it("ignores the disk content we already handled", () => {
    expect(classifyExternalChange(tab(), "base")).toBe("ignore");
    expect(
      classifyExternalChange(tab({ lastDiskContent: null }), null),
    ).toBe("ignore");
  });

  it("reports a vanished file", () => {
    expect(classifyExternalChange(tab(), null)).toBe("missing");
  });

  it("adopts a disk version that already equals the buffer", () => {
    expect(
      classifyExternalChange(tab({ content: "same" }), "same"),
    ).toBe("adopt");
  });

  it("reloads silently when there is no real local change", () => {
    expect(
      classifyExternalChange(tab({ mergeBase: "buffer", dirty: true }), "disk"),
    ).toBe("silent");
    expect(classifyExternalChange(tab(), "disk")).toBe("silent");
  });

  it("prompts when a dirty buffer differs from the disk", () => {
    expect(
      classifyExternalChange(
        tab({ content: "mine", dirty: true }),
        "disk",
      ),
    ).toBe("conflict");
  });
});
