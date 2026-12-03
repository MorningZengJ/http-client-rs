/**
 * Dev-only `#mock` gate. Kept apart from `mock.ts` so production code can
 * call `isMockRequested()` without importing the mock data module, which is
 * loaded with a dynamic import only inside this branch.
 */
export function isMockRequested(): boolean {
  return (
    import.meta.env.DEV &&
    (window.location.hash === "#mock" || window.location.hash === "#mock-empty")
  );
}
