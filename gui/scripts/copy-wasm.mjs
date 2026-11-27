/**
 * Copy curlconverter's browser runtime WASM into `public/` so Vite serves
 * them at the web root (`/tree-sitter.wasm`, `/tree-sitter-bash.wasm`).
 *
 * curlconverter's web parser hardcodes those root-relative paths, and the
 * files ship inside npm packages rather than the app source. Running this
 * from `predev` / `prebuild` keeps the copies in sync with node_modules;
 * the copies themselves are gitignored.
 */
import { copyFileSync, mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const guiRoot = dirname(dirname(fileURLToPath(import.meta.url)));
const require = createRequire(join(guiRoot, "package.json"));
const publicDir = join(guiRoot, "public");

const assets = [
  [
    join(dirname(require.resolve("web-tree-sitter")), "tree-sitter.wasm"),
    "tree-sitter.wasm",
  ],
  [
    join(
      dirname(require.resolve("curlconverter/package.json")),
      "dist",
      "tree-sitter-bash.wasm",
    ),
    "tree-sitter-bash.wasm",
  ],
];

mkdirSync(publicDir, { recursive: true });
for (const [source, name] of assets) {
  const target = join(publicDir, name);
  copyFileSync(source, target);
  console.log(`[copy-wasm] ${name}`);
}
