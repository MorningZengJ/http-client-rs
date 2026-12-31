#!/usr/bin/env node
/**
 * Local release orchestrator for httpc (current platform, GitHub Releases).
 *
 * It does NOT touch git history or publish anything. It:
 *   1. bumps gui/package.json + root Cargo.toml (unless --skip-bump)
 *   2. prompts for the signing-key password (hidden; or reads the env)
 *   3. builds the bundles for the current platform with updater artifacts
 *      (Windows NSIS, macOS app + DMG, Linux deb + AppImage; see
 *      tauri.<platform>.conf.json)
 *   4. copies the updater artifacts and their .sig files to
 *      release-artifacts/<tag>/
 *   5. generates latest.json + notes.md + SHA256SUMS.txt
 *   6. prints the exact commit/tag/push commands
 *      (with --publish: commits the version bump, tags, and pushes;
 *       the tag-triggered `.github/workflows/release.yml` then runs the
 *       checks, builds every platform natively, and publishes the Release)
 *
 * Only the current OS is built locally. Pushing a tag builds Windows x64,
 * macOS arm64/x64 and Linux x64 on GitHub Actions.
 *
 * Usage:
 *   node scripts/release.mjs                    # interactive wizard (no args)
 *   node scripts/release.mjs --version 0.2.0 --notes-file release-notes.md
 *   node scripts/release.mjs --version 0.2.0 --notes-dir docs/release-notes/0.2.0
 *   node scripts/release.mjs --version 0.2.0 --notes-file notes.md --publish
 *   node scripts/release.mjs --version 0.2.0 --notes "..." --dry-run
 *
 * Options:
 *   --version <x.y.z>    required
 *   --tag <tag>          default v<version>
 *   --notes <text>       release notes (or use --notes-file/--notes-dir)
 *   --notes-file <path>
 *   --notes-dir <path>   directory with <locale>.md files (en.md required).
 *                        Defaults to docs/release-notes/<version>/ when it exists.
 *   --notes-from-tag     use the annotated tag message as the release notes
 *                        (the source the github-release skill writes to the tag)
 *   --repo <owner/repo>  default MorningZengJ/http-client-rs
 *   --key <path>         default %USERPROFILE%\.tauri\httpc-updater.key
 *   --skip-bump          versions already bumped
 *   --skip-build         reuse the existing bundles for the current platform
 *   --skip-checks        bypass fmt/clippy/tests/version consistency (resume only)
 *   --allow-dirty        allow a dirty working tree
 *   --no-prompt          require TAURI_SIGNING_PRIVATE_KEY_PASSWORD from env
 *   --publish            commit the version bump, tag, and push; the Release
 *                        workflow builds and publishes on the pushed tag
 *   --yes                skip the publish confirmation prompt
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
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import {
  combineLocalizedNotes,
  localeList,
  notesDirFor,
  readLocalizedNotes,
} from "./release-notes.mjs";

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
    "notes-dir",
    "notes-from-tag",
    "repo",
    "key",
    "skip-bump",
    "skip-build",
    "skip-checks",
    "allow-dirty",
    "no-prompt",
    "dry-run",
    "publish",
    "yes",
  ]);
  const flags = new Set([
    "skip-bump",
    "skip-build",
    "skip-checks",
    "allow-dirty",
    "no-prompt",
    "notes-from-tag",
    "dry-run",
    "publish",
    "yes",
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

/**
 * npm is a .cmd shim on Windows. Newer Node versions refuse to spawn it
 * directly (EINVAL), and `shell: true` with an args array is deprecated
 * because the values are only concatenated (DEP0190). Node's documented
 * alternative is to spawn cmd.exe ourselves:
 * https://nodejs.org/api/child_process.html#spawning-bat-and-cmd-files-on-windows
 * Args stay an array, so Node still quotes them; callers must pass fixed
 * or validated values because cmd.exe re-parses the quoted command line.
 */
