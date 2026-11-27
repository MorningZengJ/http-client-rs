/** Parent directory of an absolute path; `""` when there is no separator. */
export function parentDir(path: string): string {
  const parts = path.split(/[\\/]/);
  parts.pop();
  return parts.join("/");
}

/** Last path segment (`a/b/c.http` → `c.http`). */
export function basename(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/**
 * Normalized comparison key: `/` separators, no trailing slash, no
 * Windows verbatim prefix, lowercased for drive/UNC paths.
 * Does not resolve `..` or symlinks.
 */
export function normalizePath(path: string): string {
  let text = path.replace(/\\/g, "/");
  if (text.startsWith("//?/UNC/")) {
    text = `//${text.slice(8)}`;
  } else if (text.startsWith("//?/")) {
    text = text.slice(4);
  }
  text = text.replace(/\/+$/, "");
  if (text === "") text = "/";
  if (/^[A-Za-z]:($|\/)/.test(text) || text.startsWith("//")) {
    text = text.toLowerCase();
  }
  return text;
}

/** Case/separator-insensitive equality (Windows-aware). */
export function samePath(a: string, b: string): boolean {
  return normalizePath(a) === normalizePath(b);
}

/**
 * `child` is `parent` or lives below it. Component-aware, so
 * `C:/ab` is not inside `C:/a`.
 */
export function isPathWithin(child: string, parent: string): boolean {
  const c = normalizePath(child);
  const p = normalizePath(parent);
  if (c === p) return true;
  if (p === "/") return c.startsWith("/");
  return c.startsWith(`${p}/`);
}
