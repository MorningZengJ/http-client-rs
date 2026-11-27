/**
 * Pure merge logic for the opt-in "write Postman variables into
 * `http-client.env.json`" action. The file is a JSON object of
 * environment name → variable map; unrelated environments are preserved.
 */

export type EnvMergeFailure =
  | "invalidJson"
  | "invalidDocument"
  | "invalidEnvironment";

export type EnvMergeResult =
  | { ok: true; text: string }
  | { ok: false; reason: EnvMergeFailure; detail?: string };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function mergeImportEnvironment(
  existingText: string | null,
  envName: string,
  variables: Record<string, string>,
): EnvMergeResult {
  const base: Record<string, unknown> = {};
  if (existingText !== null && existingText.trim() !== "") {
    let parsed: unknown;
    try {
      parsed = JSON.parse(existingText.replace(/^\uFEFF/, ""));
    } catch (error) {
      return {
        ok: false,
        reason: "invalidJson",
        detail: String(error),
      };
    }
    if (!isRecord(parsed)) {
      return { ok: false, reason: "invalidDocument" };
    }
    Object.assign(base, parsed);
  }

  const current = base[envName];
  if (current !== undefined && !isRecord(current)) {
    return { ok: false, reason: "invalidEnvironment" };
  }
  base[envName] = { ...(isRecord(current) ? current : {}), ...variables };

  return { ok: true, text: `${JSON.stringify(base, null, 2)}\n` };
}