function spawnNpm(args, options = {}) {
  if (process.platform !== "win32") return spawn(npmCmd, args, options);
  return spawn(
    process.env.ComSpec || "cmd.exe",
    ["/d", "/s", "/c", npmCmd, ...args],
    options,
  );
}

/**
 * HTTP/3 is compiled behind reqwest's experimental cfg. `.cargo/config.toml`
 * supplies it; a release built without it silently loses the HTTP/3 token.
 * Release builds must not rely on the developer's RUSTFLAGS.
 */
function checkReqwestUnstableCfg() {
  const configPath = path.join(root, ".cargo", "config.toml");
  const text = existsSync(configPath) ? readFileSync(configPath, "utf8") : "";
  if (!text.includes("reqwest_unstable")) {
    fail(
      "HTTP/3 preflight failed: .cargo/config.toml must set " +
        'rustflags = ["--cfg", "reqwest_unstable"]',
    );
  }
  console.log("  ✓ reqwest_unstable cfg present");
}

/**
 * Local quality gate before the (slow) release build. GitHub Actions runs
 * the same checks in `.github/workflows/ci.yml` on every push and pull
 * request, so this is the local release preflight (and the gate for a
 * locally prepared release). `--skip-checks` is an escape hatch for
 * resuming a release whose checks already passed.
 */
function runPreflightChecks(version) {
  console.log("\n==> Running preflight checks (pass --skip-checks to bypass)");
  checkReqwestUnstableCfg();
  const inherit = { stdio: "inherit" };
  spawn("cargo", ["fmt", "--all", "--check"], inherit);
  spawn(
    "cargo",
    [
      "clippy",
      "--workspace",
      "--all-targets",
      "--all-features",
      "--",
      "-D",
      "warnings",
    ],
    inherit,
  );
  spawn("cargo", ["test", "--workspace", "--all-targets"], inherit);
  spawnNpm(["test"], { cwd: guiDir, ...inherit });
  spawnNpm(["run", "lint"], { cwd: guiDir, ...inherit });
  spawnNpm(["run", "format:check"], { cwd: guiDir, ...inherit });
  spawn(
    process.execPath,
    [
      path.join(root, "scripts", "check-version-consistency.mjs"),
      "--version",
      version,
    ],
    inherit,
  );
}

/** Like spawn(), but returns null instead of exiting (optional probes). */
function capture(cmd, args, options = {}) {
  const result = spawnSync(cmd, args, {
    cwd: root,
    encoding: "utf8",
    ...options,
  });
  if (result.error || result.status !== 0) return null;
  return (result.stdout ?? "").trim();
}

function versionTags() {
  return (capture("git", ["tag", "--sort=-version:refname"]) ?? "")
    .split("\n")
    .map((tag) => tag.trim())
    .filter((tag) => /^v\d+\.\d+\.\d+$/.test(tag));
}

/** True when a tagged release already ships the Tauri updater. */
function tagHasUpdater(tag) {
  const cargo = capture("git", ["show", `${tag}:gui/src-tauri/Cargo.toml`]);
  if (!cargo || !cargo.includes("tauri-plugin-updater")) return false;
  const conf = capture("git", ["show", `${tag}:gui/src-tauri/tauri.conf.json`]);
  return (
    conf !== null &&
    /"createUpdaterArtifacts"\s*:\s*(true|"v1Compatible")/.test(conf)
  );
}

/**
 * The first updater-enabled release still needs a manual install by users of
 * older versions, and the release after it is the first chance to exercise the
 * automatic update path. Print that guidance only while no older tag ships the
 * updater, and name the real next version.
 */
function updaterOnboardingHint(version, tags = versionTags()) {
  const older = tags
    .map((tag) => ({ tag, version: tag.slice(1) }))
    .filter((entry) => compareSemver(entry.version, version) < 0);
  if (older.some((entry) => tagHasUpdater(entry.tag))) return null;

  const previous = older.sort((a, b) => compareSemver(b.version, a.version))[0];
  const next = bumpPatch(version);
  const installed = previous
    ? ` must be installed manually (${previous.version} has no updater).`
    : ".";
  return (
    `First updater-enabled release: ${version}${installed} ` +
    `Publish ${next} afterwards to exercise the automatic update path.`
  );
}

