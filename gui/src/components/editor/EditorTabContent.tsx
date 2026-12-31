import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Editor, { type OnMount } from "@monaco-editor/react";
import { useTranslation } from "react-i18next";
import { useStore, type OpenTab } from "../../store";
import { api } from "../../api";
import { EditorToolbar } from "../EditorToolbar";
import { RequestIntentionMenu, type IntentionAnchor } from "../RequestIntentionMenu";
import { VariableEnvMenu, type VariableEnvAnchor } from "../VariableEnvMenu";
import { registerCompletionProvider } from "../../editor/markers";
import { registerRunRequestCompletions } from "../../editor/interceptorHints";
import { registerHttpLanguage } from "../../editor/httpLanguage";
import { modelUriForPath } from "../../editor/modelUri";
import { formatFormBody, formatJsonBody } from "../../editor/bodyFormat";
import { formatHttpDocument, type HttpRunFormatter, type HttpSkip } from "../../editor/httpFormat";
import { formatMarkdownText, formatXmlText } from "../../editor/externalFormat";
import {
  displayLanguageForPath,
  formatterKindForPath,
  languageIdForPath,
} from "../../editor/fileLanguage";
import {
  isResponseReferenceLine,
  tokenAt,
  tokensInLine,
  variableTokenAt,
  variableTokensInLine,
  type VariableToken,
} from "../../editor/jump";
import { planVariableJump } from "../../editor/variableJump";
import { requestAtLine } from "../../editor/requestAtLine";
import { buildInheritedHeaderZone, inheritedHeaderJumpTarget } from "../../editor/inheritedHeaders";
import { monacoActionFor } from "../../keymap/commands";
import { matchCommand, resolveKeymap } from "../../keymap/keymap";
import { installMonacoShadowRules } from "../../keymap/monaco";
import { monaco } from "../../editor/setup";
import { flushEditorViews, rememberEditorView } from "../../editorViews";
import { notify } from "../../notifications";
import { samePath } from "../../path";
import type { InheritedHeader, VariableDefinition, VariableEnvironment } from "../../types";
import { useDiagnosticsSync } from "./hooks/useDiagnosticsSync";
import { useEditorViewRestore } from "./hooks/useEditorViewRestore";
import { useFormatRegistration } from "./hooks/useFormatRegistration";
import { usePendingFold } from "./hooks/usePendingFold";
import { usePendingReveal } from "./hooks/usePendingReveal";
import { useSelectionReveal } from "./hooks/useSelectionReveal";
import { useStoreModelSync } from "./hooks/useStoreModelSync";

const DEFAULT_FONT_FAMILY = "'JetBrains Mono', ui-monospace, 'Cascadia Code', Consolas, monospace";
const DEFAULT_FONT_SIZE = 13;

