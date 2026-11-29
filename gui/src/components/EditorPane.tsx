import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import Editor, { type OnMount } from "@monaco-editor/react";
import { useTranslation } from "react-i18next";
import { useStore } from "../store";
import { api } from "../api";
import { TabBar } from "./TabBar";
import { EditorToolbar } from "./EditorToolbar";
import { ErrorBoundary } from "./ErrorBoundary";
import { SettingsView } from "./settings/SettingsView";
import { applyDiagnostics, registerCompletionProvider } from "../editor/markers";
import { registerRunRequestCompletions } from "../editor/interceptorHints";
import { registerHttpLanguage } from "../editor/httpLanguage";
import { formatFormBody, formatJsonBody } from "../editor/bodyFormat";
import {
  formatHttpDocument,
  type HttpRunFormatter,
  type HttpSkip,
} from "../editor/httpFormat";
import { formatMarkdownText, formatXmlText } from "../editor/externalFormat";
import {
  displayLanguageForPath,
  formatterKindForPath,
  languageIdForPath,
} from "../editor/fileLanguage";
import {
  isResponseReferenceLine,
  tokenAt,
  tokensInLine,
} from "../editor/jump";
import { matchesBinding } from "../editor/shortcuts";
import { monaco } from "../editor/setup";
import { flushEditorViews, readEditorView, rememberEditorView } from "../editorViews";
import { notify } from "../notifications";
import {
  useEditorLayout,
  findLeaf,
  MAIN_LEAF_ID,
  EDGE_BAND,
  type SplitZone,
} from "../editorLayout";

// Fallbacks mirroring `AppSettings::default()` — only used in the
// moments before the settings file has loaded.
const DEFAULT_FONT_FAMILY =
  "'JetBrains Mono', ui-monospace, 'Cascadia Code', Consolas, monospace";
const DEFAULT_FONT_SIZE = 13;

// Register language + theme at module load so they exist before the
// Editor component creates its instance (theme="httpc-dark").
registerHttpLanguage();

/** Split-preview rectangle for one zone, relative to the editor area. */
function previewRect(zone: SplitZone): CSSProperties {
  switch (zone) {
    case "left":
      return { left: 0, top: 0, width: `${EDGE_BAND * 100}%`, height: "100%" };
    case "right":
      return {
        left: `${(1 - EDGE_BAND) * 100}%`,
        top: 0,
        width: `${EDGE_BAND * 100}%`,
        height: "100%",
      };
    case "top":
      return { left: 0, top: 0, width: "100%", height: `${EDGE_BAND * 100}%` };
    case "bottom":
      return {
        left: 0,
        top: `${(1 - EDGE_BAND) * 100}%`,
        width: "100%",
        height: `${EDGE_BAND * 100}%`,
      };
    default:
      return { inset: 0 };
  }
}

/**
 * One editor window of the split tree: its own tab strip, its own
 * Monaco instance (models are shared through Monaco's global URI
 * registry, so a tab moving between windows keeps its buffer, cursor
 * and undo history), and its own active tab. The Settings surface
 * lives only in the main window.
 */
