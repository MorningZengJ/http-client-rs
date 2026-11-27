import i18n from "../i18n";
import type { BodyFormatResult } from "./bodyFormat";

/**
 * Lazily-loaded formatters for languages Monaco 0.57 does not format:
 * XML (`xml-formatter`) and Markdown (Prettier standalone). Both are
 * imported dynamically so they land in separate chunks and cost nothing
 * until the first format.
 */

/** Guard against freezing the UI on very large documents (characters). */
export const MAX_TEXT_FORMAT_CHARS = 1024 * 1024;

type XmlModule = typeof import("xml-formatter");
let xmlModule: Promise<XmlModule> | null = null;

export async function formatXmlText(
  text: string,
  eol: string,
): Promise<BodyFormatResult> {
  if (text.length > MAX_TEXT_FORMAT_CHARS) {
    return { ok: false, reason: i18n.t("editor.formatter.xmlTooLarge") };
  }
  xmlModule ??= import("xml-formatter");
  const xmlFormat = (await xmlModule).default;
  try {
    return {
      ok: true,
      text: xmlFormat(text, {
        indentation: "  ",
        lineSeparator: eol,
        collapseContent: true,
        throwOnFailure: true,
      }),
    };
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    return { ok: false, reason: i18n.t("editor.formatter.xmlParseFailed", { reason }) };
  }
}

type PrettierModules = [
  typeof import("prettier/standalone"),
  typeof import("prettier/plugins/markdown"),
];
let prettierModules: Promise<PrettierModules> | null = null;

export async function formatMarkdownText(
  text: string,
  eol: string,
): Promise<BodyFormatResult> {
  if (text.length > MAX_TEXT_FORMAT_CHARS) {
    return { ok: false, reason: i18n.t("editor.formatter.markdownTooLarge") };
  }
  prettierModules ??= Promise.all([
    import("prettier/standalone"),
    import("prettier/plugins/markdown"),
  ]);
  const [prettier, markdown] = await prettierModules;
  try {
    const formatted = await prettier.format(text, {
      parser: "markdown",
      plugins: [markdown],
      proseWrap: "preserve",
      endOfLine: eol === "\r\n" ? "crlf" : "lf",
    });
    return { ok: true, text: formatted };
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    return { ok: false, reason: i18n.t("editor.formatter.markdownParseFailed", { reason }) };
  }
}
