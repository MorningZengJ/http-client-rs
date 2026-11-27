/**
 * Dev-only counters for CDP smoke assertions (e.g. "autosave must not
 * trigger a workspace rescan"). Never present in production builds.
 */
interface DebugCounters {
  scans: number;
  watcherEvents: number;
}

function counters(): DebugCounters | null {
  if (!import.meta.env.DEV) return null;
  const target = window as unknown as { __httpcDebug?: DebugCounters };
  return (target.__httpcDebug ??= { scans: 0, watcherEvents: 0 });
}

export function bumpDebug(key: keyof DebugCounters): void {
  const current = counters();
  if (current) current[key] += 1;
}