export function EditorLeaf({
  leafId,
  style,
}: {
  leafId: string;
  style?: CSSProperties;
}) {
  const { t } = useTranslation();
  const leaf = useEditorLayout((s) => findLeaf(s.layout, leafId));
  const activeLeafId = useEditorLayout((s) => s.activeLeafId);
  const preview = useEditorLayout((s) => s.preview);
  const activeTabPath = leaf?.activeTabId ?? null;
  const tab = useStore((s) =>
    activeTabPath
      ? (s.tabs.find((candidate) => candidate.path === activeTabPath) ?? null)
      : null,
  );
  const setContent = useStore((s) => s.setContent);
  const settings = useStore((s) => s.settings);
  const selectedIndex = tab?.selectedIndex ?? null;
  const requests = tab?.requests ?? [];
  const diagnostics = tab?.diagnostics ?? [];
  const settingsOpen = useStore((s) => s.settingsOpen);
  const settingsActive = useStore((s) => s.settingsActive);

  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  // Flips true from onMount so effects that need a live editor re-run
  // once the async Monaco init has finished (refs alone never re-render).
  const [editorReady, setEditorReady] = useState(false);
  // Decoration IDs keyed by model URI. A shared decorations collection
  // loses track of IDs when the editor swaps models (tab switch), which
  // would duplicate the run glyphs when switching back; tracking per
  // model keeps each file's gutter exactly right.
  const decorationsRef = useRef<Map<string, string[]>>(new Map());
  // Same story for the Ctrl+click link decorations.
  const linkDecorationsRef = useRef<Map<string, string[]>>(new Map());

  /** Fresh read of this leaf's active tab. Handlers registered once on
   *  mount must not close over the render-time path — the window's active
   *  tab changes without re-registering them. */
  const leafTab = () => {
    const path = findLeaf(
      useEditorLayout.getState().layout,
      leafId,
    )?.activeTabId;
    return path
      ? (useStore.getState().tabs.find((candidate) => candidate.path === path) ??
          null)
      : null;
  };

  // Race-free: called from onMount (which may fire after React effects)
  // and from the requests effect.
  const applyDecorations = () => {
    const editor = editorRef.current;
    const model = editor?.getModel();
    if (!editor || !model) return;
    const uri = model.uri.toString();
    const stale = decorationsRef.current.get(uri) ?? [];
    const current = leafTab();
    const next = model.deltaDecorations(
      stale,
      (current?.requests ?? []).map((request) => ({
        range: new monaco.Range(request.line, 1, request.line, 1),
        options: {
          glyphMarginClassName: "run-glyph",
          glyphMarginHoverMessage: {
            value: t("editor.runHover", {
              name: request.name ?? request.url,
            }),
          },
        },
      })),
    );
    decorationsRef.current.set(uri, next);
  };

  // Highlight every jumpable token ({{var}}, >>/< file refs) so the
  // Ctrl+click affordance is visible before the user presses Ctrl.
  const applyLinkDecorations = () => {
    const editor = editorRef.current;
    const model = editor?.getModel();
    if (!editor || !model) return;
    const uri = model.uri.toString();
    const stale = linkDecorationsRef.current.get(uri) ?? [];
    const current = leafTab();
    if (!current || current.kind !== "http") {
      const cleared = model.deltaDecorations(stale, []);
      linkDecorationsRef.current.set(uri, cleared);
      return;
    }
    const next = model.deltaDecorations(
      stale,
      current.content.split("\n").flatMap((line, index) =>
        tokensInLine(line).map((token) => ({
          range: new monaco.Range(
            index + 1,
            token.start + 1,
            index + 1,
            token.end + 1,
          ),
          options: {
            inlineClassName: "jump-link",
            hoverMessage: {
              value: t("editor.jumpHover"),
            },
          },
        })),
      ),
    );
    linkDecorationsRef.current.set(uri, next);
  };

  // Follow a jump: resolve the token against the backend, then either
  // move the cursor (same file) or open the target and remember the
  // position for the editor to apply once the tab is active.
  const followJump = async (lineNumber: number, column: number) => {
    const state = useStore.getState();
    const tab = leafTab();
    const editor = editorRef.current;
    if (!tab || !editor || tab.kind !== "http") return;
    const line = editor.getModel()?.getLineContent(lineNumber) ?? "";
    const token = tokenAt(line, column - 1);
    if (!token) return;

    if (token.kind === "variable") {
      const def = await api.jumpVariable(
        tab.path,
        tab.content,
        token.name,
        tab.activeEnv,
      );
      if (!def) return; // dynamic/unknown: no-op
      if (def.file === tab.path) {
        editor.setPosition({ lineNumber: def.line + 1, column: def.column + 1 });
        editor.revealLineInCenterIfOutsideViewport(def.line + 1);
        editor.focus();
      } else {
        state.setPendingReveal({
          path: def.file,
          line: def.line,
          column: def.column,
        });
        await state.openPath(def.file);
      }
    } else {
      // `<> filename` carries no directory: consult the active tab's
      // output-directory index first. On a cold cache rebuild it once,
      // then let the backend search the configured directories (which
      // also covers a cache miss after an edit).
      const responseRef = isResponseReferenceLine(line);
      if (responseRef) {
        const cached = state.responseRefIndex[token.ref];
        if (cached) {
          await state.openPath(cached);
          return;
        }
        await state.refreshResponseRefIndex();
        const refreshed = useStore.getState().responseRefIndex[token.ref];
        if (refreshed) {
          await state.openPath(refreshed);
          return;
        }
      }
      const file = await api.jumpFileReference(
        tab.path,
        token.ref,
        tab.activeEnv,
        state.workspaceRoots,
        responseRef,
      );
      if (file) await state.openPath(file);
      // Missing file → silent no-op (no dead-link error notification).
    }
  };

  // Run the request at the cursor (Ctrl+Enter / run_request_key): same
  // line→request rule as the gutter, walking back to the nearest
  // request at/above the cursor instead of requiring an exact line.
  const runAtCursor = () => {
    const editor = editorRef.current;
    const current = leafTab();
    if (
      !editor ||
      !current ||
      current.kind !== "http" ||
      current.requests.length === 0
    )
      return;
    const line = editor.getPosition()?.lineNumber ?? current.requests[0].line;
    let position = 0;
    for (let i = 0; i < current.requests.length; i++) {
      if (current.requests[i].line <= line) position = i;
    }
    useStore.getState().selectRequest(position);
    void useStore.getState().runSelected();
  };

  /**
   * Format the active buffer: selection first, whole file otherwise.
   * `.http` uses the structural/body planner; XML and Markdown use lazy
   * external formatters; JSON/JS/TS/HTML/CSS use Monaco's language
   * services. Failures surface as an error notification; partial
   * skips (e.g. a non-JSON body) become a warning notification.
   */
  const formatIssues = (issues: HttpSkip[]) => {
    if (issues.length === 0) return;
    const shown = issues
      .slice(0, 3)
      .map((issue) =>
        t("editor.format.line", { line: issue.line, reason: issue.reason }),
      );
    const suffix =
      issues.length > 3
        ? t("editor.format.moreIssues", { count: issues.length - 3 })
        : "";
    notify({
      level: "warning",
      title: t("editor.format.partiallyFormatted"),
      detail: `${shown.join(t("editor.format.issueSeparator"))}${suffix}`,
      source: t("source.format"),
    });
  };

  const restorePosition = (
    editor: monaco.editor.IStandaloneCodeEditor,
    model: monaco.editor.ITextModel,
    position: { lineNumber: number; column: number } | null,
  ) => {
    if (!position) return;
    const lineNumber = Math.min(position.lineNumber, model.getLineCount());
    const column = Math.min(position.column, model.getLineMaxColumn(lineNumber));
    editor.setPosition({ lineNumber, column });
  };

  const httpRunFormatter: HttpRunFormatter = (text, kind, eol) => {
    if (kind === "json") return formatJsonBody(text);
    if (kind === "form") return formatFormBody(text, eol);
    return formatXmlText(text, eol);
  };

  const formatBuffer = async () => {
    const editor = editorRef.current;
    const current = leafTab();
    const model = editor?.getModel();
    if (!editor || !current || !model) return;
    const fail = (message: string) => {
      notify({
        level: "error",
        title: t("editor.format.failed"),
        detail: message,
        source: t("source.format"),
      });
    };
    const selection = editor.getSelection();
    const hasSelection = selection !== null && !selection.isEmpty();
    const version = model.getVersionId();
    const before = model.getValue();
    const formatKind = formatterKindForPath(current.path);

    if (formatKind === "http") {
      const result = await formatHttpDocument(
        before,
        model.getEOL(),
        hasSelection && selection
          ? {
              startLine: selection.startLineNumber,
              startColumn: selection.startColumn,
              endLine: selection.endLineNumber,
              endColumn: selection.endColumn,
            }
          : null,
        httpRunFormatter,
      );
      if (model.getVersionId() !== version) {
        notify({
          level: "info",
          title: t("editor.format.cancelled"),
          detail: t("editor.format.documentChanged"),
          source: t("source.format"),
        });
        return;
      }
      if (result.mode === "none") {
        if (result.message) fail(result.message);
        return;
      }
      formatIssues([...result.errors, ...result.skipped]);
      if (result.content !== null && result.content !== before) {
        const position = editor.getPosition();
        editor.executeEdits("httpc.format", [
          { range: model.getFullModelRange(), text: result.content },
        ]);
        restorePosition(editor, model, position);
      } else if (result.edits.length > 0) {
        editor.executeEdits(
          "httpc.format",
          result.edits.map((edit) => ({
            range: new monaco.Range(
              edit.startLine,
              1,
              edit.endLine,
              model.getLineMaxColumn(edit.endLine),
            ),
            text: edit.text,
          })),
        );
      }
      if (result.foldLines.length > 0) {
        useStore
          .getState()
          .requestFold(current.path, result.foldLines, model.getValue());
      }
      return;
    }

    if (formatKind === "monaco") {
      const actionId = hasSelection
        ? "editor.action.formatSelection"
        : "editor.action.formatDocument";
      let action = editor.getAction(actionId);
      if (!action?.isSupported()) {
        // The language mode (and its formatter provider) may register
        // right after the model is created on a tab switch.
        await new Promise((resolve) => window.setTimeout(resolve, 60));
        action = editor.getAction(actionId);
      }
      if (!action?.isSupported()) {
        fail(
          t("editor.format.unsupportedType", {
            language: displayLanguageForPath(current.path),
          }),
        );
        return;
      }
      try {
        await action.run();
      } catch (error) {
        fail(String(error));
      }
      return;
    }

    if (formatKind === "xml" || formatKind === "markdown") {
      const source =
        hasSelection && selection
          ? model.getValueInRange(selection)
          : model.getValue();
      const result =
        formatKind === "xml"
          ? await formatXmlText(source, model.getEOL())
          : await formatMarkdownText(source, model.getEOL());
      if (model.getVersionId() !== version) {
        notify({
          level: "info",
          title: t("editor.format.cancelled"),
          detail: t("editor.format.documentChanged"),
          source: t("source.format"),
        });
        return;
      }
      if (!result.ok) {
        fail(result.reason);
        return;
      }
      const formatted = hasSelection
        ? result.text.replace(/(\r\n|\r|\n)$/, "")
        : result.text;
      if (formatted === source) return;
      const position = editor.getPosition();
      editor.executeEdits("httpc.format", [
        {
          range:
            hasSelection && selection
              ? selection
              : model.getFullModelRange(),
          text: formatted,
        },
      ]);
      if (!hasSelection) restorePosition(editor, model, position);
      return;
    }

    fail(
      t("editor.format.unsupportedType", {
        language: displayLanguageForPath(current.path),
      }),
    );
  };

  // The status bar's 格式化 button drives `formatBuffer` above; only the
  // focused window registers it, so the button always formats the file
  // the user is actually looking at. Ownership is tracked per pane so a
  // deactivating window never clears the newly focused window's
  // registration (effects may run in either order).
  const formatRef = useRef(formatBuffer);
  useEffect(() => {
    formatRef.current = formatBuffer;
  });
  const formatterOwnedRef = useRef(false);
  useEffect(() => {
    if (leafId === activeLeafId) {
      useStore.getState().registerFormatter(() => formatRef.current());
      formatterOwnedRef.current = true;
    } else if (formatterOwnedRef.current) {
      useStore.getState().registerFormatter(null);
      formatterOwnedRef.current = false;
    }
    return () => {
      if (formatterOwnedRef.current) {
        useStore.getState().registerFormatter(null);
        formatterOwnedRef.current = false;
      }
    };
  }, [leafId, activeLeafId]);

  // run_request_key (Ctrl+Enter, "运行当前请求") runs at the cursor;
  // the editor key handler is registered once on mount, so it reads
  // the latest render through this ref (same pattern as formatRef).
  const runAtCursorRef = useRef(runAtCursor);
  useEffect(() => {
    runAtCursorRef.current = runAtCursor;
  });

  const onMount: OnMount = (editor) => {
    editorRef.current = editor;
    registerHttpLanguage();
    registerCompletionProvider();
    registerRunRequestCompletions();
    editor.updateOptions({ glyphMargin: true });

    // IDEA-style: click the glyph in the gutter to run that request.
    // Ctrl+Click on a jumpable token follows it (variables, file refs).
    editor.onMouseDown((event) => {
      if (
        event.target.type === monaco.editor.MouseTargetType.GUTTER_GLYPH_MARGIN
      ) {
        const line = event.target.position?.lineNumber;
        if (!line) return;
        const state = useStore.getState();
        const current = leafTab();
        if (!current || current.kind !== "http") return;
        const position = current.requests.findIndex((r) => r.line === line);
        if (position === -1) return;
        state.selectRequest(position);
        void state.runSelected();
        return;
      }
      // Ctrl+Click (or Cmd on macOS) inside the text area.
      if (
        (event.event.ctrlKey || event.event.metaKey) &&
        event.target.type === monaco.editor.MouseTargetType.CONTENT_TEXT &&
        event.target.position
      ) {
        event.event.preventDefault();
        void followJump(
          event.target.position.lineNumber,
          event.target.position.column,
        );
      }
    });

    editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => {
      void useStore.getState().save();
    });

    // Status-bar Ln/Col: cursor moves plus model swaps (tab switches
    // don't reliably fire a cursor event on their own).
    const syncCursor = () => {
      const pos = editor.getPosition();
      if (pos) useStore.getState().setCursor(pos.lineNumber, pos.column);
    };
    editor.onDidChangeCursorPosition(syncCursor);
    editor.onDidChangeModel(syncCursor);
    syncCursor();

    // Persist per-file cursor + scroll (debounced in editorViews.ts).
    const captureView = () => {
      // Read the window's current tab, not the mount-time one.
      const path = findLeaf(
        useEditorLayout.getState().layout,
        leafId,
      )?.activeTabId;
      const pos = editor.getPosition();
      if (!path || !pos) return;
      rememberEditorView(path, {
        line: pos.lineNumber,
        column: pos.column,
        scrollTop: editor.getScrollTop(),
      });
    };
    editor.onDidChangeCursorPosition(captureView);
    editor.onDidScrollChange(captureView);

    // Configurable run shortcuts (settings → 快捷键). The handler reads
    // the store per event, so rebinding applies without re-registration.
    editor.onKeyDown((event) => {
      const current = useStore.getState().settings;
      if (!current) return;
      const browserEvent = event.browserEvent;
      if (matchesBinding(browserEvent, current.run_request_key)) {
        browserEvent.preventDefault();
        runAtCursorRef.current();
      } else if (matchesBinding(browserEvent, current.run_all_key)) {
        browserEvent.preventDefault();
        void useStore.getState().runAll();
      } else if (matchesBinding(browserEvent, current.format_key)) {
        browserEvent.preventDefault();
        void formatRef.current();
      } else if (matchesBinding(browserEvent, current.trigger_suggest_key)) {
        browserEvent.preventDefault();
        editor.trigger("httpc", "editor.action.triggerSuggest", {});
      }
    });

    editor.focus();
    applyDecorations();
    applyLinkDecorations();
    setEditorReady(true);
  };

  // Re-highlight jumpable tokens whenever the buffer or tab changes.
  // Debounced: fast typing would otherwise rescan the whole buffer and
  // rebuild decorations on every keystroke.
  useEffect(() => {
    const timer = window.setTimeout(applyLinkDecorations, 150);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab?.content, tab?.path]);

  // Apply a cross-file jump once its target tab is active.
  const pendingReveal = useStore((s) => s.pendingReveal);
  useEffect(() => {
    const editor = editorRef.current;
    if (!editor || !pendingReveal || pendingReveal.path !== tab?.path) return;
    const { line, column } = pendingReveal;
    editor.setPosition({ lineNumber: line + 1, column: column + 1 });
    editor.revealLineInCenterIfOutsideViewport(line + 1);
    editor.focus();
    useStore.getState().setPendingReveal(null);
  }, [pendingReveal, tab?.path]);

  // Fold the `<>` groups an auto-insert just created. Monaco's own
  // Imports auto-fold runs only once per model (on open), so new groups
  // need an explicit fold — after the model actually carries the new
  // content (`editor.fold` awaits the latest folding-model recomputation).
  const pendingFold = useStore((s) => s.pendingFold);
  useEffect(() => {
    if (!pendingFold) return;
    const store = useStore.getState();
    const contentOf = (path: string) =>
      store.tabs.find((t) => t.path === path)?.content;
    const editor = editorRef.current;
    if (!editor || pendingFold.path !== tab?.path || contentOf(pendingFold.path) !== pendingFold.content) {
      store.clearPendingFold(pendingFold.seq);
      return;
    }
    const { seq, lines } = pendingFold;
    let cancelled = false;
    const attempt = (tries: number) => {
      if (cancelled) return;
      const state = useStore.getState();
      if (state.tabs.find((t) => t.path === pendingFold.path)?.content !== pendingFold.content) {
        // Edited while waiting — line numbers no longer trustworthy.
        state.clearPendingFold(seq);
        return;
      }
      if (editor.getModel()?.getValue() === pendingFold.content) {
        editor.trigger("httpc", "editor.fold", {
          selectionLines: lines.map((line) => line - 1),
        });
        state.clearPendingFold(seq);
        return;
      }
      if (tries <= 0) {
        state.clearPendingFold(seq); // give up; folding is cosmetic
        return;
      }
      window.setTimeout(() => attempt(tries - 1), 50);
    };
    attempt(50);
    return () => {
      cancelled = true;
    };
  }, [pendingFold, tab?.path]);

  useEffect(() => {
    const editor = editorRef.current;
    if (editor) applyDiagnostics(editor, diagnostics);
  }, [diagnostics]);

  useEffect(() => {
    applyDecorations();
    // Re-apply when the visible tab changes: decorations live on the
    // editor's current model, which is swapped with the tab.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requests, tab?.path]);

  // Store→model content updates (e.g. the `<>` ref insert after a run)
  // arrive as the `value` prop; @monaco-editor/react then does a
  // full-range executeEdits whose default cursor mapping lands at EOF —
  // in a short pane that scroll pushes the top of the file out of view,
  // and the cursor visibly jumps after every run. Apply the sync here
  // instead (layout effect: runs before the Editor's passive value
  // effect, which then sees model === value and skips), preserving
  // cursor and scroll. Tab switches are skipped — the model swap there
  // belongs to the Editor's own path effect.
  const syncedPathRef = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (!tab) {
      syncedPathRef.current = null;
      return;
    }
    const pathChanged = syncedPathRef.current !== tab.path;
    syncedPathRef.current = tab.path;
    const editor = editorRef.current;
    if (pathChanged || !editor) return;
    const model = editor.getModel();
    if (!model || model.getValue() === tab.content) return;
    const position = editor.getPosition();
    const scrollTop = editor.getScrollTop();
    editor.executeEdits("store-sync", [
      {
        range: model.getFullModelRange(),
        text: tab.content,
        forceMoveMarkers: true,
      },
    ]);
    editor.pushUndoStop();
    if (position) editor.setPosition(position);
    editor.setScrollTop(scrollTop);
  }, [tab?.path, tab?.content]);

  useEffect(() => {
    const editor = editorRef.current;
    if (editor == null || selectedIndex == null) return;
    const request =
      requests.find((r) => r.index === selectedIndex) ?? requests[selectedIndex];
    if (!request) return;
    editor.revealLineInCenter(request.line);
    editor.setPosition({ lineNumber: request.line, column: 1 });
    editor.focus();
    // Only selection changes should move the cursor, not list refreshes
    // while typing.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedIndex, tab?.path]);

  // Restore a file's last cursor/scroll from localStorage the first time
  // its model mounts this session. Runs after the synchronous
  // selectedIndex reveal above (rAF), so the persisted view wins on first
  // open; later same-session switches are handled by @monaco-editor/react's
  // in-memory saveViewState. A cross-file jump to the same path is let
  // through to pendingReveal instead.
  const restoredPathsRef = useRef<Set<string>>(new Set());
  useEffect(() => {
    const path = tab?.path;
    if (!path || restoredPathsRef.current.has(path)) return;
    const editor = editorRef.current;
    if (!editor) return;
    if (useStore.getState().pendingReveal?.path === path) return;
    const saved = readEditorView(path);
    if (!saved) {
      restoredPathsRef.current.add(path);
      return;
    }
    const raf = requestAnimationFrame(() => {
      const ed = editorRef.current;
      const model = ed?.getModel();
      if (!ed || !model || restoredPathsRef.current.has(path)) return;
      restoredPathsRef.current.add(path);
      const pos = model.validatePosition({
        lineNumber: saved.line,
        column: saved.column,
      });
      ed.setPosition(pos);
      ed.setScrollTop(saved.scrollTop);
      useStore.getState().setCursor(pos.lineNumber, pos.column);
    });
    return () => cancelAnimationFrame(raf);
  }, [tab?.path, editorReady]);

  // Flush the debounced view-state write before the webview unloads.
  useEffect(() => {
    window.addEventListener("beforeunload", flushEditorViews);
    return () => window.removeEventListener("beforeunload", flushEditorViews);
  }, []);

  // Drop-zone preview for this window, when a tab drag hovers it.
  const previewStyle =
    preview && preview.kind === "split" && preview.leafId === leafId
      ? previewRect(preview.zone)
      : null;

  const renderEditorSurface = () => {
    if (!tab) {
      return (
        <div className="editor-empty">
          <div className="mark">httpc</div>
          <p>{t("editor.emptyTitle")}</p>
          <div className="hint">{t("editor.emptyHint")}</div>
        </div>
      );
    }

    return (
      <>
        <EditorToolbar tab={tab} />
        <div className="monaco-root">
          <Editor
            // JSON tabs (env / session files) get Monaco's official JSON
            // language service: syntax validation + completions for free.
            // Interceptor tabs use Monaco's JS/TS services (the full
            // monaco-editor bundle is loaded in editor/setup.ts).
            language={languageIdForPath(tab.path)}
            theme="httpc-dark"
            value={tab.content}
            path={tab.path}
            // Models are owned by the app store's tab registry and shared
            // across editor windows; disposing one on pane unmount would
            // drop undo history (and could pull a model out from under
            // another pane after a tab move). openPath() disposes stale
            // models explicitly when a closed file is reopened.
            keepCurrentModel
            onChange={(value) => setContent(value ?? "")}
            onMount={onMount}
            options={{
              fontFamily: settings?.font_family ?? DEFAULT_FONT_FAMILY,
              fontSize: settings?.font_size ?? DEFAULT_FONT_SIZE,
              lineHeight: 21,
              minimap: { enabled: false },
              glyphMargin: true,
              automaticLayout: true,
              scrollBeyondLastLine: false,
              renderWhitespace: "none",
              tabSize: 2,
              // `<>` response-ref groups fold by default (Imports kind);
              // spelled out although it is also Monaco's default.
              foldingImportsByDefault: true,
              wordWrap: settings?.word_wrap === false ? "off" : "on",
              smoothScrolling: true,
              padding: { top: 12, bottom: 12 },
              scrollbar: {
                verticalScrollbarSize: 10,
                horizontalScrollbarSize: 10,
              },
            }}
            loading={<div className="editor-empty">{t("editor.loading")}</div>}
          />
        </div>
      </>
    );
  };

  const isMain = leafId === MAIN_LEAF_ID;
  const isFocused = leafId === activeLeafId;

  // The editor is never unmounted while Settings is a tab: the settings
  // surface is rendered above the (hidden) Monaco instance, so cursor,
  // scroll and buffers survive switching between them.
  return (
    <main
      className={`editor-pane${isFocused ? " active-leaf" : ""}`}
      style={style}
      onPointerDownCapture={() => useEditorLayout.getState().setActiveLeaf(leafId)}
    >
      <TabBar leafId={leafId} />
      <div
        className="editor-surface leaf-editor-area"
        data-leaf-editor={leafId}
        hidden={isMain && settingsActive}
      >
        {renderEditorSurface()}
        {previewStyle && (
          <div className="split-preview" style={previewStyle} aria-hidden />
        )}
      </div>
      {isMain && settingsOpen && (
        <div className="settings-surface" hidden={!settingsActive}>
          <ErrorBoundary
            fallback={(error) => (
              <div className="settings-error">
                {t("app.errorBoundaryTitle", { error: String(error) })}
                <div className="hint">{t("app.errorBoundaryHint")}</div>
              </div>
            )}
          >
            <SettingsView />
          </ErrorBoundary>
        </div>
      )}
    </main>
  );
}
