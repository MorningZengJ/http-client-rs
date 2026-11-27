import { parseCurl } from "./curl";
import { parseHar } from "./har";
import { parseOpenApi } from "./openapi";
import { parsePostman } from "./postman";
import type { ImportParseResult, ImportSource } from "./model";

export type {
  ImportedRequest,
  ImportedVariable,
  ImportError,
  ImportErrorCode,
  ImportParseResult,
  ImportResult,
  ImportSource,
  ImportWarning,
  ImportWarningCode,
} from "./model";
export { ERROR_KEYS, WARNING_KEYS } from "./warnings";
export {
  appendHttpText,
  detectEol,
  renderImportedHttp,
  sanitizeFileStem,
  sanitizeRequestName,
  type AppendPosition,
} from "./renderHttp";
export { mergeImportEnvironment } from "./envFile";

/**
 * Parse an import payload. cURL needs the curlconverter WASM runtime and is
 * loaded lazily; the other formats are plain TypeScript.
 */
export function parseImport(
  source: ImportSource,
  text: string,
  fileName?: string,
): Promise<ImportParseResult> {
  switch (source) {
    case "curl":
      return parseCurl(text);
    case "postman":
      return Promise.resolve(parsePostman(text, fileName));
    case "openapi":
      return parseOpenApi(text, fileName);
    case "har":
      return Promise.resolve(parseHar(text, fileName));
  }
}
