// Release asset naming helpers for the multi-platform Tauri updater manifest.
//
// Tauri builds the updater artifacts with names such as
// `httpc_0.6.3_x64-setup.exe`, `httpc_0.6.3_aarch64.app.tar.gz`,
// `httpc_0.6.3_amd64.AppImage` and `httpc_0.6.3_amd64.deb`, each with a
// matching `.sig`. The updater manifest (`latest.json`) maps platform keys
// (`windows-x86_64`, `darwin-aarch64`, `darwin-x86_64`, `linux-x86_64`, plus
// installer-specific keys like `windows-x86_64-nsis`) to the signed asset.
// Keep the matching rules in one place so the manifest generator, the
// consistency check and the local release script agree.

/** Base platform keys the updater looks up, in manifest order. */
export const PLATFORM_KEYS = [
  "windows-x86_64",
  "darwin-aarch64",
  "darwin-x86_64",
  "linux-x86_64",
];

/**
 * Updater artifact descriptors in priority order. The first descriptor for a
 * base platform wins its plain `{os}-{arch}` key; every descriptor also gets
 * its installer-specific key (`{os}-{arch}-{bundle}`).
 */
export const ARTIFACT_DESCRIPTORS = [
  {
    platform: "windows-x86_64",
    bundle: "nsis",
    pattern: /^httpc_(?<version>[^_]+)_x64-setup\.exe$/,
    template: (version) => `httpc_${version}_x64-setup.exe`,
  },
  {
    platform: "darwin-aarch64",
    bundle: "app",
    pattern: /^httpc_(?<version>[^_]+)_aarch64\.app\.tar\.gz$/,
    template: (version) => `httpc_${version}_aarch64.app.tar.gz`,
  },
  {
    platform: "darwin-x86_64",
    bundle: "app",
    pattern: /^httpc_(?<version>[^_]+)_x64\.app\.tar\.gz$/,
    template: (version) => `httpc_${version}_x64.app.tar.gz`,
  },
  {
    platform: "linux-x86_64",
    bundle: "appimage",
    pattern: /^httpc_(?<version>[^_]+)_amd64\.AppImage$/,
    template: (version) => `httpc_${version}_amd64.AppImage`,
  },
  {
    platform: "linux-x86_64",
    bundle: "deb",
    pattern: /^httpc_(?<version>[^_]+)_amd64\.deb$/,
    template: (version) => `httpc_${version}_amd64.deb`,
  },
];

/** Split an updater artifact name into its descriptor and version, or null. */
export function matchArtifact(name) {
  for (const descriptor of ARTIFACT_DESCRIPTORS) {
    const match = descriptor.pattern.exec(name);
    if (match) return { descriptor, version: match.groups.version };
  }
  return null;
}

/** Whether `name` is an updater artifact (not a `.sig` or unrelated file). */
export function isUpdaterArtifact(name) {
  return matchArtifact(name) !== null;
}

/** Updater artifact file names for `version` on every platform. */
export function artifactNames(version) {
  return ARTIFACT_DESCRIPTORS.map((descriptor) => descriptor.template(version));
}

/** Download URL for a release asset, matching the name GitHub stores. */
export function buildUpdaterDownloadUrl(repo, tag, assetName) {
  return `https://github.com/${repo}/releases/download/${tag}/${encodeURIComponent(assetName)}`;
}

/**
 * Build the `platforms` map from the asset names present in a release.
 *
 * `signatures` maps each artifact name to the contents of its `.sig` file.
 * Assets whose version does not match `version` or that have no signature are
 * reported in `missing` and left out of `platforms`.
 */
export function platformEntries({ assets, signatures, version, tag, repo }) {
  const platforms = {};
  const missing = [];

  for (const descriptor of ARTIFACT_DESCRIPTORS) {
    const expected = descriptor.template(version);
    if (!assets.includes(expected)) {
      missing.push({ platform: descriptor.platform, bundle: descriptor.bundle, reason: "asset" });
      continue;
    }
    const signature = signatures[expected];
    if (typeof signature !== "string" || signature.trim() === "") {
      missing.push({ platform: descriptor.platform, bundle: descriptor.bundle, reason: "signature" });
      continue;
    }
    const entry = {
      signature: signature.trim(),
      url: buildUpdaterDownloadUrl(repo, tag, expected),
    };
    const baseKey = descriptor.platform;
    if (!(baseKey in platforms)) platforms[baseKey] = entry;
    platforms[`${baseKey}-${descriptor.bundle}`] = entry;
  }

  return { platforms, missing };
}

/** Base platform keys not present in `platforms`. */
export function missingBasePlatforms(platforms) {
  return PLATFORM_KEYS.filter((key) => !(key in platforms));
}

/** Whether `name` is a signature file for an updater artifact. */
export function isUpdaterSignature(name) {
  return name.endsWith(".sig") && isUpdaterArtifact(name.slice(0, -4));
}
