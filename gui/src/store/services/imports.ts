import { api } from "../../api";
import i18n from "../../i18n";
import { mergeImportEnvironment } from "../../import/envFile";
import { joinPath } from "./newFile";

export interface ImportWriterDeps {
  isDirty: (path: string) => boolean;
  rescan: (options?: { silent?: boolean }) => Promise<void>;
  refreshEnvironments: () => Promise<void>;
}

/** Merge imported variables into `dir/http-client.env.json`. */
export async function writeImportEnvironment(
  { isDirty, rescan, refreshEnvironments }: ImportWriterDeps,
  dir: string,
  envName: string,
  variables: Record<string, string>,
): Promise<string | null> {
  const envPath = joinPath(dir, "http-client.env.json");
  if (isDirty(envPath)) return i18n.t("import.envFileDirty");

  let existing: string | null;
  try {
    existing = await api.readFile(envPath);
  } catch (error) {
    return String(error);
  }
  const merged = mergeImportEnvironment(existing, envName.trim() || "imported", variables);
  if (!merged.ok) {
    const key = {
      invalidJson: "import.errors.invalidJson",
      invalidDocument: "import.errors.invalidDocument",
      invalidEnvironment: "import.errors.invalidEnvironment",
    } as const;
    return i18n.t(key[merged.reason]);
  }
  try {
    if (existing === null) {
      await api.createFile(envPath, merged.text);
      await rescan({ silent: true });
    } else {
      const outcome = await api.saveFile(envPath, merged.text, existing);
      if (outcome.status === "conflict") {
        return i18n.t("import.envFileDirty");
      }
    }
  } catch (error) {
    return String(error);
  }
  await refreshEnvironments();
  return null;
}