/** Release notes from git log when the caller did not provide any. */
function autoReleaseNotes() {
  const tags = versionTags();
  const previous = tags[0];
  const log = capture("git", [
    "log",
    previous ? `${previous}..HEAD` : "-20",
    "--pretty=format:- %s",
    "--reverse",
  ]);
  if (!log) return "";
  return previous ? `Changes since ${previous}:\n\n${log}` : `Changes:\n\n${log}`;
}

function readLocalizedNotesOrFail(dir) {
  try {
    return readLocalizedNotes(dir);
  } catch (error) {
    fail(error instanceof Error ? error.message : String(error));
  }
}

/** Annotated tag message for `tag`, trimmed; empty when there is none. */
function tagNotes(tag) {
  return capture("git", [
    "for-each-ref",
    "--format=%(contents)",
    `refs/tags/${tag}`,
  ]) ?? "";
}

/**
 * Resolve the single notes source: --notes > --notes-file > --notes-dir >
 * docs/release-notes/<version>/ (when present) > --notes-from-tag > git log.
 */
function resolveNotes({ args, version, tag }) {
  const explicit = [
    args.notes !== undefined,
    !!args.notesFile,
    !!args.notesDir,
    !!args.notesFromTag,
  ].filter(Boolean).length;
  if (explicit > 1) {
    fail("use only one of --notes, --notes-file, --notes-dir, --notes-from-tag");
  }

  if (args.notes !== undefined) return { mode: "inline" };
  if (args.notesFile) return { mode: "file" };

  if (args.notesFromTag) {
    const notes = tagNotes(tag);
    if (!notes) {
      fail(
        `tag ${tag} has no annotation message; create an annotated tag ` +
          "or pass --notes/--notes-file",
      );
    }
    return { mode: "tag", tag, notes };
  }

  const dir = args.notesDir
    ? path.resolve(root, args.notesDir)
    : notesDirFor(root, version);
  if (existsSync(dir)) {
    const notes = readLocalizedNotesOrFail(dir);
    if (notes) return { mode: "localized", dir, notes };
    if (args.notesDir) fail(`no .md release notes found in ${dir}`);
  } else if (args.notesDir) {
    fail(`release notes directory not found: ${dir}`);
  }
  return { mode: "git" };
}

function bumpPatch(version) {
  const [major, minor, patch] = parseSemver(version);
  return `${major}.${minor}.${patch + 1}`;
}

function suggestVersion(current) {
  // The first updater-enabled release is a minor bump; later ones are patches.
  if (versionTags().length === 0) {
    const [major, minor] = parseSemver(current);
    return `${major}.${minor + 1}.0`;
  }
  return bumpPatch(current);
}

function isYes(value) {
  return /^(y|yes)$/i.test(value);
}

