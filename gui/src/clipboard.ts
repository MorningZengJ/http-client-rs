/**
 * Clipboard helpers for Exchange actions (copy URL / headers / body).
 *
 * In the Tauri shell we go through the official clipboard-manager
 * plugin (capability `clipboard-manager:allow-write-text`); the plain
 * browser path — `#mock` design-review mode under `npm run dev` —
 * falls back to the Web Clipboard API, then to the legacy
 * `execCommand` path for webviews that block both.
 */
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { isTauri } from "@tauri-apps/api/core";

/** Copy `text`; resolves true on success so callers can show feedback. */
export async function copyText(text: string): Promise<boolean> {
  try {
    if (await isTauri()) {
      await writeText(text);
      return true;
    }
  } catch {
    /* fall through to the web paths below */
  }
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    /* fall through */
  }
  try {
    const area = document.createElement("textarea");
    area.value = text;
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand("copy");
    area.remove();
    return ok;
  } catch {
    return false;
  }
}
