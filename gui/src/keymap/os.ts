/**
 * Platform detection for keymap defaults and Monaco key encoding.
 * Mirrors Monaco's own `OS` split: only mac / linux / windows matter.
 * No dependency on Tauri's OS plugin — the frontend also runs in the
 * `#mock` browser mode and in tests.
 */
export type OsKind = "mac" | "linux" | "windows";

export function detectOs(): OsKind {
  if (typeof navigator === "undefined") return "windows";
  const platform = (navigator.platform ?? "").toLowerCase();
  const agent = (navigator.userAgent ?? "").toLowerCase();
  if (platform.includes("mac") || agent.includes("mac os")) return "mac";
  if (platform.includes("linux") || agent.includes("linux")) return "linux";
  return "windows";
}