/** One readline for the whole wizard; TTY prompts or piped answers. */
function createPrompter() {
  if (process.stdin.isTTY === true) {
    const rl = createInterface({
      input: process.stdin,
      output: process.stdout,
    });
    let closed = false;
    let pending = null;
    rl.on("close", () => {
      closed = true;
      if (pending) {
        const resolve = pending;
        pending = null;
        resolve({ eof: true, value: "" });
      }
    });
    rl.on("SIGINT", () => {
      rl.close();
      process.exit(130);
    });
    return {
      ask(prompt, defaultValue = "") {
        if (closed) return Promise.resolve({ eof: true, value: "" });
        return new Promise((resolve) => {
          pending = resolve;
          rl.question(
            `${prompt}${defaultValue ? ` [${defaultValue}]` : ""}: `,
            (answer) => {
              pending = null;
              resolve({ eof: false, value: answer.trim() || defaultValue });
            },
          );
        });
      },
      close() {
        if (!closed) rl.close();
      },
    };
  }

  // Piped input (tests/CI): collect lines; rl.question would lose buffered
  // lines once the pipe closes.
  const rl = createInterface({
    input: process.stdin,
    output: process.stdout,
    terminal: false,
  });
  const lines = [];
  const waiters = [];
  let closed = false;

  const settle = (line) => {
    if (waiters.length > 0) {
      const resolve = waiters.shift();
      resolve(line);
    } else {
      lines.push(line);
    }
  };

  rl.on("line", settle);
  rl.on("close", () => {
    closed = true;
    while (waiters.length > 0) waiters.shift()(null);
  });
  rl.on("SIGINT", () => {
    rl.close();
    process.exit(130);
  });

  return {
    ask(prompt, defaultValue = "") {
      process.stdout.write(
        `${prompt}${defaultValue ? ` [${defaultValue}]` : ""}: `,
      );
      const finish = (line) => ({
        eof: false,
        value: line.trim() || defaultValue,
      });
      if (lines.length > 0) return Promise.resolve(finish(lines.shift()));
      if (closed) return Promise.resolve({ eof: true, value: "" });
      return new Promise((resolve) => {
        waiters.push((line) =>
          resolve(line === null ? { eof: true, value: "" } : finish(line)),
        );
      });
    },
    close() {
      if (!closed) rl.close();
    },
  };
}

async function wizardAsk(prompter, prompt, fallback) {
  const result = await prompter.ask(prompt, fallback);
  if (result.eof) {
    fail("interactive input ended; pass --version for non-interactive use");
  }
  return result.value;
}

