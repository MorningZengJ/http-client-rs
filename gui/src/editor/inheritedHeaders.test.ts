// @vitest-environment jsdom
import { describe, expect, it } from "vitest";

import type { InheritedHeadersBlock } from "../types";
import { buildInheritedHeaderZone, inheritedHeaderRows } from "./inheritedHeaders";

function block(overrides: Partial<InheritedHeadersBlock> = {}): InheritedHeadersBlock {
  return {
    line: 2,
    header_end_line: 2,
    headers: [{ name: "X-Client", value: "httpc", force_override: false }],
    ...overrides,
  };
}

describe("inheritedHeaderRows", () => {
  it("formats names and values", () => {
    expect(
      inheritedHeaderRows([
        { name: "X-A", value: "1", force_override: false },
        { name: "X-Empty", value: "", force_override: false },
      ]),
    ).toEqual([
      { text: "X-A: 1", override: false },
      { text: "X-Empty:", override: false },
    ]);
  });
});

describe("buildInheritedHeaderZone", () => {
  const options = {
    fontFamily: "monospace",
    fontSize: 13,
    lineHeight: 21,
    overrideLabel: "override",
  };

  it("creates one non-interactive row per header", () => {
    const { domNode, heightInLines } = buildInheritedHeaderZone(
      block({
        headers: [
          { name: "X-A", value: "1", force_override: false },
          { name: "X-B", value: "2", force_override: false },
        ],
      }),
      options,
    );

    expect(heightInLines).toBe(2);
    expect(domNode.getAttribute("aria-hidden")).toBe("true");
    expect(domNode.style.pointerEvents).toBe("none");
    expect(domNode.style.userSelect).toBe("none");
    expect(domNode.querySelectorAll(".http-inherited-header-row")).toHaveLength(2);
    expect(domNode.textContent).toContain("X-A: 1");
  });

  it("marks override rows with the localized label", () => {
    const { domNode } = buildInheritedHeaderZone(
      block({
        headers: [{ name: "Authorization", value: "Bearer file", force_override: true }],
      }),
      options,
    );

    const row = domNode.querySelector(".http-inherited-header-row");
    expect(row?.classList.contains("is-override")).toBe(true);
    expect(domNode.querySelector(".http-inherited-header-override")?.textContent).toBe("override");
  });

  it("never interprets header values as markup", () => {
    const { domNode } = buildInheritedHeaderZone(
      block({
        headers: [
          { name: "X-Evil", value: '<img src=x onerror="alert(1)">', force_override: false },
        ],
      }),
      options,
    );

    expect(domNode.querySelector("img")).toBeNull();
    expect(domNode.textContent).toContain('<img src=x onerror="alert(1)">');
  });
});
