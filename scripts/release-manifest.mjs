#!/usr/bin/env node
/**
 * Generate the Tauri updater `latest.json` for a manual Windows release.
 * No network access, no GitHub CLI.
 *
 * Usage:
 *   node scripts/release-manifest.mjs \
 *     --version 0.2.0 \
 *     --installer target/release/bundle/nsis/httpc_0.2.0_x64-setup.exe \
 *     [--tag v0.2.0] [--notes "..."] [--notes-file release-notes.md] \
 *     [--repo MorningZengJ/http-client-rs] [--out latest.json]
 */
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function arg(name, fallback = "") {
  const index = process.argv.indexOf(`--${name}`);
  return index >= 0 ? (process.argv[index + 1] ?? fallback) : fallback;
}

function fail(message) {
  console.error(`error: ${message}`);
  process.exitCode = 1;
  process.exit(1);
}

const version = arg("version");
const installer = arg("installer");
if (!version) fail("--version is required");
if (!installer) fail("--installer is required");
const tag = arg("tag", `v${version}`);
const repo = arg("repo", "MorningZengJ/http-client-rs");
const out = arg("out", "latest.json");

const installerPath = path.resolve(installer);
const sigPath = `${installerPath}.sig`;
if (!existsSync(installerPath)) fail(`installer not found: ${installerPath}`);
if (!existsSync(sigPath)) {
  fail(
    `signature not found: ${sigPath} (build with createUpdaterArtifacts and the signing env set)`,
  );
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

const notesFile = arg("notes-file");
const notes = notesFile
  ? readFileSync(path.resolve(root, notesFile), "utf8")
  : arg("notes");

const signature = readFileSync(sigPath, "utf8").trim();
const asset = path.basename(installerPath);
const url = `https://github.com/${repo}/releases/download/${tag}/${encodeURIComponent(asset)}`;
const pubDate = new Date().toISOString().replace(/\.\d{3}Z$/, "Z");

const manifest = {
  version,
  notes,
  pub_date: pubDate,
  platforms: {
    "windows-x86_64": { signature, url },
  },
};

const outPath = path.resolve(out);
writeFileSync(outPath, JSON.stringify(manifest, null, 2) + "\n", "utf8");

console.log(`Wrote ${outPath}`);
console.log("");
console.log(
  `Next: create/publish GitHub Release ${tag}, upload the installer, then upload ${path.basename(outPath)}.`,
);
console.log(`Verify: https://github.com/${repo}/releases/latest/download/latest.json`);
console.log("");
console.log(JSON.stringify(manifest, null, 2));
