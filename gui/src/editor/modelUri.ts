/**
 * Monaco model URI for a filesystem path.
 *
 * `@monaco-editor/react` creates a model with `monaco.Uri.parse(path)`.
 * A raw Windows path (`C:\w\.headers.json`) parses as scheme `C` with a
 * backslash path, which the JSON/YAML schema `fileMatch` globs cannot
 * match (they expect `/` separators). Normalizing every editor model to
 * a `file:///C:/...` URI keeps schema association working on Windows,
 * macOS and Linux alike.
 *
 * This helper is pure (no Monaco import) so the store/editor bridge and
 * tests can share it; `setup.ts` and `TabContent.tsx` must both use it or
 * model identity (and thus disposal) will diverge.
 */
export function modelUriForPath(path: string): string {
  // Already a URI: return it unchanged (idempotent, also covers the
  // in-memory models tests create).
  if (/^[A-Za-z][A-Za-z0-9+.-]*:\/\//.test(path)) return path;

  let normalized = path.replace(/\\/g, "/");

  // Strip Windows verbatim prefixes (`\\?\UNC\server\share`, `\\?\C:\...`).
  if (normalized.startsWith("//?/UNC/")) {
    normalized = `//${normalized.slice(8)}`;
  } else if (normalized.startsWith("//?/")) {
    normalized = normalized.slice(4);
  }

  // Keep the drive colon literal; percent-encode every path segment so
  // spaces, `#` and `?` cannot turn into a URI fragment/query.
  let drive = "";
  const driveMatch = /^([A-Za-z]:)(?=\/|$)/.exec(normalized);
  if (driveMatch) {
    drive = driveMatch[1];
    normalized = normalized.slice(drive.length);
  }
  const encoded = normalized.split("/").map(encodeURIComponent).join("/");
  const joined = drive + encoded;

  // UNC share: file://server/share/...
  if (joined.startsWith("//")) return `file:${joined}`;
  // Drive and POSIX paths: file:///C:/... / file:///abs/path
  return `file:///${joined.replace(/^\//, "")}`;
}