export function EditorTabContent({ path }: { path: string }) {
  const { t, i18n } = useTranslation();
  const storeTab = useStore((s) => s.tabs.find((candidate) => candidate.path === path) ?? null);
  const setContentAt = useStore((s) => s.setContentAt);
  const settings = useStore((s) => s.settings);
  const setCursor = useStore((s) => s.setCursor);
  // The status bar's formatter belongs to the globally active file, not
  // to every tabset's selected tab (several panes can have one).
  const isActiveFile = useStore((s) => s.activePath === path);

  const selectedIndex = storeTab?.selectedIndex ?? null;
  const requests = storeTab?.requests ?? [];
  const diagnostics = storeTab?.diagnostics ?? [];
  const inheritedHeaders = storeTab?.inheritedHeaders ?? [];

  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  // Monaco keybinding rules are global; each editor registers shadow
  // rules scoped to its own `editorId` and must release them on unmount.
  const shadowRulesRef = useRef<monaco.IDisposable | null>(null);
  useEffect(
    () => () => {
      shadowRulesRef.current?.dispose();
      shadowRulesRef.current = null;
    },
    [],
  );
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
  // Monaco view-zone ids for the inherited-header preview, per editor.
  // View zones die with the model; the ids are only valid until then.
  const ghostZoneIdsRef = useRef<string[]>([]);
  // A hidden/not-yet-laid-out editor can reject changeViewZones; retry on
  // the next layout pass instead of losing the preview.
  const ghostRetryRef = useRef(false);
  // Open intention popup (Alt+Enter): the request under the caret plus
  // its pixel position inside .monaco-root; null = closed.
  const [intentMenu, setIntentMenu] = useState<IntentionAnchor | null>(null);
  // Variable environment menu (Ctrl+Click on {{var}} without a usable
  // active environment): the clicked token plus the environments that
  // define it; null = closed.
  const [variableMenu, setVariableMenu] = useState<VariableEnvAnchor | null>(null);
  const monacoRootRef = useRef<HTMLDivElement | null>(null);

  // Stable Monaco props: `@monaco-editor/react` re-applies `options` and
  // re-subscribes `onChange` whenever their identity changes, so a fresh
  // object/closure per render would run `updateOptions` on every
  // keystroke.
  const editorOptions = useMemo<monaco.editor.IStandaloneEditorConstructionOptions>(
    () => ({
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
      // Standalone themes default this off; the header-rule tooling
      // paints known vs custom header names via semantic tokens.
      "semanticHighlighting.enabled": true,
      scrollbar: {
        verticalScrollbarSize: 10,
        horizontalScrollbarSize: 10,
      },
    }),
    [settings?.font_family, settings?.font_size, settings?.word_wrap],
  );

  const handleChange = useCallback(
    (value: string | undefined) => setContentAt(path, value ?? ""),
    [path, setContentAt],
  );

  /** Fresh read of this tab's store record. Handlers registered once on
   *  mount must not close over the render-time record — content and
   *  state change without re-registering them. */
  const tabOfPath = () =>
    useStore.getState().tabs.find((candidate) => candidate.path === path) ?? null;

  // Race-free: called from onMount (which may fire after React effects)
  // and from the requests effect.
  const applyDecorations = () => {
    const editor = editorRef.current;
    const model = editor?.getModel();
    if (!editor || !model) return;
    const uri = model.uri.toString();
    const stale = decorationsRef.current.get(uri) ?? [];
    const current = tabOfPath();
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
  // Header-rule files only offer variables: `>>`/`<` have no meaning
  // there and would misclassify ordinary YAML/TOML lines.
  const applyLinkDecorations = () => {
    const editor = editorRef.current;
    const model = editor?.getModel();
    if (!editor || !model) return;
    const uri = model.uri.toString();
    const stale = linkDecorationsRef.current.get(uri) ?? [];
    const current = tabOfPath();
    const jumpable = current?.kind === "http" || current?.kind === "headers";
    if (!current || !jumpable) {
      const cleared = model.deltaDecorations(stale, []);
      linkDecorationsRef.current.set(uri, cleared);
      return;
    }
    const scan = current.kind === "headers" ? variableTokensInLine : tokensInLine;
    const next = model.deltaDecorations(
      stale,
      current.content.split("\n").flatMap((line, index) =>
        scan(line).map((token) => ({
          range: new monaco.Range(index + 1, token.start + 1, index + 1, token.end + 1),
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

  // Inherited `.headers.*` preview: view zones sit between real lines, so
  // they never add document lines or gutter numbers. Monaco positions the
  // `view-zones` container inside the text area already, so the rows start
  // aligned with code text without extra padding. The content rows are
  // non-interactive (pointer-events: none + suppressMouseDown): the mouse
  // cannot select them and the keyboard cannot focus them. The zone's
  // gutter node carries one jump button per row, pointing at the winning
  // rule's value.
  const applyHeaderGhosts = () => {
    const editor = editorRef.current;
    const model = editor?.getModel();
    if (!editor || !model) return;
    const current = tabOfPath();
    const blocks = current?.kind === "http" ? (current.inheritedHeaders ?? []) : [];
    const lineHeight = editor.getOption(monaco.editor.EditorOption.lineHeight);
    const fontInfo = editor.getOption(monaco.editor.EditorOption.fontInfo);
    try {
      editor.changeViewZones((accessor) => {
        for (const id of ghostZoneIdsRef.current) accessor.removeZone(id);
        ghostZoneIdsRef.current = [];
        const lineCount = model.getLineCount();
        for (const block of blocks) {
          if (block.headers.length === 0) continue;
          // A preview computed before the latest edit can point past the
          // buffer; skip it instead of pinning the ghost to the wrong line.
          if (block.header_end_line < 1 || block.header_end_line > lineCount) continue;
          const { domNode, marginDomNode, heightInLines } = buildInheritedHeaderZone(block, {
            fontFamily: fontInfo.fontFamily,
            fontSize: fontInfo.fontSize,
            lineHeight,
            overrideLabel: t("editor.inheritedHeaders.override"),
            jumpLabel: (header) => t("editor.inheritedHeaders.jumpToValue", { file: header.file }),
            onJump: (header) => void jumpToInheritedHeader(header),
          });
          ghostZoneIdsRef.current.push(
            accessor.addZone({
              afterLineNumber: block.header_end_line,
              heightInLines,
              domNode,
              marginDomNode,
              suppressMouseDown: true,
            }),
          );
        }
      });
      ghostRetryRef.current = false;
    } catch {
      // The editor may not have a view model yet (hidden tab); the next
      // layout event retries.
      ghostRetryRef.current = true;
    }
  };

  // Anchor the environment picker at the clicked token inside
  // `.monaco-root`. The lookup is async, so callers verify the tab/model
  // did not change before calling this.
  const openVariableMenu = (
    editor: monaco.editor.IStandaloneCodeEditor,
    lineNumber: number,
    token: VariableToken,
    candidates: VariableEnvironment[],
  ) => {
    const visible = editor.getScrolledVisiblePosition({
      lineNumber,
      column: token.start + 1,
    });
    const rootRect = monacoRootRef.current?.getBoundingClientRect();
    if (!visible || !rootRect) return;
    const containerRect = editor.getContainerDomNode().getBoundingClientRect();
    setVariableMenu({
      name: token.name,
      candidates,
      top: visible.top + containerRect.top - rootRect.top,
      left: visible.left + containerRect.left - rootRect.left,
    });
  };

  // Resolve a variable click: a selected environment jumps straight to
  // its definition; without one (or when the selected environment does
  // not define the name) the user picks one of the defining environments
  // from the menu. Header-rule files have no active environment, so they
  // always open the picker — and never consult the .http in-file rule
  // resolver, which would misread YAML/TOML `>` lines as extract rules.
  const followVariable = async (
    tab: OpenTab,
    editor: monaco.editor.IStandaloneCodeEditor,
    model: monaco.editor.ITextModel,
    lineNumber: number,
    token: VariableToken,
  ) => {
    if (tab.kind === "http") {
      const plan = await planVariableJump(api, {
        path: tab.path,
        content: tab.content,
        name: token.name,
        activeEnv: tab.activeEnv,
      });
      // The lookup is async: a tab/model switch may have happened. Never
      // jump or open the menu over a different buffer.
      if (tabOfPath()?.path !== tab.path || editorRef.current?.getModel() !== model) return;
      if (plan.kind === "jump") {
        await revealVariable(plan.target);
        return;
      }
      if (plan.kind === "menu") openVariableMenu(editor, lineNumber, token, plan.candidates);
      return;
    }

    const candidates = await api.variableEnvironments(tab.path, token.name);
    if (candidates.length === 0) return; // unknown/dynamic: silent no-op
    if (tabOfPath()?.path !== tab.path || editorRef.current?.getModel() !== model) return;
    openVariableMenu(editor, lineNumber, token, candidates);
  };

  // Reveal a variable definition (direct jump or menu pick). Mirrors the
  // cross-file jump path in followJump, but clears a stale pendingReveal
  // when the target tab could not be opened (openPath reports instead of
  // throwing).
  const revealVariable = async (target: VariableDefinition) => {
    setVariableMenu(null);
    const editor = editorRef.current;
    if (editor && samePath(target.file, path)) {
      editor.setPosition({ lineNumber: target.line + 1, column: target.column + 1 });
      editor.revealLineInCenterIfOutsideViewport(target.line + 1);
      editor.focus();
      return;
    }
    const state = useStore.getState();
    state.setPendingReveal({ path: target.file, line: target.line, column: target.column });
    await state.openPath(target.file);
    if (!useStore.getState().tabs.some((tab) => tab.path === target.file)) {
      useStore.getState().setPendingReveal(null);
    }
  };

  // Gutter jump on an inherited-header row: reveal the raw value in the
  // winning `.headers.*` file. Mirrors revealVariable's cross-file path,
  // including clearing a stale pendingReveal when the tab cannot open.
  const jumpToInheritedHeader = async (header: InheritedHeader) => {
    if (!header.file) return;
    const target = inheritedHeaderJumpTarget(header);
    const state = useStore.getState();
    state.setPendingReveal(target);
    await state.openPath(target.path);
    if (!useStore.getState().tabs.some((tab) => tab.path === target.path)) {
      useStore.getState().setPendingReveal(null);
    }
  };

  // Follow a jump: resolve the token against the backend, then either
  // move the cursor (same file) or open the target and remember the
  // position for the editor to apply once the tab is active.
  const followJump = async (lineNumber: number, column: number) => {
    const state = useStore.getState();
    const tab = tabOfPath();
    const editor = editorRef.current;
    const model = editor?.getModel();
    if (!tab || !editor || !model) return;
    if (tab.kind === "headers") {
      const token = variableTokenAt(model.getLineContent(lineNumber), column - 1);
      if (token) await followVariable(tab, editor, model, lineNumber, token);
      return;
    }
    if (tab.kind !== "http") return;
    const line = model.getLineContent(lineNumber);
    const token = tokenAt(line, column - 1);
    if (!token) return;

    if (token.kind === "variable") {
      await followVariable(tab, editor, model, lineNumber, token);
      return;
    }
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
  };

  // Run the request at the cursor (run_request, Ctrl+Enter by default):
  // same
  // line→request rule as the gutter, walking back to the nearest
  // request at/above the cursor instead of requiring an exact line.
  const runAtCursor = () => {
    const editor = editorRef.current;
    const current = tabOfPath();
    if (!editor || !current || current.kind !== "http" || current.requests.length === 0) return;
    const line = editor.getPosition()?.lineNumber ?? current.requests[0].line;
    let position = 0;
    for (let i = 0; i < current.requests.length; i++) {
      if (current.requests[i].line <= line) position = i;
    }
    useStore.getState().selectRequest(position);
    void useStore.getState().runSelected();
  };

  // Alt+Enter on a request line opens the intention menu (run / switch
  // environment / copy as cURL). STRICT line match: the cursor must be
  // on the request's own line — no walk-back, so editing a header or
  // body line never pops a menu about the request above it. The caret's
  // visible position is relative to the editor container (Monaco adds
  // no page offsets), so it is translated into .monaco-root space where
  // the popup's anchor is absolutely positioned.
  const openIntentMenu = () => {
    const editor = editorRef.current;
    const current = tabOfPath();
    if (!editor || !current || current.kind !== "http") return;
    const position = editor.getPosition();
    if (!position) return;
    const request = requestAtLine(current.requests, position.lineNumber);
    if (!request) return;
    const visible = editor.getScrolledVisiblePosition(position);
    const rootRect = monacoRootRef.current?.getBoundingClientRect();
    if (!visible || !rootRect) return;
    const containerRect = editor.getContainerDomNode().getBoundingClientRect();
    setIntentMenu({
      requestIndex: request.index,
      line: request.line,
      top: visible.top + containerRect.top - rootRect.top,
      left: visible.left + containerRect.left - rootRect.left,
    });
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
      .map((issue) => t("editor.format.line", { line: issue.line, reason: issue.reason }));
    const suffix =
      issues.length > 3 ? t("editor.format.moreIssues", { count: issues.length - 3 }) : "";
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
    const current = tabOfPath();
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
        useStore.getState().requestFold(current.path, result.foldLines, model.getValue());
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
        hasSelection && selection ? model.getValueInRange(selection) : model.getValue();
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
      const formatted = hasSelection ? result.text.replace(/(\r\n|\r|\n)$/, "") : result.text;
      if (formatted === source) return;
      const position = editor.getPosition();
      editor.executeEdits("httpc.format", [
        {
          range: hasSelection && selection ? selection : model.getFullModelRange(),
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

  const formatRef = useFormatRegistration(formatBuffer, isActiveFile);

  // run_request (Ctrl+Enter by default, "运行当前请求") runs at the cursor;
  // the editor key handler is registered once on mount, so it reads
  // the latest render through this ref (same pattern as formatRef).
  const runAtCursorRef = useRef(runAtCursor);
  useEffect(() => {
    runAtCursorRef.current = runAtCursor;
  });

  // Same one-registration pattern: the keydown handler reads the latest
  // trigger through this ref.
  const openIntentMenuRef = useRef(openIntentMenu);
  useEffect(() => {
    openIntentMenuRef.current = openIntentMenu;
  });

  const onMount: OnMount = (editor) => {
    editorRef.current = editor;
    registerHttpLanguage();
    registerCompletionProvider();
    registerRunRequestCompletions();
    editor.updateOptions({ glyphMargin: true });

    // Replace Monaco's native chords for the managed editing commands
    // with per-editor no-op shadows; `onKeyDown` below dispatches the
    // user's bindings instead. Other Monaco instances keep their
    // defaults (the rules are scoped by `editorId`).
    shadowRulesRef.current?.dispose();
    shadowRulesRef.current = installMonacoShadowRules(monaco, editor);

    // IDEA-style: click the glyph in the gutter to run that request.
    // Ctrl+Click on a jumpable token follows it (variables, file refs).
    editor.onMouseDown((event) => {
      if (event.target.type === monaco.editor.MouseTargetType.GUTTER_GLYPH_MARGIN) {
        const line = event.target.position?.lineNumber;
        if (!line) return;
        const state = useStore.getState();
        const current = tabOfPath();
        if (!current) return;
        // Interceptor tab: any gutter click runs the standalone
        // preview (the toolbar's 运行脚本 is the visible affordance).
        if (current.kind === "interceptor") {
          void state.runScript();
          return;
        }
        if (current.kind !== "http") return;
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
        void followJump(event.target.position.lineNumber, event.target.position.column);
      }
    });

    // Configurable editor shortcuts (settings → 快捷键). Bindings are
    // read per event, so rebinding applies without re-registration.
    // Ctrl+S is handled by the global dispatcher (works outside the
    // editor too), so it is deliberately absent here.
    editor.onKeyDown((event) => {
      const browserEvent = event.browserEvent;
      const keymap = resolveKeymap(useStore.getState().settings);
      const command = matchCommand(browserEvent, "editor", keymap);
      if (!command) return;
      // Monaco's keybinding service does not check defaultPrevented and
      // listens on the container: stopping propagation here is what
      // keeps a rebound chord from also running its native action.
      browserEvent.preventDefault();
      browserEvent.stopPropagation();
      switch (command) {
        case "run_request":
          runAtCursorRef.current();
          break;
        case "run_all":
          void useStore.getState().runAll();
          break;
        case "format":
          void formatRef.current();
          break;
        case "trigger_suggest":
          editor.trigger("httpc", "editor.action.triggerSuggest", {});
          break;
        case "request_intention":
          openIntentMenuRef.current();
          break;
        default: {
          const actionId = monacoActionFor(command);
          if (!actionId) break;
          const action = editor.getAction(actionId);
          if (action) void action.run();
          else editor.trigger("httpc", actionId, {});
        }
      }
    });

    // Status-bar Ln/Col: cursor moves plus model swaps (tab switches
    // don't reliably fire a cursor event on their own).
    const syncCursor = () => {
      const pos = editor.getPosition();
      if (pos) setCursor(pos.lineNumber, pos.column);
    };
    editor.onDidChangeCursorPosition(syncCursor);
    editor.onDidChangeModel(syncCursor);
    syncCursor();

    // Persist per-file cursor + scroll (debounced in editorViews.ts).
    const captureView = () => {
      const pos = editor.getPosition();
      if (!pos) return;
      rememberEditorView(path, {
        line: pos.lineNumber,
        column: pos.column,
        scrollTop: editor.getScrollTop(),
      });
    };
    editor.onDidChangeCursorPosition(captureView);
    editor.onDidScrollChange(captureView);

    // The intention popup anchors to the caret: a cursor move, a scroll
    // or a model swap (tab switch) all invalidate the anchor and close it.
    // The variable environment menu anchors to the clicked token, but a
    // scroll/model swap invalidates it the same way (its own click-time
    // cursor change is dispatched before this handler can run).
    editor.onDidChangeCursorPosition(() => {
      setIntentMenu(null);
      setVariableMenu(null);
    });
    editor.onDidScrollChange(() => {
      setIntentMenu(null);
      setVariableMenu(null);
    });
    editor.onDidChangeModel(() => {
      setIntentMenu(null);
      setVariableMenu(null);
    });

    // Inherited-header view zones are dropped with the model and may be
    // rejected by a hidden/not-yet-laid-out editor; retry on the next
    // layout pass and after a model swap.
    editor.onDidLayoutChange(() => {
      if (ghostRetryRef.current) applyHeaderGhosts();
    });
    editor.onDidChangeModel(() => {
      ghostZoneIdsRef.current = [];
      requestAnimationFrame(applyHeaderGhosts);
    });
    editor.onDidChangeConfiguration((event) => {
      if (
        event.hasChanged(monaco.editor.EditorOption.fontInfo) ||
        event.hasChanged(monaco.editor.EditorOption.lineHeight)
      ) {
        applyHeaderGhosts();
      }
    });

    editor.focus();
    applyDecorations();
    applyLinkDecorations();
    applyHeaderGhosts();
    setEditorReady(true);
  };

  // Re-highlight jumpable tokens whenever the buffer or tab changes.
  // Debounced: fast typing would otherwise rescan the whole buffer and
  // rebuild decorations on every keystroke.
  useEffect(() => {
    const timer = window.setTimeout(applyLinkDecorations, 150);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [storeTab?.content, storeTab?.path]);

  // Re-render inherited-header zones when the preview, tab or locale
  // changes. The store already debounces the IPC; applying is idempotent.
  useEffect(() => {
    if (!editorReady) return;
    applyHeaderGhosts();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [inheritedHeaders, storeTab?.path, editorReady, i18n.resolvedLanguage]);

  usePendingReveal(path, editorRef, editorReady);

  usePendingFold(path, editorRef);

  useDiagnosticsSync(diagnostics, editorRef);

  // The buffer changed under an open popup: the request list (and the
  // line numbers) may shift, so the anchor is stale.
  useEffect(() => {
    setIntentMenu(null);
    setVariableMenu(null);
  }, [storeTab?.content, storeTab?.path]);

  // While the popup is open it owns focus (Mantine's trapFocus), so the
  // editor dispatcher never sees further keystrokes. Escape closes and
  // restores editor focus; Alt+Enter recomputes the anchor in place
  // (the caret cannot have moved while focus is in the menu). Both are
  // handled at capture so they also run before Mantine's own handlers —
  // notably its keydown clickOutside rule, which would otherwise close
  // the popup before the re-trigger can land.
  useEffect(() => {
    if (!intentMenu) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setIntentMenu(null);
        editorRef.current?.focus();
      } else if (
        event.key === "Enter" &&
        event.altKey &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.shiftKey
      ) {
        event.preventDefault();
        event.stopPropagation();
        openIntentMenuRef.current();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [intentMenu]);

  // The variable environment menu owns focus while open; Escape closes
  // it and restores the editor caret, matching the intention menu.
  useEffect(() => {
    if (!variableMenu) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      setVariableMenu(null);
      editorRef.current?.focus();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [variableMenu]);

  useEffect(() => {
    applyDecorations();
    // Re-apply when the visible tab changes: decorations live on the
    // editor's current model, which is swapped with the tab.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [requests, storeTab?.path]);

  useStoreModelSync(path, storeTab?.content ?? null, editorRef, editorReady);

  useSelectionReveal(path, requests, selectedIndex, editorRef);

  useEditorViewRestore(path, editorRef, editorReady, setCursor);

  // Flush the debounced view-state write before the webview unloads.
  useEffect(() => {
    window.addEventListener("beforeunload", flushEditorViews);
    return () => window.removeEventListener("beforeunload", flushEditorViews);
  }, []);

  if (!storeTab) {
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
      <EditorToolbar tab={storeTab} />
      <div className="monaco-root" ref={monacoRootRef}>
        <Editor
          // JSON tabs (env / session files) get Monaco's official JSON
          // language service: syntax validation + completions for free.
          // Interceptor tabs use Monaco's JS/TS services (the full
          // monaco-editor bundle is loaded in editor/setup.ts).
          language={languageIdForPath(path)}
          theme="httpc-dark"
          value={storeTab.content}
          // Normalized URI (file:///C:/...) so schema `fileMatch` globs
          // also work on Windows; model disposal uses the same helper.
          path={modelUriForPath(path)}
          // Models are owned by the app store's tab registry and shared
          // across editor tabs; disposing one on unmount would drop undo
          // history (and could pull a model out from under another tab
          // after a tab move). openPath() disposes stale models explicitly
          // when a closed file is reopened.
          keepCurrentModel
          onChange={handleChange}
          onMount={onMount}
          options={editorOptions}
          loading={<div className="editor-empty">{t("editor.loading")}</div>}
        />
        {storeTab.kind === "http" && (
          <RequestIntentionMenu
            anchor={intentMenu}
            tab={storeTab}
            onClose={() => setIntentMenu(null)}
          />
        )}
        {(storeTab.kind === "headers" || storeTab.kind === "http") && (
          <VariableEnvMenu
            anchor={variableMenu}
            onPick={(candidate) => void revealVariable(candidate)}
            onClose={() => setVariableMenu(null)}
          />
        )}
      </div>
    </>
  );
}
