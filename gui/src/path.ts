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

