#!/usr/bin/env node
/**
 * Generate the Tauri updater `latest.json` (and the combined release notes)
 * for a release. No network access, no GitHub CLI.
 *
 * Usage:
 *   node scripts/release-manifest.mjs \
 *     --version 0.6.3 \
 *     --assets-dir release-artifacts/v0.6.3 \
 *     [--notes-dir docs/release-notes/0.6.3] \
 *     [--tag v0.6.3] [--notes "..."] [--notes-file release-notes.md] \
 *     [--notes-from-tag] [--notes-out release-artifacts/v0.6.3/notes.md] \
 *     [--require-platforms windows-x86_64,darwin-aarch64,darwin-x86_64,linux-x86_64] \
 *     [--repo MorningZengJ/http-client-rs] [--out latest.json]
 *
 * `--assets-dir` scans a directory for the updater artifacts and their `.sig`
 * files (Windows NSIS, macOS arm64/x64 app.tar.gz, Linux AppImage and deb)
 * and writes one entry per platform key. `--installer <path>` is still
 * accepted for a Windows-only manifest (equivalent to a directory holding
 * just that installer and its `.sig`).
 *
 * Notes precedence: --notes-dir > --notes/--notes-file > --notes-from-tag.
 * --notes-dir reads one <locale>.md per language and writes both `notes`
 * (the default `en` text, for older clients) and `notes_i18n`. --notes-out
 * writes the notes used for the GitHub Release body (all languages combined
 * when localized notes are used).
 */
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  DEFAULT_LOCALE,
  combineLocalizedNotes,
  localeList,
  readLocalizedNotes,
} from "./release-notes.mjs";
import { artifactNames, platformEntries } from "./release-assets.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function arg(name, fallback = "") {
  const index = process.argv.indexOf(`--${name}`);
  return index >= 0 ? (process.argv[index + 1] ?? fallback) : fallback;
}

function hasFlag(name) {
  return process.argv.includes(`--${name}`);
}

function fail(message) {
  console.error(`error: ${message}`);
  process.exitCode = 1;
  process.exit(1);
}

const version = arg("version");
if (!version) fail("--version is required");
const tag = arg("tag", `v${version}`);
const repo = arg("repo", "MorningZengJ/http-client-rs");
const out = arg("out", "latest.json");
const assetsDir = arg("assets-dir");
const installer = arg("installer");
if (!assetsDir && !installer) {
  fail("one of --assets-dir or --installer is required");
}

const pkgPath = path.join(root, "gui/package.json");
const pkgVersion = JSON.parse(readFileSync(pkgPath, "utf8")).version;
if (pkgVersion !== version) {
  fail(`version mismatch: gui/package.json is ${pkgVersion}, --version is ${version}`);
}

const confPath = path.join(root, "gui/src-tauri/tauri.conf.json");
const conf = JSON.parse(readFileSync(confPath, "utf8"));
if (conf.plugins?.updater?.pubkey === "REPLACE_WITH_YOUR_TAURI_UPDATER_PUBKEY") {
  fail(
    "plugins.updater.pubkey is still the placeholder; generate the key and update tauri.conf.json first",
  );
}

// --assets-dir: all updater artifacts + signatures present in the directory.
// --installer: a single Windows NSIS installer (+ .sig) for a local Windows run.
let assetDirPath;
let assetNames;
if (assetsDir) {
  assetDirPath = path.resolve(assetsDir);
  if (!existsSync(assetDirPath)) fail(`assets directory not found: ${assetDirPath}`);
  assetNames = readdirSync(assetDirPath);
} else {
  const installerPath = path.resolve(installer);
  if (!existsSync(installerPath)) fail(`installer not found: ${installerPath}`);
  if (!existsSync(`${installerPath}.sig`)) {
    fail(
      `signature not found: ${installerPath}.sig (build with createUpdaterArtifacts and the signing env set)`,
    );
  }
  assetDirPath = path.dirname(installerPath);
  assetNames = [path.basename(installerPath), `${path.basename(installerPath)}.sig`];
}

