/**
 * Per-file editor view state (cursor line/column + scrollTop) persisted
 * across restarts — the @monaco-editor/react `saveViewState` default is
 * an in-memory Map that dies with the webview, so this is the only
 * cross-restart source. Follows the `activeEnvByFile` pattern in store.ts:
 * a module-level Map read once, whole-map write-back on change, silent
 * fallback to empty on parse failure. Entries are intentionally never
 * pruned on tab close — reopening a file restores its last view.
 */

export interface EditorViewState {
  line: number;
  column: number;
  scrollTop: number;
}

type EditorViews = Record<string, EditorViewState>;

const LS_EDITOR_VIEWS = "httpc.editorViews";

function loadEditorViews(): EditorViews {
  try {
    const raw = localStorage.getItem(LS_EDITOR_VIEWS);
    return raw ? (JSON.parse(raw) as EditorViews) : {};
  } catch {
    return {};
  }
}

const editorViews: EditorViews = loadEditorViews();

let saveTimer: number | null = null;

function writeNow(): void {
  try {
    localStorage.setItem(LS_EDITOR_VIEWS, JSON.stringify(editorViews));
  } catch {
    /* ignore quota/private-mode failures */
  }
}

function scheduleSave(): void {
  if (saveTimer != null) return;
  saveTimer = window.setTimeout(() => {
    saveTimer = null;
    writeNow();
  }, 400);
}

/** Read a file's saved view, or null when absent/corrupt. */
export function readEditorView(path: string): EditorViewState | null {
  const v = editorViews[path];
  if (
    !v ||
    !Number.isFinite(v.line) ||
    !Number.isFinite(v.column) ||
    !Number.isFinite(v.scrollTop)
  ) {
    return null;
  }
  return v;
}

/** Record a file's view and schedule a debounced write-back. */
export function rememberEditorView(path: string, view: EditorViewState): void {
  editorViews[path] = view;
  scheduleSave();
}

/** Flush any pending debounce (beforeunload). */
export function flushEditorViews(): void {
  if (saveTimer != null) {
    window.clearTimeout(saveTimer);
    saveTimer = null;
  }
  writeNow();
}
