#!/usr/bin/env node
/**
 * Version / updater consistency check for httpc releases.
 *
 * Verifies:
 *   - gui/package.json version == root Cargo.toml [workspace.package] version
 *   - tauri.conf.json version reference / literal matches
 *   - createUpdaterArtifacts + pubkey + GitHub release endpoint are configured
 *   - if a latest.json exists (release-artifacts/v<version>/latest.json, or
 *     --latest <path>), its version, URL, platform keys and signatures match
 *     the local assets (.sig files) in --assets-dir (default: the manifest's
 *     directory)
 *   - when docs/release-notes/<version>/<locale>.md exists, latest.json
 *     carries the same notes in `notes` (en) and `notes_i18n`
 *   - --require-platforms <csv> requires those platform keys in latest.json
 *
 * Usage: node scripts/check-version-consistency.mjs [--version <x.y.z>]
 *          [--latest <latest.json>] [--assets-dir <dir>]
 *          [--require-platforms <csv>]
 *
 * `--version` checks the release being prepared instead of the version
 * currently recorded in gui/package.json. The release preflight uses it
 * before bumping, so stale local artifacts for the previous release do not
 * block a new one.
 */
import { existsSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  DEFAULT_LOCALE,
  localeList,
  notesDirFor,
  readLocalizedNotes,
} from "./release-notes.mjs";
import { ARTIFACT_DESCRIPTORS, PLATFORM_KEYS, isUpdaterArtifact } from "./release-assets.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

/** Platform keys the updater manifest may contain: base and installer keys. */
const KNOWN_PLATFORM_KEYS = new Set([
  ...PLATFORM_KEYS,
  ...ARTIFACT_DESCRIPTORS.flatMap((d) => [`${d.platform}`, `${d.platform}-${d.bundle}`]),
]);

function readText(relativePath) {
  try {
    return readFileSync(path.join(root, relativePath), "utf8");
  } catch (error) {
    throw new Error(`failed to read ${relativePath}: ${error.message}`);
  }
}

function readJson(relativePath) {
  try {
    return JSON.parse(readText(relativePath));
  } catch (error) {
    throw new Error(`failed to parse ${relativePath}: ${error.message}`);
  }
}

function readCargoWorkspaceVersion(cargo) {
  const marker = cargo.indexOf("[workspace.package]");
  if (marker < 0) throw new Error("Cargo.toml is missing [workspace.package]");
  const match = /^\s*version\s*=\s*"([^"]+)"/m.exec(cargo.slice(marker));
  if (!match) throw new Error("Cargo.toml is missing the workspace version");
  return match[1];
}

function readRepository(cargo) {
  const match = /^repository\s*=\s*"https:\/\/github\.com\/([^"]+)"/m.exec(cargo);
  return match?.[1] ?? null;
}

/** Parse the CLI arguments. */
function parseArgs(argv) {
  const options = {
    version: null,
    latest: null,
    assetsDir: null,
    requirePlatforms: [],
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    const value = argv[i + 1];
    if (arg === "--version") {
      if (!value || value.startsWith("--")) throw new Error("--version requires a value");
      if (!/^\d+\.\d+\.\d+$/.test(value)) throw new Error(`invalid version: ${value}`);
      options.version = value;
      i += 1;
    } else if (arg === "--latest" || arg === "--assets-dir" || arg === "--require-platforms") {
      if (!value || value.startsWith("--")) throw new Error(`${arg} requires a value`);
      if (arg === "--latest") options.latest = value;
      else if (arg === "--assets-dir") options.assetsDir = value;
      else {
        options.requirePlatforms = value
          .split(",")
          .map((key) => key.trim())
          .filter(Boolean);
      }
      i += 1;
    } else {
      throw new Error(`unknown argument: ${arg}`);
    }
  }
  return options;
}