async function runWizard({ args, pkg }) {
  const prompter = createPrompter();
  try {
    console.log(`\nhttpc release wizard (current ${pkg.version})`);
    const suggested = suggestVersion(pkg.version);
    const version = await wizardAsk(prompter, "New version", suggested);
    parseSemver(version);

    const defaultDir = `docs/release-notes/${version}`;
    const defaultNotes = `docs/release-notes/${version}.md`;
    let notesDir = "";
    let notesFile = "";
    let notes;
    let localizedNotes = null;

    if (existsSync(path.join(root, defaultDir))) {
      localizedNotes = readLocalizedNotesOrFail(path.join(root, defaultDir));
      if (localizedNotes) {
        const useExisting = await wizardAsk(
          prompter,
          `Use existing release notes ${defaultDir}/ (${localeList(localizedNotes)})? (Y/n)`,
          "y",
        );
        if (isYes(useExisting)) notesDir = defaultDir;
      }
    }
    if (!notesDir && existsSync(path.join(root, defaultNotes))) {
      const useExisting = await wizardAsk(
        prompter,
        `Use existing release notes ${defaultNotes}? (Y/n)`,
        "y",
      );
      if (isYes(useExisting)) notesFile = defaultNotes;
    }
    if (!notesDir && !notesFile) {
      const choice = await wizardAsk(
        prompter,
        "Release notes: [1] auto from git log, [2] existing file, [3] inline",
        "1",
      );
      if (choice === "2") {
        const file = await wizardAsk(
          prompter,
          "Notes file (relative to repo root or absolute)",
          defaultNotes,
        );
        const resolved = path.resolve(root, file);
        if (!existsSync(resolved)) fail(`notes file not found: ${resolved}`);
        notesFile = file;
      } else if (choice === "3") {
        const inline = await wizardAsk(prompter, "Notes text (single line)", "");
        if (inline) notes = inline;
      }
    }

    let publish = isYes(
      await wizardAsk(
        prompter,
        "Publish to GitHub (commit/tag/push; the Release workflow builds and publishes)? (y/N)",
        "n",
      ),
    );
    if (publish && !args.dryRun) {
      const dirty = (capture("git", ["status", "--porcelain"]) ?? "").trim();
      if (dirty) {
        console.log("note: working tree is dirty; publishing requires a clean tree.");
        console.log(
          dirty
            .split("\n")
            .slice(0, 10)
            .map((line) => `  ${line}`)
            .join("\n"),
        );
        const local = await wizardAsk(
          prompter,
          "Skip GitHub publishing and build local artifacts only? (y/N)",
          "n",
        );
        if (isYes(local)) {
          publish = false;
          args.allowDirty = true;
        } else {
          console.log(
            "Publishing needs a clean tree: commit or stash the changes above, then rerun.",
          );
          return null;
        }
      }
    }
    if (!publish && !args.dryRun && !args.allowDirty) {
      const dirty = (capture("git", ["status", "--porcelain"]) ?? "").trim();
      if (dirty) {
        console.log("note: working tree is dirty; local artifacts will not match a commit.");
        const allow = await wizardAsk(
          prompter,
          "Continue with a dirty tree? (y/N)",
          "n",
        );
        if (!isYes(allow)) {
          console.log("release cancelled.");
          return null;
        }
        args.allowDirty = true;
      }
    }
    if (args.dryRun) {
      const dirty = (capture("git", ["status", "--porcelain"]) ?? "").trim();
      if (dirty) {
        args.allowDirty = true;
        console.log("note: dry run with a dirty tree (nothing is changed).");
      }
    }

    const build = isYes(
      await wizardAsk(prompter, "Build bundles for this platform now? (Y/n)", "y"),
    );
    const skipBuild = !build;

    console.log("\nRelease plan:");
    console.log(`  version: ${version}`);
    console.log(
      `  notes:   ${
        notesDir
          ? `${notesDir}/ (${localeList(localizedNotes)})`
          : notesFile || (notes ? "(inline)" : "auto from git log")
      }`,
    );
    console.log(`  build:   ${skipBuild ? "no (reuse existing bundles)" : "yes"}`);
    console.log(
      `  publish: ${publish ? "yes" : "no (local artifacts + printed steps)"}`,
    );
    const proceed = isYes(await wizardAsk(prompter, "Proceed? (Y/n)", "y"));
    if (!proceed) {
      console.log("release cancelled.");
      return null;
    }

    args.version = version;
    args.notesDir = notesDir || undefined;
    args.notesFile = notesFile || undefined;
    if (notes !== undefined) args.notes = notes;
    args.publish = publish;
    args.skipBuild = skipBuild;
    // The plan + proceed prompt is the confirmation for the publish phase.
    if (publish) args.yes = true;
    return version;
  } finally {
    prompter.close();
  }
}

function confirm(prompt) {
  if (!process.stdin.isTTY) {
    fail("confirmation requires a TTY; pass --yes for unattended publishing");
  }
  return new Promise((resolve) => {
    const rl = createInterface({ input: process.stdin, output: process.stdout });
    rl.question(`${prompt} [y/N] `, (answer) => {
      rl.close();
      resolve(/^(y|yes)$/i.test(answer.trim()));
    });
  });
}

