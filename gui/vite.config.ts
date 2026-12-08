import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react()],

  test: {
    // ~73 test files, several of which dynamic-import whole modules (store,
    // Monaco). Letting Vitest spawn one fork per file means 70+ concurrent
    // workers each paying ~1.5s startup; under that load a trivial guard
    // test's cold `import()` exceeded the default 5s timeout. Cap the pool
    // and give module-loading tests enough headroom.
    maxWorkers: "50%",
    testTimeout: 15_000,
  },

  resolve: {
    alias: [
      // monaco-yaml's worker manager predates Monaco 0.57's web-worker
      // API; the shim adapts it (see src/editor/monacoWorkerManager.ts).
      {
        find: /^monaco-worker-manager$/,
        replacement: fileURLToPath(new URL("./src/editor/monacoWorkerManager.ts", import.meta.url)),
      },
      {
        // The manager's worker entry still imports the pre-0.57 Monaco
        // layout path; the 0.57 exports map expects the shorter one.
        find: "monaco-editor/esm/vs/editor/editor.worker.js",
        replacement: "monaco-editor/editor/editor.worker.js",
      },
    ],
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
