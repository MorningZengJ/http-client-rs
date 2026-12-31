import type { VariableDefinition, VariableEnvironment } from "../types";

/**
 * The two backend lookups a Ctrl+Click on `{{name}}` needs. Narrowed to
 * the shape `api` already has so tests can pass a fake without Tauri.
 */
export interface VariableJumpApi {
  jumpVariable(
    path: string,
    content: string,
    name: string,
    environment: string | null,
  ): Promise<VariableDefinition | null>;
  variableEnvironments(path: string, name: string): Promise<VariableEnvironment[]>;
}

export interface VariableJumpInput {
  path: string;
  content: string;
  name: string;
  /** The tab's selected run environment, or null when none is selected. */
  activeEnv: string | null;
}

/** What a Ctrl+Click on a `{{variable}}` should do next. */
export type VariableJumpPlan =
  | { kind: "jump"; target: VariableDefinition }
  | { kind: "menu"; candidates: VariableEnvironment[] }
  | { kind: "none" };

/**
 * Decide how a variable click resolves:
 *
 * - A selected environment resolves the definition directly (in-file
 *   extract rule, that environment's key, or the session value).
 * - Without a selected environment the backend only resolves
 *   environment-independent definitions; an environment-only name falls
 *   through to the picker listing every environment that defines it.
 * - A selected environment that does not define the name also falls
 *   through to the picker, so a click never dead-ends while another
 *   environment has the key.
 */
export async function planVariableJump(
  api: VariableJumpApi,
  input: VariableJumpInput,
): Promise<VariableJumpPlan> {
  const target = await api.jumpVariable(input.path, input.content, input.name, input.activeEnv);
  if (target) return { kind: "jump", target };
  const candidates = await api.variableEnvironments(input.path, input.name);
  return candidates.length > 0 ? { kind: "menu", candidates } : { kind: "none" };
}
