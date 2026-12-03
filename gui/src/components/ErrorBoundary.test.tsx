// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ErrorBoundary } from "./ErrorBoundary";

function Bomb(): never {
  throw new Error("boom");
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("ErrorBoundary", () => {
  it("renders the fallback instead of the crashed subtree", () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    render(
      <ErrorBoundary fallback={(error) => <div>failed: {error.message}</div>}>
        <Bomb />
      </ErrorBoundary>,
    );

    expect(screen.getByText("failed: boom")).toBeTruthy();
  });

  it("resets when remounted with a new key", () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { rerender } = render(
      <ErrorBoundary key="a" fallback={(error) => <div>failed: {error.message}</div>}>
        <Bomb />
      </ErrorBoundary>,
    );
    expect(screen.getByText("failed: boom")).toBeTruthy();

    rerender(
      <ErrorBoundary key="b" fallback={(error) => <div>failed: {error.message}</div>}>
        <div>healthy</div>
      </ErrorBoundary>,
    );
    expect(screen.getByText("healthy")).toBeTruthy();
  });
});
