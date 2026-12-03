import { describe, expect, it } from "vitest";

import { chooseActiveEnv } from "./envSelection";

describe("chooseActiveEnv", () => {
  it("keeps the current selection when it is still available", () => {
    expect(
      chooseActiveEnv({
        currentActiveEnv: "prod",
        availableEnvironments: ["dev", "prod"],
        fallbackEnvironment: "dev",
      }),
    ).toBe("prod");
  });

  it("falls back when the selection vanished", () => {
    expect(
      chooseActiveEnv({
        currentActiveEnv: "prod",
        availableEnvironments: ["dev"],
        fallbackEnvironment: "dev",
      }),
    ).toBe("dev");
  });

  it("falls back when nothing was selected", () => {
    expect(
      chooseActiveEnv({
        currentActiveEnv: null,
        availableEnvironments: ["dev", "prod"],
        fallbackEnvironment: "prod",
      }),
    ).toBe("prod");
  });

  it("falls back for an empty selection", () => {
    expect(
      chooseActiveEnv({
        currentActiveEnv: "",
        availableEnvironments: [""],
        fallbackEnvironment: "dev",
      }),
    ).toBe("dev");
  });

  it("returns null when there is no fallback", () => {
    expect(
      chooseActiveEnv({
        currentActiveEnv: null,
        availableEnvironments: [],
        fallbackEnvironment: null,
      }),
    ).toBeNull();
  });
});
