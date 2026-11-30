import Editor from "@monaco-editor/react";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { useStore } from "../store";
import { registerHttpLanguage } from "../editor/httpLanguage";

// Register language + theme at module load so `httpc-dark` exists
// before the first viewer instance mounts (same pattern as TabContent).
registerHttpLanguage();

const DEFAULT_FONT_FAMILY =
  "'JetBrains Mono', ui-monospace, 'Cascadia Code', Consolas, monospace";
const DEFAULT_FONT_SIZE = 13;

/** JSON → `json`, markup → `xml`, everything else → plain text. */
function detectLanguage(text: string): string {
  const head = text.trimStart();
  if (head.startsWith("{") || head.startsWith("[")) return "json";
  if (head.startsWith("<")) return "xml";
  return "plaintext";
}

interface Props {
  /** Fully-decoded body text (pretty or raw — caller decides). */
  text: string;
}

/**
 * Read-only Monaco viewer for request/response bodies — a thin wrapper
 * over the already-bundled editor, so JSON bodies inherit syntax
 * highlighting, line numbers, folding and Ctrl+F find for free
 * (`httpc-dark` theme matches the main .http editor).
 */
export function BodyViewer({ text }: Props) {
  const { t } = useTranslation();
  const settings = useStore((s) => s.settings);
  const language = useMemo(() => detectLanguage(text), [text]);

  return (
    <div className="body-viewer">
      <Editor
        height="100%"
        language={language}
        theme="httpc-dark"
        value={text}
        options={{
          readOnly: true,
          domReadOnly: true,
          fontFamily: settings?.font_family ?? DEFAULT_FONT_FAMILY,
          fontSize: settings?.font_size ?? DEFAULT_FONT_SIZE,
          lineHeight: 20,
          minimap: { enabled: false },
          lineNumbers: "on",
          folding: true,
          showFoldingControls: "mouseover",
          glyphMargin: false,
          renderLineHighlight: "none",
          renderWhitespace: "none",
          overviewRulerLanes: 0,
          scrollBeyondLastLine: false,
          smoothScrolling: true,
          padding: { top: 8, bottom: 8 },
          wordWrap: "off",
          fixedOverflowWidgets: true,
          // No editing affordances: selection + Ctrl+C still work.
          contextmenu: false,
          scrollbar: {
            verticalScrollbarSize: 10,
            horizontalScrollbarSize: 10,
          },
        }}
        loading={<div className="resp-empty">{t("bodyViewer.loading")}</div>}
      />
    </div>
  );
}