function validateLatest({ latest, targetVersion, assetsDir, localizedNotes, requirePlatforms, issues }) {
  if (latest.version !== targetVersion) {
    issues.push(`latest.json version ${latest.version} does not match ${targetVersion}`);
  }
  if (localizedNotes) {
    const notesI18n = latest.notes_i18n;
    if (!notesI18n || typeof notesI18n !== "object" || Array.isArray(notesI18n)) {
      issues.push(`latest.json is missing notes_i18n (${localeList(localizedNotes)})`);
    } else {
      for (const locale of Object.keys(localizedNotes)) {
        const value = notesI18n[locale];
        if (typeof value !== "string" || value.trim() === "") {
          issues.push(`latest.json notes_i18n is missing ${locale}`);
        } else if (value.trim() !== localizedNotes[locale]) {
          issues.push(`latest.json notes_i18n.${locale} does not match ${locale}.md`);
        }
      }
      for (const locale of Object.keys(notesI18n)) {
        if (!(locale in localizedNotes)) {
          issues.push(
            `latest.json notes_i18n.${locale} has no ${locale}.md in the release notes directory`,
          );
        }
      }
      if (typeof latest.notes !== "string" || latest.notes.trim() !== localizedNotes[DEFAULT_LOCALE]) {
        issues.push(`latest.json notes must equal ${DEFAULT_LOCALE}.md (the fallback language)`);
      }
    }
  }

  const platforms = latest.platforms ?? {};
  const keys = Object.keys(platforms);
  if (keys.length === 0) {
    issues.push("latest.json has no platform entries");
  }
  for (const key of requirePlatforms) {
    if (!(key in platforms)) issues.push(`latest.json is missing required platform ${key}`);
  }
  for (const key of keys) {
    if (!KNOWN_PLATFORM_KEYS.has(key)) {
      issues.push(`latest.json has an unknown platform key: ${key}`);
    }
  }

  for (const [key, entry] of Object.entries(platforms)) {
    if (!entry?.signature) {
      issues.push(`latest.json ${key} entry is missing signature`);
      continue;
    }
    if (!entry?.url || !entry.url.includes(`/v${targetVersion}/`)) {
      issues.push(`latest.json ${key} url does not reference /v${targetVersion}/`);
      continue;
    }
    const asset = path.basename(decodeURIComponent(entry.url));
    if (!isUpdaterArtifact(asset)) {
      issues.push(`latest.json ${key} points to an unknown updater artifact: ${asset}`);
      continue;
    }
    const assetPath = path.join(assetsDir, asset);
    const sigPath = `${assetPath}.sig`;
    if (!existsSync(assetPath)) {
      issues.push(`latest.json ${key} points to a missing local asset: ${asset}`);
    }
    if (!existsSync(sigPath)) {
      issues.push(`missing local signature: ${asset}.sig`);
    } else if (existsSync(assetPath)) {
      const sig = readFileSync(sigPath, "utf8").trim();
      if (sig !== entry.signature.trim()) {
        issues.push(`latest.json ${key} signature does not match ${asset}.sig`);
      }
    }
  }

  // Every updater artifact shipped in the directory must be covered by at
  // least one platform entry; otherwise a platform silently drops updates.
  if (existsSync(assetsDir)) {
    const referenced = new Set(
      Object.values(platforms)
        .map((entry) => (entry?.url ? path.basename(decodeURIComponent(entry.url)) : null))
        .filter(Boolean),
    );
    for (const name of readdirSync(assetsDir)) {
      if (!isUpdaterArtifact(name)) continue;
      if (!referenced.has(name)) {
        issues.push(`latest.json does not reference local updater artifact: ${name}`);
      }
    }
  }
}

