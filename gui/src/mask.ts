/**
 * Display-only masking for sensitive header values in the Exchange
 * header tables (IDEA shows `Cookie: ********` in list views).
 *
 * The stored history / wire truth is untouched — only the rendered
 * text is masked, and copy actions always read the original value.
 * The Cookies tab is the dedicated place to inspect real values, so
 * it bypasses this helper.
 */

const SENSITIVE = new Set([
  "cookie",
  "set-cookie",
  "authorization",
  "proxy-authorization",
  "x-api-key",
]);

export function isSensitiveHeader(name: string): boolean {
  return SENSITIVE.has(name.toLowerCase());
}

/** Header value as shown in the Headers table. */
export function maskHeaderValue(name: string, value: string): string {
  return isSensitiveHeader(name) ? "********" : value;
}
