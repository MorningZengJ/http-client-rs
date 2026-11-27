import { monaco } from "./setup";
import { registerHttpLanguage } from "./httpLanguage";
import { createTokenizationSupport } from "monaco-editor/languages/features/json/tokenization";

/**
 * Static syntax highlighting for the Logs tab.
 *
 * `monaco.editor.colorize` runs the configured tokenizer and returns
 * HTML with the same `.mtk*` theme classes a Monaco editor uses, but
 * creates no model/view/editor instance. Logs render fully expanded by
 * default, so N logs would otherwise mean N live Monaco editors.
 */

let ready = false;

function ensureColorizer(): void {
  if (ready) return;
  registerHttpLanguage();

  // `colorize` only reads TokenizationRegistry; it never activates
  // Monaco's lazy JSON language feature (json/register.js installs the
  // tokenizer on the first JSON model). Without this, a session that
  // never opened a JSON editor silently falls back to uncolored text.
  // This is the same factory jsonMode.js registers (comments allowed).
  monaco.languages.setTokensProvider("json", createTokenizationSupport(true));
  monaco.editor.setTheme("httpc-dark");
  ready = true;
}

export async function colorizeLogText(
  text: string,
  language: "json" | "xml" | "html",
): Promise<string> {
  ensureColorizer();
  return monaco.editor.colorize(text, language, { tabSize: 4 });
}
