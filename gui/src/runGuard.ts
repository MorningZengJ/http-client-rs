/**
 * Pure decision point for every entry into the run pipeline (runSelected,
 * runAll, history rerun). Kept out of store.ts so the guard order is
 * unit-testable and the store only acts on the result.
 */

export type RunGuard = "running" | "offline" | "no-target" | "allow";

export interface RunGuardInput {
  /** A run is already in flight. */
  running: boolean;
  /** The user toggled simulated offline mode. */
  offline: boolean;
  /** History rerun supplies its own source file. */
  hasTarget: boolean;
  /** The active tab is a `.http` tab (or a target is supplied). */
  tabIsHttp: boolean;
}

/**
 * Guard order matches the previous execute() flow: a busy run first, then
 * whether there is anything to run, then simulated offline. Returning
 * "no-target" before "offline" keeps a keypress with no `.http` tab silent.
 */
export function guardRun(input: RunGuardInput): RunGuard {
  if (input.running) return "running";
  if (!input.hasTarget && !input.tabIsHttp) return "no-target";
  if (input.offline) return "offline";
  return "allow";
}
