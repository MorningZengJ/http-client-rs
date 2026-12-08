// @vitest-environment jsdom
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { FileKindIcon } from "./FileKindIcon";

afterEach(cleanup);

describe("FileKindIcon", () => {
  it("renders a 16px decorative svg by default", () => {
    const { container } = render(<FileKindIcon kind="http" />);
    const svg = container.querySelector("svg")!;
    expect(svg).toBeTruthy();
    expect(svg.getAttribute("width")).toBe("16");
    expect(svg.getAttribute("height")).toBe("16");
    expect(svg.getAttribute("aria-hidden")).toBe("true");
    expect(svg.getAttribute("focusable")).toBe("false");
  });

  it("honors a custom size", () => {
    const { container } = render(<FileKindIcon kind="file" size={24} />);
    const svg = container.querySelector("svg")!;
    expect(svg.getAttribute("width")).toBe("24");
    expect(svg.getAttribute("height")).toBe("24");
  });

  it("draws a distinct mark per file kind", () => {
    const counts = Object.fromEntries(
      ["http", "interceptor", "headers", "file", "env"].map((kind) => {
        const { container, unmount } = render(<FileKindIcon kind={kind as "http"} />);
        const paths = container.querySelectorAll("path").length;
        unmount();
        return [kind, paths];
      }),
    );
    // Page + fold + the per-kind mark.
    expect(counts.http).toBe(4);
    expect(counts.interceptor).toBe(5);
    expect(counts.headers).toBe(9);
    expect(counts.file).toBe(5);
    expect(counts.env).toBe(4);
    expect(new Set(Object.values(counts)).size).toBeGreaterThan(2);
  });
});
