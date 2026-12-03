/**
 * Monaco model bridge.
 *
 * The store closes a file's editor model when the file is reopened so
 * stale buffers (and their undo history) cannot survive a close. The
 * store must not import the editor runtime for that: importing it would
 * pull `monaco-editor` into the startup chunk. Until the editor runtime
 * loads there is no model to dispose, so a no-op is correct.
 */
export interface ModelBridge {
  /** Dispose the Monaco model registered for `path`, if any. */
  disposeModel(path: string): void;
}

let bridge: ModelBridge | null = null;

/** Registered by `editor/setup.ts` once the editor runtime is loaded. */
export function registerModelBridge(next: ModelBridge | null): void {
  bridge = next;
}

export function disposeModel(path: string): void {
  bridge?.disposeModel(path);
}
