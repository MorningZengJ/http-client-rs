#!/usr/bin/env node
/**
 * Version / updater consistency check for httpc releases.
 *
 * Verifies:
 *   - gui/package.json version == root Cargo.toml [workspace.package] version
 *   - tauri.conf.json version reference / literal matches
 *   - createUpdaterArtifacts + pubkey + GitHub release endpoint are configured
 *   - if release-artifacts/v<version>/latest.json exists, its version, URL,
 *     platform key and signature match the local installer/.sig
 *   - when docs/release-notes/<version>/<locale>.md exists, latest.json
 *     carries the same notes in `notes` (en) and `notes_i18n`
 *
 * Usage: node scripts/check-version-consistency.mjs
 */
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  DEFAULT_LOCALE,
  localeList,
  notesDirFor,
  readLocalizedNotes,
} from "./release-notes.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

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

function main() {
  const cargo = readText("Cargo.toml");
  const pkg = readJson("gui/package.json");
  const conf = readJson("gui/src-tauri/tauri.conf.json");
  const cargoVersion = readCargoWorkspaceVersion(cargo);
  const repo = readRepository(cargo);
  const issues = [];

  if (pkg.version !== cargoVersion) {
    issues.push(
      `version mismatch: gui/package.json ${pkg.version} vs Cargo.toml ${cargoVersion}`,
    );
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

  const localizedDir = notesDirFor(root, pkg.version);
  let localizedNotes = null;
  if (existsSync(localizedDir)) {
    try {
      localizedNotes = readLocalizedNotes(localizedDir);
    } catch (error) {
      issues.push(error instanceof Error ? error.message : String(error));
    }
  }

  const outDir = path.join(root, "release-artifacts", `v${pkg.version}`);
  const latestPath = path.join(outDir, "latest.json");
  let latestStatus = "not present (skipped)";
  if (existsSync(latestPath)) {
    try {
      const latest = JSON.parse(readFileSync(latestPath, "utf8"));
      if (latest.version !== pkg.version) {
        issues.push(
          `latest.json version ${latest.version} does not match ${pkg.version}`,
        );
      }
      if (localizedNotes) {
        const notesI18n = latest.notes_i18n;
        if (
          !notesI18n ||
          typeof notesI18n !== "object" ||
          Array.isArray(notesI18n)
        ) {
          issues.push(
            `latest.json is missing notes_i18n (${localeList(localizedNotes)})`,
          );
        } else {
          for (const locale of Object.keys(localizedNotes)) {
            const value = notesI18n[locale];
            if (typeof value !== "string" || value.trim() === "") {
              issues.push(`latest.json notes_i18n is missing ${locale}`);
            } else if (value.trim() !== localizedNotes[locale]) {
              issues.push(
                `latest.json notes_i18n.${locale} does not match ${locale}.md`,
              );
            }
          }
          for (const locale of Object.keys(notesI18n)) {
            if (!(locale in localizedNotes)) {
              issues.push(
                `latest.json notes_i18n.${locale} has no ${locale}.md in the release notes directory`,
              );
            }
          }
          if (
            typeof latest.notes !== "string" ||
            latest.notes.trim() !== localizedNotes[DEFAULT_LOCALE]
          ) {
            issues.push(
              `latest.json notes must equal ${DEFAULT_LOCALE}.md ` +
                "(the fallback language)",
            );
          }
        }
      }
      const platforms = Object.keys(latest.platforms ?? {});
      if (platforms.length !== 1 || platforms[0] !== "windows-x86_64") {
        issues.push(
          `latest.json must contain only windows-x86_64 (got: ${platforms.join(", ") || "none"})`,
        );
      }
      const entry = latest.platforms?.["windows-x86_64"];
      if (!entry?.signature) {
        issues.push("latest.json windows-x86_64 entry is missing signature");
      }
      if (!entry?.url || !entry.url.includes(`/v${pkg.version}/`)) {
        issues.push(
          `latest.json windows-x86_64 url does not reference /v${pkg.version}/`,
        );
      } else {
        const asset = path.basename(decodeURIComponent(entry.url));
        const installer = path.join(outDir, asset);
        const sigPath = `${installer}.sig`;
        if (!existsSync(installer)) {
          issues.push(`latest.json points to a missing local installer: ${asset}`);
        }
        if (!existsSync(sigPath)) {
          issues.push(`missing local signature: ${asset}.sig`);
        } else if (existsSync(installer)) {
          const sig = readFileSync(sigPath, "utf8").trim();
          if (sig !== entry.signature) {
            issues.push(`latest.json signature does not match ${asset}.sig`);
          }
        }
      }
      latestStatus = "validated";
    } catch (error) {
      issues.push(`latest.json is invalid: ${error.message}`);
      latestStatus = "invalid";
    }
  }

  console.log("\n=== httpc version consistency ===\n");
  console.log(`${"gui/package.json".padEnd(24)} ${pkg.version}`);
  console.log(`${"Cargo.toml".padEnd(24)} ${cargoVersion}`);
  console.log(`${"tauri.conf version".padEnd(24)} ${tauriVersion}`);
  console.log(`${"updater pubkey".padEnd(24)} ${pubkey ? "configured" : "missing"}`);
  console.log(`${"updater endpoint".padEnd(24)} ${endpoints[0] ?? "missing"}`);
  console.log(
    `${"release notes".padEnd(24)} ${
      localizedNotes ? localeList(localizedNotes) : "single/absent"
    }`,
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
