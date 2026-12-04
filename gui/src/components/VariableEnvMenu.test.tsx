// @vitest-environment jsdom
import { MantineProvider } from "@mantine/core";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { VariableEnvironment } from "../types";
import { VariableEnvMenu, type VariableEnvAnchor } from "./VariableEnvMenu";

// Real English strings, without booting i18next: lookup the nested key and
// interpolate `options` the way the component's label expects.
vi.mock("react-i18next", async () => {
  const english = (await import("../i18n/en")).default;
  const lookup = (path: string): unknown =>
    path
      .split(".")
      .reduce<unknown>(
        (value, key) =>
          value && typeof value === "object" ? (value as Record<string, unknown>)[key] : undefined,
        english,
      );
  return {
    useTranslation: () => ({
      t: (key: string, options?: Record<string, unknown>) => {
        let text = String(lookup(key) ?? key);
        for (const [name, value] of Object.entries(options ?? {})) {
          text = text.split(`{{${name}}}`).join(String(value));
        }
        return text;
      },
    }),
  };
});

const candidates: VariableEnvironment[] = [
  { environment: "dev", file: "C:/ws/http-client.env.json", line: 2, column: 4 },
  { environment: "prod", file: "C:/ws/http-client.env.json", line: 5, column: 4 },
];

const anchor: VariableEnvAnchor = { name: "token", candidates, top: 10, left: 20 };

function renderMenu(value: VariableEnvAnchor | null, onPick = vi.fn()) {
  return render(
    <MantineProvider>
      <VariableEnvMenu anchor={value} onPick={onPick} onClose={vi.fn()} />
    </MantineProvider>,
  );
}

beforeEach(() => {
  // jsdom lacks these browser APIs; Mantine's popup positioning needs them.
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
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
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("VariableEnvMenu", () => {
  it("lists every environment that defines the variable", async () => {
    renderMenu(anchor);
    expect(await screen.findByText("Go to definition of token in environment")).toBeTruthy();
    expect(screen.getByText("dev")).toBeTruthy();
    expect(screen.getByText("prod")).toBeTruthy();
  });

  it("renders no menu while the anchor is closed", () => {
    renderMenu(null);
    expect(screen.queryByRole("menuitem")).toBeNull();
  });

  it("reports the picked environment", async () => {
    const onPick = vi.fn();
    renderMenu(anchor, onPick);

    fireEvent.click(await screen.findByText("prod"));
    expect(onPick).toHaveBeenCalledWith(candidates[1]);
  });
});
