/** Parent directory of an absolute path; `""` when there is no separator. */
export function parentDir(path: string): string {
  const parts = path.split(/[\\/]/);
  parts.pop();
  return parts.join("/");
}
