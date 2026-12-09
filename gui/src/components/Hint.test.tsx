// @vitest-environment jsdom
import { MantineProvider } from "@mantine/core";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Hint } from "./Hint";

beforeEach(() => {
  // Mantine reads the color-scheme media query and observes size.
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: (query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }),
  });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});

function renderWithProvider(node: ReactNode) {
  return render(<MantineProvider>{node}</MantineProvider>);
}

afterEach(() => {
  cleanup();
});

describe("Hint", () => {
  it("shows the label on hover", async () => {
    renderWithProvider(
      <Hint label="Run every request">
        <button type="button">Run all</button>
      </Hint>,
    );

    fireEvent.mouseEnter(screen.getByRole("button", { name: "Run all" }));
    await waitFor(() => expect(screen.getByText("Run every request")).toBeTruthy());
  });

  it("renders the child without a tooltip when the label is empty", () => {
    renderWithProvider(
      <Hint label="">
        <button type="button">Plain</button>
      </Hint>,
    );

    const button = screen.getByRole("button", { name: "Plain" });
    expect(button).toBeTruthy();
    expect(document.querySelector(".hint-anchor")).toBeNull();
  });

  it("anchors the tooltip on a wrapper for disabled triggers", () => {
    renderWithProvider(
      <Hint label="Desktop only">
        <button type="button" disabled>
          Import
        </button>
      </Hint>,
    );

    const button = screen.getByRole("button", { name: "Import" }) as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    expect(button.parentElement?.classList.contains("hint-anchor")).toBe(true);
  });

  it("does not wrap enabled triggers", () => {
    renderWithProvider(
      <Hint label="Enabled">
        <button type="button">Enabled</button>
      </Hint>,
    );

    expect(document.querySelector(".hint-anchor")).toBeNull();
  });

  it("supports the target mode for Menu.Target triggers", async () => {
    renderWithProvider(
      <>
        <button type="button" id="menu-trigger">
          Menu
        </button>
        <Hint target="#menu-trigger" label="Menu actions" />
      </>,
    );

    fireEvent.mouseEnter(screen.getByRole("button", { name: "Menu" }));
    await waitFor(() => expect(screen.getByText("Menu actions")).toBeTruthy());
  });
});
