#!/usr/bin/env node
/**
 * Local release orchestrator for httpc (Windows NSIS, GitHub Releases).
 *
 * It does NOT touch git history or publish anything. It:
 *   1. bumps gui/package.json + root Cargo.toml (unless --skip-bump)
 *   2. prompts for the signing-key password (hidden; or reads the env)
 *   3. builds the NSIS bundle with updater artifacts
 *   4. copies the installer/.sig to release-artifacts/<tag>/
 *   5. generates latest.json + notes.md + SHA256SUMS.txt
 *   6. prints the exact commit/tag/publish commands
 *
 * Usage:
 *   node scripts/release.mjs --version 0.2.0 --notes-file release-notes.md
 *   node scripts/release.mjs --version 0.2.0 --notes "..." --dry-run
 *
 * Options:
 *   --version <x.y.z>    required
 *   --tag <tag>          default v<version>
 *   --notes <text>       release notes (or use --notes-file)
 *   --notes-file <path>
 *   --repo <owner/repo>  default MorningZengJ/http-client-rs
 *   --key <path>         default %USERPROFILE%\.tauri\httpc-updater.key
 *   --skip-bump          versions already bumped
 *   --skip-build         reuse the existing NSIS installer
 *   --allow-dirty        allow a dirty working tree
 *   --no-prompt          require TAURI_SIGNING_PRIVATE_KEY_PASSWORD from env
 *   --dry-run            validate + print the plan, change nothing
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  statSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const guiDir = path.join(root, "gui");
const npmCmd = process.platform === "win32" ? "npm.cmd" : "npm";

function usage() {
  const text = readFileSync(fileURLToPath(import.meta.url), "utf8");
  const start = text.indexOf("/**");
  const end = text.indexOf("*/", start);
  console.log(text.slice(start, end + 2));
}

function fail(message) {
  console.error(`\nerror: ${message}`);
  process.exit(1);
}

function camel(key) {
  return key.replace(/-([a-z])/g, (_, ch) => ch.toUpperCase());
}

function parseArgs(argv) {
  const known = new Set([
    "version",
    "tag",
    "notes",
    "notes-file",
    "repo",
    "key",
    "skip-bump",
    "skip-build",
    "allow-dirty",
    "no-prompt",
    "dry-run",
  ]);
  const flags = new Set([
    "skip-bump",
    "skip-build",
    "allow-dirty",
    "no-prompt",
    "dry-run",
  ]);
  const out = {};
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--help" || arg === "-h") {
      out.help = true;
      continue;
    }
    if (!arg.startsWith("--")) fail(`unexpected argument: ${arg}`);
    const name = arg.slice(2);
    if (!known.has(name)) fail(`unknown option: ${arg}`);
    if (flags.has(name)) {
      out[camel(name)] = true;
      continue;
    }
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      fail(`missing value for ${arg}`);
    }
    out[camel(name)] = value;
    i += 1;
  }
  return out;
}

function spawn(cmd, args, options = {}) {
  const result = spawnSync(cmd, args, {
    cwd: root,
    encoding: "utf8",
    ...options,
  });
  if (result.error) fail(`failed to run ${cmd}: ${result.error.message}`);
  if (result.status !== 0) {
    const detail = (result.stderr || result.stdout || "").trim();
    fail(`${cmd} ${args.join(" ")} failed with exit ${result.status}${detail ? `\n${detail}` : ""}`);
  }
  return (result.stdout ?? "").trim();
}

function parseSemver(value) {
  const match = /^(\d+)\.(\d+)\.(\d+)$/.exec(value);
  if (!match) fail(`version must be x.y.z (no prerelease): ${value}`);
  return match.slice(1).map(Number);
}

function compareSemver(a, b) {
  const left = parseSemver(a);
  const right = parseSemver(b);
  for (let i = 0; i < 3; i += 1) {
    if (left[i] !== right[i]) return left[i] - right[i];
  }
  return 0;
}

function readCargoVersion() {
  const cargo = readFileSync(path.join(root, "Cargo.toml"), "utf8");
  const marker = cargo.indexOf("[workspace.package]");
  if (marker < 0) fail("Cargo.toml is missing [workspace.package]");
  const tail = cargo.slice(marker);
  const match = /^\s*version\s*=\s*"([^"]+)"/m.exec(tail);
  if (!match) fail("Cargo.toml is missing the workspace version");
  return match[1];
}

