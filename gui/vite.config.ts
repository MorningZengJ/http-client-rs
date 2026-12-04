import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";
// @ts-expect-error type error without @types/node package
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react()],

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
