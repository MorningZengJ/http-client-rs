import { useEffect, useRef } from "react";
import Editor, { type OnMount } from "@monaco-editor/react";
import { useStore } from "../store";
import { applyDiagnostics, registerCompletionProvider } from "../editor/markers";
import { LANGUAGE_ID, registerHttpLanguage } from "../editor/httpLanguage";
import { monaco } from "../editor/setup";

export function EditorPane() {
  const filePath = useStore((s) => s.filePath);
  const content = useStore((s) => s.content);
  const setContent = useStore((s) => s.setContent);
  const diagnostics = useStore((s) => s.diagnostics);
  const selectedIndex = useStore((s) => s.selectedIndex);
  const requests = useStore((s) => s.requests);

  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);

  const onMount: OnMount = (editor) => {
    editorRef.current = editor;
    registerHttpLanguage();
    registerCompletionProvider();
    // Ctrl/Cmd+S → save
    editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => {
      void useStore.getState().save();
    });
    editor.focus();
  };

  // Push diagnostics into Monaco whenever they change.
  useEffect(() => {
    const editor = editorRef.current;
    if (editor) applyDiagnostics(editor, diagnostics);
  }, [diagnostics]);

  // Reveal the selected request in the editor.
  useEffect(() => {
    const editor = editorRef.current;
    if (editor == null || selectedIndex == null) return;
    const request = requests.find((r) => r.index === selectedIndex) ?? requests[selectedIndex];
    if (!request) return;
    editor.revealLineInCenter(request.line);
    editor.setPosition({ lineNumber: request.line, column: 1 });
    editor.focus();
    // `requests` intentionally omitted: only selection changes should move
    // the cursor, not list refreshes while typing.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedIndex]);

  if (!filePath) {
    return (
      <main className="editor-pane empty">
        <div className="empty-hint">
          <h2>httpc</h2>
          <p>Open a .http file to start sending requests.</p>
        </div>
      </main>
    );
  }

  return (
    <main className="editor-pane">
      <Editor
        language={LANGUAGE_ID}
        theme="httpc-dark"
        value={content}
        path={filePath}
        onChange={(value) => setContent(value ?? "")}
        onMount={onMount}
        options={{
          fontSize: 13,
          minimap: { enabled: false },
          automaticLayout: true,
          scrollBeyondLastLine: false,
          renderWhitespace: "none",
          tabSize: 2,
          wordWrap: "on",
          smoothScrolling: true,
        }}
        loading={<div className="empty-hint">Loading editor…</div>}
      />
    </main>
  );
}