function writeCargoVersion(version) {
  const cargoPath = path.join(root, "Cargo.toml");
  const cargo = readFileSync(cargoPath, "utf8");
  const marker = cargo.indexOf("[workspace.package]");
  if (marker < 0) fail("Cargo.toml is missing [workspace.package]");
  const head = cargo.slice(0, marker);
  const tail = cargo.slice(marker);
  const nextTail = tail.replace(
    /^(\s*version\s*=\s*")[^"]+(")/m,
    `$1${version}$2`,
  );
  if (nextTail === tail) fail("could not update the workspace version in Cargo.toml");
  writeFileSync(cargoPath, head + nextTail, "utf8");
}

/** Hidden password prompt (stdin raw mode); never echoes or logs the value. */
function promptPassword(prompt) {
  if (!process.stdin.isTTY) {
    fail("stdin is not a TTY; set TAURI_SIGNING_PRIVATE_KEY_PASSWORD or pass --no-prompt");
  }
  return new Promise((resolve) => {
    const stdin = process.stdin;
    const stdout = process.stdout;
    stdout.write(prompt);
    const wasRaw = stdin.isRaw;
    stdin.setRawMode(true);
    stdin.resume();
    let value = "";
    const onData = (buffer) => {
      const text = buffer.toString("utf8");
      for (const ch of text) {
        if (ch === "\r" || ch === "\n") {
          stdin.removeListener("data", onData);
          stdin.setRawMode(Boolean(wasRaw));
          stdin.pause();
          stdout.write("\n");
          resolve(value);
          return;
        }
        if (ch === "\u0003") {
          stdin.setRawMode(Boolean(wasRaw));
          stdin.pause();
          stdout.write("\n");
          process.exit(130);
        }
        if (ch === "\u007f" || ch === "\b") {
          value = value.slice(0, -1);
        } else {
          value += ch;
        }
      }
    };
    stdin.on("data", onData);
  });
}

function findInstaller(version) {
  const candidates = [
    path.join(
      process.env.CARGO_TARGET_DIR
        ? path.resolve(root, process.env.CARGO_TARGET_DIR)
        : path.join(root, "target"),
      "release",
      "bundle",
      "nsis",
    ),
    path.join(guiDir, "src-tauri", "target", "release", "bundle", "nsis"),
  ];
  const bundleDir = candidates.find((dir) => existsSync(dir));
  if (!bundleDir) {
    fail(
      `NSIS bundle directory not found. Looked in:\n  ${candidates.join("\n  ")}`,
    );
  }
  const matches = readdirSync(bundleDir)
    .filter((name) => name.endsWith("-setup.exe") && name.includes(version))
    .map((name) => path.join(bundleDir, name))
    .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  if (matches.length === 0) {
    fail(
      `no *-setup.exe for ${version} in ${bundleDir}\n` +
        `found: ${readdirSync(bundleDir).join(", ") || "(empty)"}`,
    );
  }
  const installer = matches[0];
  if (!existsSync(`${installer}.sig`)) {
    fail(`signature missing: ${installer}.sig (createUpdaterArtifacts/signing env)`);
  }
  return installer;
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  if (args.help) {
    usage();
    return;
  }

  const version = args.version;
  if (!version) fail("--version is required (e.g. --version 0.2.0)");
  parseSemver(version);
  const tag = args.tag || `v${version}`;
  const repo = args.repo || "MorningZengJ/http-client-rs";

  const pkg = JSON.parse(readFileSync(path.join(guiDir, "package.json"), "utf8"));
  const cargoVersion = readCargoVersion();
  if (compareSemver(version, pkg.version) < 0) {
    fail(`refusing to downgrade: gui/package.json is ${pkg.version}, target is ${version}`);
  }
  if (compareSemver(version, cargoVersion) < 0) {
    fail(`refusing to downgrade: Cargo.toml is ${cargoVersion}, target is ${version}`);
  }

  const conf = JSON.parse(
    readFileSync(path.join(root, "gui/src-tauri/tauri.conf.json"), "utf8"),
  );
  if (!conf.bundle?.createUpdaterArtifacts) {
    fail("tauri.conf.json must set bundle.createUpdaterArtifacts = true");
  }
  if (conf.plugins?.updater?.pubkey === "REPLACE_WITH_YOUR_TAURI_UPDATER_PUBKEY") {
    fail("plugins.updater.pubkey is still the placeholder; generate the key first");
  }
  if (args.skipBump) {
    if (pkg.version !== version || cargoVersion !== version) {
      fail(
        `--skip-bump requires gui/package.json and Cargo.toml to be ${version}; ` +
          `got ${pkg.version} / ${cargoVersion}`,
      );
    }
  }

  const status = spawn("git", ["status", "--porcelain"]).trim();
  if (status && !args.allowDirty && !args.skipBump) {
    fail(
      "working tree is dirty. Commit/stash first, or pass --allow-dirty " +
        "(after a failed build, use --skip-bump to resume).",
    );
  }
  if (status && args.skipBump) {
    console.log("note: dirty working tree allowed while resuming with --skip-bump.");
  }

  const keyInput =
    args.key ||
    process.env.TAURI_SIGNING_PRIVATE_KEY ||
    path.join(os.homedir(), ".tauri", "httpc-updater.key");
  const keyIsFile = existsSync(keyInput);
  if (!keyIsFile && args.key) fail(`signing key not found: ${keyInput}`);
  if (
    !keyIsFile &&
    !process.env.TAURI_SIGNING_PRIVATE_KEY &&
    !args.key
  ) {
    fail(
      `signing key not found: ${keyInput}\n` +
        "Generate one with: npm run tauri -- signer generate -w %USERPROFILE%\\.tauri\\httpc-updater.key",
    );
  }
  const keyLabel = keyIsFile ? keyInput : "(from TAURI_SIGNING_PRIVATE_KEY content)";

  console.log(`httpc release ${tag}`);
  console.log(`  repo:        ${repo}`);
  console.log(`  version:     ${pkg.version} -> ${version}`);
  console.log(`  signing key: ${keyLabel}`);
  console.log(`  artifacts:   release-artifacts/${tag}/`);

  if (args.dryRun) {
    if (pkg.version !== version || cargoVersion !== version) {
      console.log(`  would bump: gui/package.json, gui/package-lock.json, Cargo.toml`);
    }
    if (!args.skipBuild) {
      console.log(`  would run:  npm run tauri -- build --bundles nsis (in gui/)`);
    }
    console.log("  would generate: latest.json, SHA256SUMS.txt, notes.md");
    console.log("\ndry run: nothing changed.");
    return;
  }

  let password = process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD;
  if (!args.skipBuild && password === undefined) {
    if (args.noPrompt) {
      fail("TAURI_SIGNING_PRIVATE_KEY_PASSWORD is not set and --no-prompt was passed");
    }
    password = await promptPassword("Signing key password: ");
  }
  password = password ?? "";

  if (!args.skipBump) {
    if (pkg.version !== version) {
      console.log(`\n==> Bumping gui/package.json to ${version}`);
      spawn(npmCmd, ["version", version, "--no-git-tag-version"], {
        cwd: guiDir,
        stdio: "inherit",
      });
    }
    if (cargoVersion !== version) {
      console.log(`==> Bumping Cargo.toml workspace version to ${version}`);
      writeCargoVersion(version);
    }
  }

  if (!args.skipBuild) {
    console.log("\n==> Building NSIS bundle (can take several minutes)");
    spawn(
      npmCmd,
      ["run", "tauri", "--", "build", "--bundles", "nsis"],
      {
        cwd: guiDir,
        stdio: "inherit",
        env: {
          ...process.env,
          TAURI_SIGNING_PRIVATE_KEY: keyInput,
          TAURI_SIGNING_PRIVATE_KEY_PASSWORD: password,
        },
      },
    );
  }

  const installer = findInstaller(version);
  const outDir = path.join(root, "release-artifacts", tag);
  mkdirSync(outDir, { recursive: true });

  const installerOut = path.join(outDir, path.basename(installer));
  copyFileSync(installer, installerOut);
  copyFileSync(`${installer}.sig`, `${installerOut}.sig`);

  const notesPath = path.join(outDir, "notes.md");
  const notes = args.notesFile
    ? readFileSync(path.resolve(args.notesFile), "utf8")
    : (args.notes ?? "");
  writeFileSync(notesPath, notes, "utf8");

  console.log(`\n==> Generating latest.json in ${outDir}`);
  spawn(process.execPath, [
    path.join(root, "scripts", "release-manifest.mjs"),
    "--version",
    version,
    "--tag",
    tag,
    "--installer",
    installerOut,
    "--notes-file",
    notesPath,
    "--repo",
    repo,
    "--out",
    path.join(outDir, "latest.json"),
  ], { stdio: "inherit" });

  const sha256 = createHash("sha256")
    .update(readFileSync(installerOut))
    .digest("hex");
  writeFileSync(
    path.join(outDir, "SHA256SUMS.txt"),
    `${sha256}  ${path.basename(installerOut)}\n`,
    "utf8",
  );

  const branch = spawn("git", ["rev-parse", "--abbrev-ref", "HEAD"]) || "<branch>";
  const rel = path.relative(root, outDir).replaceAll(path.sep, "/");
  const exe = `${rel}/${path.basename(installerOut)}`;
  const sig = `${exe}.sig`;
  const latest = `${rel}/latest.json`;
  const notesRel = `${rel}/notes.md`;

  console.log(`
==> Release artifacts ready in ${outDir}
    ${path.basename(installerOut)}
    ${path.basename(installerOut)}.sig
    latest.json
    notes.md
    SHA256SUMS.txt
    sha256 ${sha256}

Next steps (review before running):
  1. git diff -- gui/package.json gui/package-lock.json Cargo.toml Cargo.lock
  2. git add gui/package.json gui/package-lock.json Cargo.toml Cargo.lock
     git commit -m "release: ${tag}"
  3. git tag ${tag}
     git push origin ${branch} --tags
  4. Create/publish GitHub Release ${tag} (NOT draft, NOT prerelease):
       upload ${exe}
       upload ${latest}
       optional: ${sig}
       title: httpc ${version}
       notes: ${notesRel}
     Web: https://github.com/${repo}/releases/new?tag=${tag}
     gh:  gh release create ${tag} "${exe}" "${latest}" --title "httpc ${version}" --notes-file "${notesRel}" --latest
  5. Verify: https://github.com/${repo}/releases/latest/download/latest.json

First updater-enabled release: 0.2.0 must be installed manually (0.1.0 has no
updater). Publish 0.2.1 afterwards to exercise the automatic update path.
`);
}

main().catch((error) => {
  console.error(`\nerror: ${error instanceof Error ? error.message : String(error)}`);
  process.exit(1);
});
