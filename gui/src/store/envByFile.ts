import { readStorageJson, writeStorageJson } from "../storage";

/** Per-file "Run with" selection: absolute .http path → environment name. */
const LS_ENV_BY_FILE = "httpc.activeEnvByFile";

type EnvByFile = Record<string, string>;

/** Loaded once at import, before any openPath/restoreSession runs. */
const envByFile: EnvByFile = readStorageJson<EnvByFile>(LS_ENV_BY_FILE, {});

/** Environment remembered for `path`, if any. */
export function rememberedEnv(path: string): string | undefined {
  return envByFile[path];
}

/** Persist the remembered environment for a file (null clears it). */
export function rememberActiveEnv(path: string, env: string | null): void {
  if (env) envByFile[path] = env;
  else delete envByFile[path];
  // Storage full/unavailable: the in-memory map still serves this session.
  writeStorageJson(LS_ENV_BY_FILE, envByFile);
}
