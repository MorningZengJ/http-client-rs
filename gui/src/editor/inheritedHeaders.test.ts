// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";

import type { InheritedHeader, InheritedHeadersBlock } from "../types";
import {
  buildInheritedHeaderZone,
  inheritedHeaderJumpTarget,
  inheritedHeaderRows,
} from "./inheritedHeaders";

function header(overrides: Partial<InheritedHeader> = {}): InheritedHeader {
  return {
    name: "X-Client",
    value: "httpc",
    force_override: false,
    file: "/ws/.headers.yml",
    line: 1,
    column: 12,
    ...overrides,
  };
}

function block(overrides: Partial<InheritedHeadersBlock> = {}): InheritedHeadersBlock {
  return {
    line: 2,
    header_end_line: 2,
    headers: [header()],
    ...overrides,
  };
}

describe("inheritedHeaderRows", () => {
  it("formats names and values", () => {
    expect(
      inheritedHeaderRows([
        header({ name: "X-A", value: "1" }),
        header({ name: "X-Empty", value: "" }),
      ]),
    ).toEqual([
      { text: "X-A: 1", override: false },
      { text: "X-Empty:", override: false },
    ]);
  });
});

describe("inheritedHeaderJumpTarget", () => {
  it("keeps the located value position", () => {
    expect(inheritedHeaderJumpTarget(header())).toEqual({
      path: "/ws/.headers.yml",
      line: 1,
      column: 12,
    });
  });

  it("falls back to the file top when no position was located", () => {
    expect(inheritedHeaderJumpTarget(header({ line: null, column: null }))).toEqual({
      path: "/ws/.headers.yml",
      line: 0,
      column: 0,
    });
  });
});

describe("buildInheritedHeaderZone", () => {
  const options = {
    fontFamily: "monospace",
    fontSize: 13,
    lineHeight: 21,
    overrideLabel: "override",
    jumpLabel: (item: InheritedHeader) => `Jump to ${item.name}`,
    onJump: () => {},
  };

  it("creates one non-interactive content row per header", () => {
    const { domNode, heightInLines } = buildInheritedHeaderZone(
      block({
        headers: [header({ name: "X-A", value: "1" }), header({ name: "X-B", value: "2" })],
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

  it("creates one gutter jump button per row, aligned with the rows", () => {
    const { marginDomNode } = buildInheritedHeaderZone(
      block({
        headers: [header({ name: "X-A", value: "1" }), header({ name: "X-B", value: "2" })],
      }),
      options,
    );

    const buttons = marginDomNode.querySelectorAll<HTMLButtonElement>(
      "button.http-inherited-header-jump",
    );
    expect(buttons).toHaveLength(2);
    expect(buttons[0].title).toBe("Jump to X-A");
    expect(buttons[0].getAttribute("aria-label")).toBe("Jump to X-A");
    expect(buttons[0].style.top).toBe("0px");
    expect(buttons[1].style.top).toBe("21px");
    expect(buttons[0].style.height).toBe("21px");
    expect(buttons[0].querySelector("svg")).not.toBeNull();
    expect(buttons[0].tabIndex).toBe(-1);
  });

  it("jumps with the clicked row's header and stops propagation", () => {
    const onJump = vi.fn();
    const outerClick = vi.fn();
    const outerMouseDown = vi.fn();
    document.body.addEventListener("click", outerClick);
    document.body.addEventListener("mousedown", outerMouseDown);
    const headers = [
      header({ name: "X-A", value: "1" }),
      header({ name: "X-B", value: "2", line: 3, column: 9 }),
    ];
    const { marginDomNode } = buildInheritedHeaderZone(block({ headers }), {
      ...options,
      onJump,
    });
    const button = marginDomNode.querySelectorAll<HTMLButtonElement>("button")[1];

    button.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
    button.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));

    expect(onJump).toHaveBeenCalledWith(headers[1]);
    expect(outerMouseDown).not.toHaveBeenCalled();
    expect(outerClick).not.toHaveBeenCalled();
    document.body.removeEventListener("click", outerClick);
    document.body.removeEventListener("mousedown", outerMouseDown);
  });

  it("still renders a button when the value position is unknown", () => {
    const { marginDomNode } = buildInheritedHeaderZone(
      block({ headers: [header({ line: null, column: null })] }),
      options,
    );
    expect(marginDomNode.querySelectorAll("button.http-inherited-header-jump")).toHaveLength(1);
  });

  it("marks override rows with the localized label", () => {
    const { domNode } = buildInheritedHeaderZone(
      block({
        headers: [header({ name: "Authorization", value: "Bearer file", force_override: true })],
      }),
      options,
    );

    const row = domNode.querySelector(".http-inherited-header-row");
    expect(row?.classList.contains("is-override")).toBe(true);
    expect(domNode.querySelector(".http-inherited-header-override")?.textContent).toBe("override");
  });

  it("never interprets header values as markup", () => {
    const { domNode, marginDomNode } = buildInheritedHeaderZone(
      block({
        headers: [
          header({
            name: "X-Evil",
            value: '<img src=x onerror="alert(1)">',
          }),
        ],
      }),
      options,
    );

    expect(domNode.querySelector("img")).toBeNull();
    expect(domNode.textContent).toContain('<img src=x onerror="alert(1)">');
    expect(marginDomNode.textContent).toBe("");
  });
});
