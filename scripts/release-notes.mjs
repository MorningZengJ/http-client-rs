#!/usr/bin/env node
/**
 * Shared helpers for localized release notes.
 *
 * Layout: docs/release-notes/<version>/<locale>.md (for example en.md,
 * zh-CN.md). `en` is the default/fallback language, matching the GUI's
 * DEFAULT_LANGUAGE. latest.json keeps it in the plain `notes` field so
 * clients that ignore `notes_i18n` still show readable notes; the full
 * map lives in `notes_i18n`.
 */
import { existsSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";

export const DEFAULT_LOCALE = "en";

/** Display names for the locales shipped today; unknown locales fall back
 * to their code so adding a language never needs a script change here. */
const LANGUAGE_NAMES = {
  en: "English",
  "zh-CN": "简体中文",
};

export function notesDirFor(root, version) {
  return path.join(root, "docs", "release-notes", version);
}

/** Read `<dir>/*.md` as `{ locale: markdown }`; null when the dir is absent. */
export function readLocalizedNotes(dir) {
  if (!existsSync(dir)) return null;
  const files = readdirSync(dir)
    .filter((name) => name.endsWith(".md"))
    .sort();
  if (files.length === 0) return null;

  const notes = {};
  for (const file of files) {
    const locale = file.slice(0, -3);
    const text = readFileSync(path.join(dir, file), "utf8").trim();
    if (!text) {
      throw new Error(`release notes file is empty: ${path.join(dir, file)}`);
    }
    notes[locale] = text;
  }

  if (!notes[DEFAULT_LOCALE]) {
    throw new Error(
      `release notes directory must contain ${DEFAULT_LOCALE}.md ` +
        `(the fallback language): ${dir}`,
    );
  }
  return notes;
}

/** GitHub release body: one section per language, default language first. */
export function combineLocalizedNotes(notes) {
  const locales = Object.keys(notes).sort((a, b) => {
    if (a === DEFAULT_LOCALE) return -1;
    if (b === DEFAULT_LOCALE) return 1;
    return a.localeCompare(b);
  });
  if (locales.length === 1) return notes[locales[0]];
  return locales
    .map((locale) => {
      const name = LANGUAGE_NAMES[locale] ?? locale;
      return `## ${name}\n\n${notes[locale]}`;
    })
    .join("\n\n");
}

export function localeList(notes) {
  return Object.keys(notes).join(", ");
}