async function publishRelease({ args, version, tag, repo, branch }) {
  console.log(`\n==> Publishing ${tag} to GitHub`);
  if (!args.yes) {
    const ok = await confirm(
      `Commit version files, create/push tag ${tag}, and let the Release workflow publish?`,
    );
    if (!ok) {
      console.log("publish cancelled; local artifacts remain in release-artifacts/.");
      return;
    }
  }

  const versionFiles = [
    "gui/package.json",
    "gui/package-lock.json",
    "Cargo.toml",
    "Cargo.lock",
  ];
  spawn("git", ["add", ...versionFiles]);
  const staged = spawnSync("git", ["diff", "--cached", "--quiet"], {
    cwd: root,
  });
  if (staged.error) fail(`git diff failed: ${staged.error.message}`);
  if (staged.status === 1) {
    spawn("git", ["commit", "-m", `chore(release): ${tag}`]);
  } else {
    console.log("no version-file changes to commit; tagging the current HEAD");
  }

  spawn("git", ["tag", "-a", tag, "-m", `httpc ${version}`]);
  spawn("git", ["push", "origin", branch]);
  spawn("git", ["push", "origin", tag]);

  console.log(
    `\nPushed ${tag}. The tag-triggered Release workflow ` +
      "(.github/workflows/release.yml) will run the checks, build the " +
      "Windows, macOS and Linux bundles, and publish the GitHub Release.",
  );
  console.log(
    `Watch: gh run list --workflow release.yml --limit 5` +
      `  (https://github.com/${repo}/actions/workflows/release.yml)`,
  );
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

/**
 * Bundle directories for the current platform, in lookup order.
 *
 * Cargo builds the workspace into <root>/target; a standalone build from
 * gui/src-tauri uses gui/src-tauri/target. Both are checked.
 */
function bundleRoots() {
  const targetRoot = process.env.CARGO_TARGET_DIR
    ? path.resolve(root, process.env.CARGO_TARGET_DIR)
    : path.join(root, "target");
  return [
    path.join(targetRoot, "release", "bundle"),
    path.join(guiDir, "src-tauri", "target", "release", "bundle"),
  ];
}

/** macOS arch suffix used in GitHub release asset names (x64 / aarch64). */
function macArch() {
  return process.arch === "arm64" ? "aarch64" : "x64";
}

/**
 * Find the updater artifacts Tauri produced for the current platform and
 * return `{ source, name }` pairs using the GitHub release asset names
 * (`httpc_<version>_<arch>.app.tar.gz` etc.). Each artifact must have a
 * matching `.sig`; a missing signature fails before anything is copied.
 */
function collectLocalAssets(version) {
  const bundles = bundleRoots().filter((dir) => existsSync(dir));
  if (bundles.length === 0) {
    fail(
      `bundle directory not found. Looked in:\n  ${bundleRoots().join("\n  ")}`,
    );
  }

  const wanted = [];
  if (process.platform === "win32") {
    wanted.push({
      dir: "nsis",
      filter: (name) => name === `httpc_${version}_x64-setup.exe`,
      name: (name) => name,
    });
  } else if (process.platform === "darwin") {
    const arch = macArch();
    wanted.push({
      dir: "macos",
      filter: (name) => name === "httpc.app.tar.gz",
      name: () => `httpc_${version}_${arch}.app.tar.gz`,
    });
  } else {
    wanted.push(
      {
        dir: "appimage",
        filter: (name) => name === `httpc_${version}_amd64.AppImage`,
        name: (name) => name,
      },
      {
        dir: "deb",
        filter: (name) => name === `httpc_${version}_amd64.deb`,
        name: (name) => name,
      },
    );
  }

  const assets = [];
  for (const spec of wanted) {
    let source = null;
    for (const bundleDir of bundles) {
      const dir = path.join(bundleDir, spec.dir);
      if (!existsSync(dir)) continue;
      const matches = readdirSync(dir)
        .filter((name) => spec.filter(name))
        .map((name) => path.join(dir, name))
        .sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
      if (matches.length > 0) {
        source = matches[0];
        break;
      }
    }
    if (!source) {
      fail(
        `no ${spec.dir} updater artifact for ${version} found in:\n` +
          bundles.map((dir) => `  ${path.join(dir, spec.dir)}`).join("\n"),
      );
    }
    if (!existsSync(`${source}.sig`)) {
      fail(`signature missing: ${source}.sig (createUpdaterArtifacts/signing env)`);
    }
    assets.push({ source, name: spec.name(path.basename(source)) });
  }
  return assets;
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  if (args.help) {
    usage();
    return;
  }

  const pkg = JSON.parse(readFileSync(path.join(guiDir, "package.json"), "utf8"));
  const cargoVersion = readCargoVersion();

  if (!args.version) {
    const chosen = await runWizard({ args, pkg });
    if (!chosen) return;
    args.version = chosen;
  }

  const version = args.version;
  if (!version) fail("--version is required (e.g. --version 0.2.0)");
  parseSemver(version);
  const tag = args.tag || `v${version}`;
  const repo = args.repo || "MorningZengJ/http-client-rs";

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

  // Validate the notes source before the (slow) build so a missing
  // translation or malformed directory fails fast.
  const notesInput = resolveNotes({ args, version, tag });

  if (args.publish) {
    if (args.allowDirty && !args.dryRun) {
      fail("--publish cannot be combined with --allow-dirty; commit unrelated changes first");
    }
    if (args.allowDirty) {
      console.log("note: --allow-dirty is only tolerated for a publish dry-run.");
    }
    const existingTag = capture("git", ["tag", "--list", tag]);
    if (existingTag) fail(`tag already exists locally: ${tag}`);
    if (args.skipBump) {
      const dirty = (capture("git", ["status", "--porcelain"]) ?? "").trim();
      const allowed = new Set([
        "gui/package.json",
        "gui/package-lock.json",
        "Cargo.toml",
        "Cargo.lock",
      ]);
      const unexpected = dirty
        .split("\n")
        .filter(Boolean)
        .map((line) => line.slice(3).trim().replaceAll("\\", "/"))
        .filter((file) => !allowed.has(file));
      if (unexpected.length > 0) {
        fail(
          "--publish requires a clean tree except for the version files.\n" +
            `Unexpected changes:\n  ${unexpected.join("\n  ")}`,
        );
      }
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

  if (args.skipChecks) {
    console.log("\nnote: --skip-checks set; skipping fmt/clippy/tests/version consistency.");
  } else {
    runPreflightChecks(version);
  }

  if (args.dryRun) {
    if (pkg.version !== version || cargoVersion !== version) {
      console.log(`  would bump: gui/package.json, gui/package-lock.json, Cargo.toml`);
    }
    if (!args.skipBuild) {
      console.log(`  would run:  npm run tauri -- build (in gui/)`);
    }
    console.log(
      notesInput.mode === "localized"
        ? "  would generate: latest.json (notes + notes_i18n), SHA256SUMS.txt, notes.md"
        : "  would generate: latest.json, SHA256SUMS.txt, notes.md",
    );
    if (notesInput.mode === "localized") {
      console.log(
        `  would use:  ${path
          .relative(root, notesInput.dir)
          .replaceAll(path.sep, "/")}/ (${localeList(notesInput.notes)})`,
      );
    } else if (notesInput.mode === "file") {
      console.log(`  would use:  ${args.notesFile}`);
    } else if (notesInput.mode === "inline") {
      console.log("  would use:  inline --notes text");
    } else if (notesInput.mode === "tag") {
      console.log(`  would use:  annotated tag ${tag} message`);
    } else {
      console.log("  would derive release notes from git log");
    }
    console.log(
      args.publish
        ? "  would publish: commit version files, tag, push (Release workflow builds and publishes)"
        : "  would print: commit/tag/push steps (pass --publish to automate)",
    );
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
      spawnNpm(["version", version, "--no-git-tag-version"], {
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
    console.log("\n==> Building bundles for this platform (can take several minutes)");
    spawnNpm(
      ["run", "tauri", "--", "build"],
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

  const assets = collectLocalAssets(version);
  const outDir = path.join(root, "release-artifacts", tag);
  mkdirSync(outDir, { recursive: true });

  for (const asset of assets) {
    const target = path.join(outDir, asset.name);
    copyFileSync(asset.source, target);
    copyFileSync(`${asset.source}.sig`, `${target}.sig`);
  }

  const notesPath = path.join(outDir, "notes.md");
  let notes;
  if (notesInput.mode === "localized") {
    notes = combineLocalizedNotes(notesInput.notes);
    console.log(
      `==> Using localized release notes from ${path
        .relative(root, notesInput.dir)
        .replaceAll(path.sep, "/")} ` +
        `(${localeList(notesInput.notes)}; the GitHub body combines all languages)`,
    );
  } else if (notesInput.mode === "file") {
    notes = readFileSync(path.resolve(root, args.notesFile), "utf8");
  } else if (notesInput.mode === "inline") {
    notes = args.notes;
  } else if (notesInput.mode === "tag") {
    notes = notesInput.notes;
    console.log(`==> Using release notes from annotated tag ${tag}`);
  } else {
    notes = autoReleaseNotes();
    console.log(
      "==> Using release notes generated from git log " +
        "(override with --notes/--notes-file/--notes-dir)",
    );
  }
  writeFileSync(notesPath, notes, "utf8");

  const latestPath = path.join(outDir, "latest.json");
  console.log(`\n==> Generating latest.json in ${outDir}`);
  const manifestArgs = [
    path.join(root, "scripts", "release-manifest.mjs"),
    "--version",
    version,
    "--tag",
    tag,
    "--assets-dir",
    outDir,
    "--repo",
    repo,
    "--out",
    latestPath,
  ];
  if (notesInput.mode === "localized") {
    manifestArgs.push(
      "--notes-dir",
      path.relative(root, notesInput.dir).replaceAll(path.sep, "/"),
    );
  } else {
    manifestArgs.push("--notes-file", notesPath);
  }
  spawn(process.execPath, manifestArgs, { stdio: "inherit" });

  const sha256Lines = assets
    .map((asset) => {
      const target = path.join(outDir, asset.name);
      return `${createHash("sha256").update(readFileSync(target)).digest("hex")}  ${asset.name}`;
    })
    .join("\n");
  writeFileSync(path.join(outDir, "SHA256SUMS.txt"), `${sha256Lines}\n`, "utf8");

  const branch =
    capture("git", ["rev-parse", "--abbrev-ref", "HEAD"]) || "<branch>";
  const rel = path.relative(root, outDir).replaceAll(path.sep, "/");

  const artifactLines = assets
    .map((asset) => `    ${asset.name}\n    ${asset.name}.sig`)
    .join("\n");
  console.log(`
==> Release artifacts ready in ${outDir}
${artifactLines}
    latest.json
    notes.md
    SHA256SUMS.txt
`);

  if (args.publish) {
    await publishRelease({ args, version, tag, repo, branch });
  } else {
    // The notes source may be dirty too (for example after the dirty-tree
    // fallback); include it so following these steps leaves a complete
    // release commit instead of silently dropping the notes changes.
    const releaseFiles = [
      "gui/package.json",
      "gui/package-lock.json",
      "Cargo.toml",
      "Cargo.lock",
    ];
    if (notesInput.mode === "localized") {
      releaseFiles.push(
        path.relative(root, notesInput.dir).replaceAll(path.sep, "/"),
      );
    } else if (notesInput.mode === "file") {
      releaseFiles.push(
        path
          .relative(root, path.resolve(root, args.notesFile))
          .replaceAll(path.sep, "/"),
      );
    }
    const files = releaseFiles.join(" ");
    console.log(`
Next steps (review before running):
  1. git diff -- ${files}
  2. git add ${files}
     git commit -m "chore(release): ${tag}"
  3. git tag -a ${tag} -m "httpc ${version}"
     git push origin ${branch}
     git push origin ${tag}
  4. The tag push triggers .github/workflows/release.yml, which runs the
     checks, builds the Windows, macOS and Linux bundles, and publishes the
     GitHub Release (the local files in ${rel}/ are for reference and cover
     the current platform only).
  5. Verify: https://github.com/${repo}/releases/latest/download/latest.json

To automate steps 2-3 next time: commit or stash changes so the tree is clean,
then re-run with --publish (local publishing is handled by the Release workflow).
`);
  }

  const onboarding = updaterOnboardingHint(version);
  if (onboarding) {
    console.log(`\n${onboarding}\n`);
  }
}

main().catch((error) => {
  console.error(`\nerror: ${error instanceof Error ? error.message : String(error)}`);
  process.exit(1);
});