function main() {
  const options = parseArgs(process.argv.slice(2));
  const cargo = readText("Cargo.toml");
  const pkg = readJson("gui/package.json");
  const conf = readJson("gui/src-tauri/tauri.conf.json");
  const cargoVersion = readCargoWorkspaceVersion(cargo);
  const repo = readRepository(cargo);
  const targetVersion = options.version ?? pkg.version;
  const issues = [];

  if (pkg.version !== cargoVersion) {
    issues.push(`version mismatch: gui/package.json ${pkg.version} vs Cargo.toml ${cargoVersion}`);
  }

  const tauriVersion = conf.version;
  if (tauriVersion === "../package.json") {
    // Follows gui/package.json; nothing else to compare.
  } else if (tauriVersion !== pkg.version) {
    issues.push(
      `tauri.conf.json version ${tauriVersion} does not match gui/package.json ${pkg.version}`,
    );
  }

  if (conf.bundle?.createUpdaterArtifacts !== true) {
    issues.push("tauri.conf.json must set bundle.createUpdaterArtifacts = true");
  }
  const pubkey = conf.plugins?.updater?.pubkey;
  if (!pubkey || pubkey === "REPLACE_WITH_YOUR_TAURI_UPDATER_PUBKEY") {
    issues.push("plugins.updater.pubkey is missing or still the placeholder");
  }

  const endpoints = conf.plugins?.updater?.endpoints ?? [];
  const expectedEndpoint = repo
    ? `https://github.com/${repo}/releases/latest/download/latest.json`
    : null;
  if (!expectedEndpoint) {
    issues.push("could not derive the GitHub repository from Cargo.toml");
  } else if (!endpoints.includes(expectedEndpoint)) {
    issues.push(`plugins.updater.endpoints must include ${expectedEndpoint}`);
  }

  const localizedDir = notesDirFor(root, targetVersion);
  let localizedNotes = null;
  if (existsSync(localizedDir)) {
    try {
      localizedNotes = readLocalizedNotes(localizedDir);
    } catch (error) {
      issues.push(error instanceof Error ? error.message : String(error));
    }
  }

  const outDir = path.join(root, "release-artifacts", `v${targetVersion}`);
  const latestPath = options.latest
    ? path.resolve(options.latest)
    : path.join(outDir, "latest.json");
  const assetsDir = options.assetsDir
    ? path.resolve(options.assetsDir)
    : options.latest
      ? path.dirname(latestPath)
      : outDir;
  let latestStatus = "not present (skipped)";
  if (existsSync(latestPath)) {
    try {
      const latest = JSON.parse(readFileSync(latestPath, "utf8"));
      validateLatest({
        latest,
        targetVersion,
        assetsDir,
        localizedNotes,
        requirePlatforms: options.requirePlatforms,
        issues,
      });
      latestStatus = `validated (${Object.keys(latest.platforms ?? {}).join(", ")})`;
    } catch (error) {
      issues.push(`latest.json is invalid: ${error.message}`);
      latestStatus = "invalid";
    }
  } else if (options.latest) {
    issues.push(`latest.json not found: ${latestPath}`);
    latestStatus = "missing";
  } else if (options.requirePlatforms.length > 0) {
    issues.push(`latest.json not found: ${latestPath}`);
    latestStatus = "missing";
  }

  console.log("\n=== httpc version consistency ===\n");
  console.log(`${"gui/package.json".padEnd(24)} ${pkg.version}`);
  console.log(`${"Cargo.toml".padEnd(24)} ${cargoVersion}`);
  if (targetVersion !== pkg.version) {
    console.log(`${"target version".padEnd(24)} ${targetVersion}`);
  }
  console.log(`${"tauri.conf version".padEnd(24)} ${tauriVersion}`);
  console.log(`${"updater pubkey".padEnd(24)} ${pubkey ? "configured" : "missing"}`);
  console.log(`${"updater endpoint".padEnd(24)} ${endpoints[0] ?? "missing"}`);
  console.log(
    `${"release notes".padEnd(24)} ${localizedNotes ? localeList(localizedNotes) : "single/absent"}`,
  );
  console.log(`${"latest.json".padEnd(24)} ${latestStatus}`);

  if (issues.length > 0) {
    console.log("\n--- Issues ---");
    for (const issue of issues) console.log(`- ${issue}`);
    process.exitCode = 1;
    return;
  }
  console.log("\nVersions and updater config are consistent.");
}

try {
  main();
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = 1;
}
