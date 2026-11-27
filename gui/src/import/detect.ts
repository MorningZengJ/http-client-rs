/** Shape detection for imported JSON documents. */

export type DetectedFormat =
  | "postman"
  | "openapi"
  | "swagger"
  | "har"
  | "apifox"
  | null;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * Apifox's native `.apifox.json` is not supported; recognise it so the UI
 * can point users at Apifox's Postman/OpenAPI export instead of failing
 * with a generic format error.
 */
export function isApifoxNative(value: unknown, fileName?: string): boolean {
  if (fileName?.toLowerCase().endsWith(".apifox.json")) return true;
  if (!isRecord(value)) return false;
  const probes = ["apiCollection", "apiFolders", "apifoxProject", "projectId"];
  if (probes.some((key) => key in value)) return true;
  return typeof value.$schema === "string" && value.$schema.includes("apifox");
}

export function detectFormat(value: unknown): DetectedFormat {
  if (!isRecord(value)) return null;
  if (Array.isArray((value.log as Record<string, unknown> | undefined)?.entries)) {
    return "har";
  }
  if (typeof value.openapi === "string" && value.openapi.startsWith("3.")) {
    return "openapi";
  }
  if (value.swagger === "2.0") return "swagger";
  if (
    isRecord(value.info) &&
    (value.info.schema === undefined ||
      String(value.info.schema).toLowerCase().includes("postman")) &&
    Array.isArray(value.item)
  ) {
    return "postman";
  }
  // Tolerate exports that omit `info`.
  if (Array.isArray(value.item) && ("variable" in value || "auth" in value)) {
    return "postman";
  }
  return null;
}
