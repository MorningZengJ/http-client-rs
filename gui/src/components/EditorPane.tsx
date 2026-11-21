import { useEffect, useRef } from "react";
import Editor, { type OnMount } from "@monaco-editor/react";
import { useStore } from "../store";
import { applyDiagnostics, registerCompletionProvider } from "../editor/markers";
import { LANGUAGE_ID, registerHttpLanguage } from "../editor/httpLanguage";
import { monaco } from "../editor/setup";

// Register language + theme at module load so they exist before the
// Editor component creates its instance (theme="httpc-dark").
registerHttpLanguage();

export function EditorPane() {
  const filePath = useStore((s) => s.filePath);
  const content = useStore((s) => s.content);
  const setContent = useStore((s) => s.setContent);
  const diagnostics = useStore((s) => s.diagnostics);
  const selectedIndex = useStore((s) => s.selectedIndex);
  const requests = useStore((s) => s.requests);

  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  const decorationsRef = useRef<monaco.editor.IEditorDecorationsCollection | null>(null);

  // Race-free: called from onMount (which may fire after React effects)
  // and from the requests effect.
  const applyDecorations = () => {
    const editor = editorRef.current;
    if (!editor) return;
    if (!decorationsRef.current) {
      decorationsRef.current = editor.createDecorationsCollection([]);
    }
    const current = useStore.getState().requests;
    decorationsRef.current.set(
      current.map((request) => ({
        range: new monaco.Range(request.line, 1, request.line, 1),
        options: {
          glyphMarginClassName: "run-glyph",
          glyphMarginHoverMessage: {
            value: `Run **${request.name ?? request.url}**`,
          },
        },
      })),
    );
  };

  const onMount: OnMount = (editor) => {
    editorRef.current = editor;
    registerHttpLanguage();
    registerCompletionProvider();
    editor.updateOptions({ glyphMargin: true });

    // IDEA-style: click the glyph in the gutter to run that request.
    editor.onMouseDown((event) => {
      if (
        event.target.type !== monaco.editor.MouseTargetType.GUTTER_GLYPH_MARGIN
      ) {
        return;
      }
      const line = event.target.position?.lineNumber;
      if (!line) return;
      const state = useStore.getState();
      const position = state.requests.findIndex((r) => r.line === line);
      if (position === -1) return;
      state.selectRequest(position);
      void state.runSelected();
    });

    editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => {
      void useStore.getState().save();
    });
    editor.focus();
    applyDecorations();
  };

  useEffect(() => {
    const editor = editorRef.current;
    if (editor) applyDiagnostics(editor, diagnostics);
  }, [diagnostics]);

  useEffect(() => {
    applyDecorations();
  }, [requests]);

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
  }, [selectedIndex]);

  if (!filePath) {
    return (
      <main className="editor-pane">
        <div className="editor-empty">
          <div className="mark">httpc</div>
          <p>Open a .http file to start sending requests.</p>
          <div className="hint">Add a folder in the workspace, or Open…</div>
        </div>
      </main>
    );
  }

  return (
    <main className="editor-pane">
      <div className="monaco-root">
        <Editor
          language={LANGUAGE_ID}
          theme="httpc-dark"
          value={content}
          path={filePath}
          onChange={(value) => setContent(value ?? "")}
          onMount={onMount}
          options={{
            fontFamily:
              "'JetBrains Mono', ui-monospace, 'Cascadia Code', Consolas, monospace",
            fontSize: 13,
            lineHeight: 21,
            minimap: { enabled: false },
            glyphMargin: true,
            automaticLayout: true,
            scrollBeyondLastLine: false,
            renderWhitespace: "none",
            tabSize: 2,
            wordWrap: "on",
            smoothScrolling: true,
            padding: { top: 12, bottom: 12 },
            scrollbar: {
              verticalScrollbarSize: 10,
              horizontalScrollbarSize: 10,
            },
          }}
          loading={<div className="editor-empty">Loading editor…</div>}
        />
      </div>
    </main>
  );
}
