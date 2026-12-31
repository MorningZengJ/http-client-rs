import assert from "node:assert/strict";
import test from "node:test";
import {
  PLATFORM_KEYS,
  artifactNames,
  buildUpdaterDownloadUrl,
  isUpdaterArtifact,
  isUpdaterSignature,
  matchArtifact,
  missingBasePlatforms,
  platformEntries,
} from "./release-assets.mjs";

const VERSION = "0.6.3";
const TAG = "v0.6.3";
const REPO = "MorningZengJ/http-client-rs";
const DEB_KEY = ["linux-x86_64", "deb"].join("-");

function fullRelease() {
  const assets = artifactNames(VERSION);
  const signatures = {};
  for (const name of assets) signatures[name] = `sig:${name}`;
  return { assets, signatures };
}

test("artifactNames lists the Tauri updater artifacts for a version", () => {
  assert.deepEqual(artifactNames(VERSION), [
    "httpc_0.6.3_x64-setup.exe",
    "httpc_0.6.3_aarch64.app.tar.gz",
    "httpc_0.6.3_x64.app.tar.gz",
    "httpc_0.6.3_amd64.AppImage",
    "httpc_0.6.3_amd64.deb",
  ]);
});

test("matchArtifact extracts the descriptor and version", () => {
  const match = matchArtifact("httpc_0.6.3_aarch64.app.tar.gz");
  assert.equal(match.version, VERSION);
  assert.equal(match.descriptor.platform, "darwin-aarch64");
  assert.equal(match.descriptor.bundle, "app");
  assert.equal(matchArtifact("httpc_0.6.3_x64-setup.exe.sig"), null);
  assert.equal(matchArtifact("notes.md"), null);
});

test("updater artifact and signature detection", () => {
  assert.equal(isUpdaterArtifact("httpc_0.6.3_x64-setup.exe"), true);
  assert.equal(isUpdaterArtifact("httpc_0.6.3_x64-setup.exe.sig"), false);
  assert.equal(isUpdaterSignature("httpc_0.6.3_x64-setup.exe.sig"), true);
  assert.equal(isUpdaterSignature("httpc_0.6.3_x64-setup.exe"), false);
});

test("buildUpdaterDownloadUrl encodes the asset name", () => {
  assert.equal(
    buildUpdaterDownloadUrl(REPO, TAG, "httpc_0.6.3_x64-setup.exe"),
    "https://github.com/MorningZengJ/http-client-rs/releases/download/v0.6.3/httpc_0.6.3_x64-setup.exe",
  );
});

test("platformEntries maps a complete release to base and installer keys", () => {
  const { assets, signatures } = fullRelease();
  const { platforms, missing } = platformEntries({
    assets,
    signatures,
    version: VERSION,
    tag: TAG,
    repo: REPO,
  });

  assert.deepEqual(missing, []);
  assert.deepEqual(missingBasePlatforms(platforms), []);
  for (const key of PLATFORM_KEYS) {
    assert.equal(platforms[key].signature.startsWith("sig:"), true, key);
    assert.match(platforms[key].url, /\/releases\/download\/v0\.6\.3\//, key);
  }
  assert.equal(platforms["windows-x86_64-nsis"].url, platforms["windows-x86_64"].url);
  assert.equal(platforms["darwin-aarch64-app"].url, platforms["darwin-aarch64"].url);
  assert.equal(platforms["linux-x86_64-appimage"].url, platforms["linux-x86_64"].url);
  assert.notEqual(platforms[DEB_KEY].url, platforms["linux-x86_64"].url);
  assert.match(platforms["linux-x86_64"].url, /\.AppImage$/);
  assert.match(platforms[DEB_KEY].url, /\.deb$/);
});

test("platformEntries reports assets and signatures that are missing", () => {
  const { assets, signatures } = fullRelease();
  const withoutSig = { ...signatures };
  delete withoutSig[`httpc_${VERSION}_amd64.AppImage`];

  const result = platformEntries({
    assets: assets.filter((name) => name !== `httpc_${VERSION}_x64-setup.exe`),
    signatures: withoutSig,
    version: VERSION,
    tag: TAG,
    repo: REPO,
  });

  assert.deepEqual(result.missing, [
    { platform: "windows-x86_64", bundle: "nsis", reason: "asset" },
    { platform: "linux-x86_64", bundle: "appimage", reason: "signature" },
  ]);
  assert.deepEqual(missingBasePlatforms(result.platforms), ["windows-x86_64"]);
  assert.equal(DEB_KEY in result.platforms, true);
  assert.equal("linux-x86_64-appimage" in result.platforms, false);
  assert.match(result.platforms["linux-x86_64"].url, /\.deb$/);
});

test("platformEntries ignores assets for another version", () => {
  const assets = artifactNames("0.6.4");
  const signatures = Object.fromEntries(assets.map((name) => [name, "sig"]));
  const { platforms, missing } = platformEntries({
    assets,
    signatures,
    version: VERSION,
    tag: TAG,
    repo: REPO,
  });
  assert.deepEqual(platforms, {});
  assert.equal(missing.length, 5);
});
