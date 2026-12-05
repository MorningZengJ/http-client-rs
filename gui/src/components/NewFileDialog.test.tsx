// @vitest-environment jsdom
import { MantineProvider } from "@mantine/core";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
// Side-effect init: gives the dialog its real English strings.
import "../i18n";
import { NewFileDialog } from "./NewFileDialog";

const DIR = "C:/ws/sub";

const store = vi.hoisted(() => {
  const state = {
    createNewFile: vi.fn(),
  };
  const useStore = ((selector: (value: typeof state) => unknown) => selector(state)) as unknown as {
    (selector: (value: typeof state) => unknown): unknown;
    getState: () => typeof state;
  };
  useStore.getState = () => state;
  return { state, useStore };
});

vi.mock("../store", () => ({ useStore: store.useStore }));

type Kind = "http" | "interceptor" | "headers";

function renderDialog(kind: Kind = "http") {
  return render(
    <MantineProvider>
      <NewFileDialog dir={DIR} dirName="sub" kind={kind} opened onClose={() => {}} />
    </MantineProvider>,
  );
}

function nameInput(): HTMLInputElement {
  return screen.getByLabelText("Name") as HTMLInputElement;
}

beforeEach(() => {
  store.state.createNewFile.mockReset().mockResolvedValue(null);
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

afterEach(cleanup);

describe("NewFileDialog", () => {
  it("creates the default .http file on Enter", async () => {
    renderDialog();
    expect(nameInput().value).toBe("requests");

    fireEvent.keyDown(nameInput(), { key: "Enter" });

    await waitFor(() =>
      expect(store.state.createNewFile).toHaveBeenCalledWith("http", DIR, "requests"),
    );
  });

  it("switches to header rules and creates the selected suffix", async () => {
    renderDialog();
    fireEvent.click(screen.getByRole("button", { name: "Header rules" }));

    expect(nameInput().readOnly).toBe(true);
    expect(nameInput().value).toBe(".headers.yml");
    expect(screen.getByRole("button", { name: ".json" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: ".json" }));
    expect(nameInput().value).toBe(".headers.json");

    fireEvent.keyDown(nameInput(), { key: "Enter" });

    await waitFor(() =>
      expect(store.state.createNewFile).toHaveBeenCalledWith("headers", DIR, ".headers.json"),
    );
  });

  it("uses left/right for the suffix without touching up/down kind selection", () => {
    renderDialog("headers");
    expect(nameInput().value).toBe(".headers.yml");

    fireEvent.keyDown(nameInput(), { key: "ArrowRight" });
    expect(nameInput().value).toBe(".headers.yaml");

    fireEvent.keyDown(nameInput(), { key: "ArrowLeft" });
    expect(nameInput().value).toBe(".headers.yml");

    // Down from Header rules wraps to Request .http; the name field
    // becomes editable again with that kind's default name.
    fireEvent.keyDown(nameInput(), { key: "ArrowDown" });
    expect(nameInput().readOnly).toBe(false);
    expect(nameInput().value).toBe("requests");
  });

  it("leaves left/right alone for editable names", () => {
    renderDialog("http");
    fireEvent.keyDown(nameInput(), { key: "ArrowRight" });
    expect(nameInput().value).toBe("requests");
  });

  it("shows the store error under the name field", async () => {
    store.state.createNewFile.mockResolvedValue(".headers.yml already exists");
    renderDialog("headers");

    fireEvent.keyDown(nameInput(), { key: "Enter" });

    expect(await screen.findByText(".headers.yml already exists")).toBeTruthy();
  });
});
