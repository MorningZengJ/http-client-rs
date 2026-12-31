import { describe, expect, it, vi } from "vitest";

import type { VariableDefinition, VariableEnvironment } from "../types";
import { planVariableJump, type VariableJumpApi } from "./variableJump";

const envDef: VariableDefinition = {
  file: "C:/ws/http-client.env.json",
  line: 2,
  column: 4,
};
const candidates: VariableEnvironment[] = [
  { environment: "dev", ...envDef },
  { environment: "prod", file: "C:/ws/http-client.env.json", line: 5, column: 4 },
];

function fakeApi(overrides: Partial<VariableJumpApi> = {}) {
  const jumpVariable = vi.fn<VariableJumpApi["jumpVariable"]>();
  const variableEnvironments = vi.fn<VariableJumpApi["variableEnvironments"]>();
  jumpVariable.mockResolvedValue(null);
  variableEnvironments.mockResolvedValue([]);
  const api: VariableJumpApi = { jumpVariable, variableEnvironments, ...overrides };
  return { api, jumpVariable, variableEnvironments };
}

const input = {
  path: "C:/ws/a.http",
  content: "GET {{host}}/\n",
  name: "host",
  activeEnv: "dev" as string | null,
};

describe("planVariableJump", () => {
  it("jumps directly when the selected environment defines the variable", async () => {
    const { api, jumpVariable, variableEnvironments } = fakeApi();
    jumpVariable.mockResolvedValue(envDef);

    const plan = await planVariableJump(api, input);

    expect(plan).toEqual({ kind: "jump", target: envDef });
    expect(jumpVariable).toHaveBeenCalledWith(input.path, input.content, "host", "dev");
    expect(variableEnvironments).not.toHaveBeenCalled();
  });

  it("falls back to the environment menu when the selected environment lacks the variable", async () => {
    const { api, jumpVariable, variableEnvironments } = fakeApi();
    variableEnvironments.mockResolvedValue(candidates);

    const plan = await planVariableJump(api, input);

    expect(plan).toEqual({ kind: "menu", candidates });
    expect(jumpVariable).toHaveBeenCalledWith(input.path, input.content, "host", "dev");
    expect(variableEnvironments).toHaveBeenCalledWith(input.path, "host");
  });

  it("shows the environment menu when no environment is selected", async () => {
    const { api, jumpVariable, variableEnvironments } = fakeApi();
    variableEnvironments.mockResolvedValue(candidates);

    const plan = await planVariableJump(api, { ...input, activeEnv: null });

    expect(plan).toEqual({ kind: "menu", candidates });
    expect(jumpVariable).toHaveBeenCalledWith(input.path, input.content, "host", null);
  });

  it("keeps jumping to environment-independent definitions without an environment", async () => {
    const inFile: VariableDefinition = { file: input.path, line: 1, column: 2 };
    const { api, jumpVariable, variableEnvironments } = fakeApi();
    jumpVariable.mockResolvedValue(inFile);

    const plan = await planVariableJump(api, { ...input, activeEnv: null });

    expect(plan).toEqual({ kind: "jump", target: inFile });
    expect(variableEnvironments).not.toHaveBeenCalled();
  });

  it("is a no-op when neither a definition nor a defining environment exists", async () => {
    const { api } = fakeApi();

    expect(await planVariableJump(api, input)).toEqual({ kind: "none" });
  });
});