const signatures = {};
for (const name of assetNames) {
  if (!name.endsWith(".sig")) continue;
  const artifact = name.slice(0, -4);
  if (!assetNames.includes(artifact)) continue;
  signatures[artifact] = readFileSync(path.join(assetDirPath, name), "utf8");
}

const { platforms, missing } = platformEntries({
  assets: assetNames,
  signatures,
  version,
  tag,
  repo,
});

const requirePlatforms = arg("require-platforms")
  .split(",")
  .map((key) => key.trim())
  .filter(Boolean);
if (requirePlatforms.length > 0) {
  const absent = requirePlatforms.filter((key) => !(key in platforms));
  if (absent.length > 0) {
    const detail = missing
      .filter((entry) => requirePlatforms.includes(entry.platform))
      .map((entry) => `${entry.platform}/${entry.bundle}: missing ${entry.reason}`);
    fail(
      `latest.json is missing required platforms: ${absent.join(", ")}` +
        (detail.length > 0 ? ` (${detail.join("; ")})` : ""),
    );
  }
}
if (Object.keys(platforms).length === 0) {
  const expected = artifactNames(version).join(", ");
  fail(
    `no updater artifacts for ${version} found in ${assetDirPath}\n` +
      `expected one of: ${expected} (with matching .sig)`,
  );
}

const notesDir = arg("notes-dir");
let notesI18n = null;
let notes;
let releaseNotes;
if (notesDir) {
  const dir = path.resolve(root, notesDir);
  try {
    notesI18n = readLocalizedNotes(dir);
  } catch (error) {
    fail(error instanceof Error ? error.message : String(error));
  }
  if (!notesI18n) fail(`no .md release notes found in ${dir}`);
  notes = notesI18n[DEFAULT_LOCALE];
  releaseNotes = combineLocalizedNotes(notesI18n);
} else if (hasFlag("notes-from-tag")) {
  const tagRef = arg("tag");
  if (!tagRef) fail("--notes-from-tag requires --tag");
  try {
    notes = execFileSync(
      "git",
      ["for-each-ref", "--format=%(contents)", `refs/tags/${tagRef}`],
      { cwd: root, encoding: "utf8" },
    ).trim();
  } catch (error) {
    fail(`could not read tag ${tagRef}: ${error.message}`);
  }
  if (!notes) fail(`tag ${tagRef} has no annotation message to use as release notes`);
  releaseNotes = notes;
} else {
  const notesFile = arg("notes-file");
  notes = notesFile
    ? readFileSync(path.resolve(root, notesFile), "utf8")
    : arg("notes");
  releaseNotes = notes;
}

const pubDate = new Date().toISOString().replace(/\.\d{3}Z$/, "Z");

const manifest = {
  version,
  notes,
  ...(notesI18n ? { notes_i18n: notesI18n } : {}),
  pub_date: pubDate,
  platforms,
};

const outPath = path.resolve(out);
mkdirSync(path.dirname(outPath), { recursive: true });
writeFileSync(outPath, JSON.stringify(manifest, null, 2) + "\n", "utf8");

const notesOut = arg("notes-out");
if (notesOut) {
  const notesOutPath = path.resolve(notesOut);
  mkdirSync(path.dirname(notesOutPath), { recursive: true });
  writeFileSync(notesOutPath, releaseNotes.endsWith("\n") ? releaseNotes : `${releaseNotes}\n`, "utf8");
  console.log(`Wrote ${notesOutPath}`);
}

console.log(`Wrote ${outPath}`);
if (notesI18n) {
  console.log(`Localized notes: ${localeList(notesI18n)} (fallback: ${DEFAULT_LOCALE})`);
}
console.log(`Platforms: ${Object.keys(platforms).join(", ")}`);
if (missing.length > 0) {
  console.log(
    `Skipped (not in this build): ${missing
      .map((entry) => `${entry.platform}/${entry.bundle} (${entry.reason})`)
      .join(", ")}`,
  );
}
console.log("");
console.log(
  `Next: create/publish GitHub Release ${tag}, upload the artifacts, then upload ${path.basename(outPath)}.`,
);
console.log(`Verify: https://github.com/${repo}/releases/latest/download/latest.json`);
console.log("");
console.log(JSON.stringify(manifest, null, 2));
