import type { HttpRequest } from "./types";

/**
 * POSIX-shell quoting: wrap in single quotes, escape embedded `'` as
 * `'\''`. Newlines stay literal inside the quotes (valid in bash and
 * PowerShell; cmd.exe paste is a known limitation).
 */
function shellQuote(value: string): string {
  return `'${value.replace(/'/g, `'\\''`)}'`;
}

/**
 * Render an executed request as a copy-pasteable curl command.
 *
 * - Headers use the real (unmasked) wire values, matching the existing
 *   copy actions — masking is display-only.
 * - A non-empty body uses `--data-raw` so `@` is not treated as a file
 *   reference and newlines survive; `null`/`""` emits no body flag.
 * - `!no_redirect` adds `-L` (HTTP-client default follows redirects).
 *   `no_cookie_jar`/`no_auto_encoding` are not represented: cookies ride
 *   in the header list already captured here.
 */
export function toCurl(req: HttpRequest): string {
  const parts = ["curl", "-X", req.method];
  for (const [key, value] of req.headers) {
    parts.push("-H", shellQuote(`${key}: ${value}`));
  }
  if (req.body != null && req.body !== "") {
    parts.push("--data-raw", shellQuote(req.body));
  }
  if (!req.flags.no_redirect) {
    parts.push("-L");
  }
  parts.push(shellQuote(req.url));
  return parts.join(" ");
}
