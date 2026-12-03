/**
 * Pure decision for choosing the active environment of a `.http` tab.
 * Kept out of store.ts so the rule is unit-testable and the store only
 * applies the result.
 */

export interface EnvChoiceInput {
  /** Environment the user selected for this file, if any. */
  currentActiveEnv: string | null;
  /** Environment names discovered from the file's env files. */
  availableEnvironments: string[];
  /** The backend's default environment (usually the first available). */
  fallbackEnvironment: string | null;
}

/** Keep the user's selection while it still exists; otherwise fall back to
 * the backend default. */
export function chooseActiveEnv(input: EnvChoiceInput): string | null {
  const { currentActiveEnv, availableEnvironments, fallbackEnvironment } = input;
  if (currentActiveEnv && availableEnvironments.includes(currentActiveEnv)) {
    return currentActiveEnv;
  }
  return fallbackEnvironment;
}
