import { useEffect, useRef, useState } from "react";
import Editor from "@monaco-editor/react";
import {
  Button,
  Checkbox,
  Group,
  Loader,
  Modal,
  Radio,
  SegmentedControl,
  Stack,
  Text,
  Textarea,
  TextInput,
} from "@mantine/core";
import { IconFolderOpen } from "@tabler/icons-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { isTauri } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";
import {
  appendHttpText,
  detectEol,
  ERROR_KEYS,
  parseImport,
  renderImportedHttp,
  sanitizeFileStem,
  WARNING_KEYS,
  type AppendPosition,
  type ImportParseResult,
  type ImportSource,
} from "../import";
import { notify } from "../notifications";
import { parentDir } from "../path";
import { activeTab, useStore } from "../store";
import { api } from "../api";

const SOURCES = [
  { value: "curl", labelKey: "import.sources.curl" },
  { value: "postman", labelKey: "import.sources.postman" },
  { value: "openapi", labelKey: "import.sources.openapi" },
  { value: "har", labelKey: "import.sources.har" },
] as const;

const FILE_FILTER_KEYS = {
  postman: "import.file.filters.postman",
  openapi: "import.file.filters.openapi",
  har: "import.file.filters.har",
} as const;

function extensionsFor(source: ImportSource): string[] {
  if (source === "openapi") return ["json", "yaml", "yml"];
  if (source === "har") return ["har", "json"];
  return ["json"];
}

function isFileSource(source: ImportSource): source is Exclude<ImportSource, "curl"> {
  return source !== "curl";
}

function fileNameOf(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/**
 * Import dialog: pick a format, paste cURL or choose a file, edit the
 * generated `.http` preview, then create a new file or append to the
 * active one. Parsing lives in `src/import/`; this component only owns UI,
 * target selection and writing.
 */
export function ImportDialog({
  opened,
  onClose,
}: {
  opened: boolean;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const tab = useStore(activeTab);
  const settings = useStore((s) => s.settings);
  const createHttpFileWithContent = useStore(
    (s) => s.createHttpFileWithContent,
  );
  const writeImportEnvironment = useStore((s) => s.writeImportEnvironment);
  const setContent = useStore((s) => s.setContent);
  const save = useStore((s) => s.save);
  const setActiveEnv = useStore((s) => s.setActiveEnv);

  const [source, setSource] = useState<ImportSource>("curl");
  const [curlText, setCurlText] = useState("");
  const [pickedFile, setPickedFile] = useState<string | null>(null);
  const [parsed, setParsed] = useState<ImportParseResult | null>(null);
  const [preview, setPreview] = useState("");
  const [parsing, setParsing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [targetMode, setTargetMode] = useState<"new" | "append">("new");
  const [targetDir, setTargetDir] = useState("");
  const [targetName, setTargetName] = useState("");
  const [writeEnv, setWriteEnv] = useState(false);
  const [envName, setEnvName] = useState("");
  const parseSeq = useRef(0);

  const position: AppendPosition =
    settings?.import_append_position ?? "tail";
  const positionLabel =
    position === "head"
      ? t("import.target.positionHead")
      : t("import.target.positionTail");

  const resetResult = () => {
    parseSeq.current += 1;
    setParsed(null);
    setPreview("");
    setParsing(false);
    setActionError(null);
    setWriteEnv(false);
  };

  // Reset the whole dialog every time it opens.
  useEffect(() => {
    if (!opened) return;
    setSource("curl");
    setCurlText("");
    setPickedFile(null);
    setParsed(null);
    setPreview("");
    setParsing(false);
    setBusy(false);
    setActionError(null);
    setTargetMode("new");
    setTargetDir(tab ? parentDir(tab.path) : "");
    setTargetName("");
    setWriteEnv(false);
    setEnvName("");
    parseSeq.current += 1;
    // Deliberately keyed by `opened`: the dialog snapshots the target tab.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [opened]);

  const runParse = async (
    text: string,
    file: string | null,
    src: ImportSource,
  ) => {
    const seq = ++parseSeq.current;
    setParsing(true);
    setActionError(null);
    let outcome: ImportParseResult;
    try {
      outcome = await parseImport(src, text, file ?? undefined);
    } catch (error) {
      if (seq !== parseSeq.current) return;
      setParsing(false);
      setParsed(null);
      setPreview("");
      setActionError(String(error));
      return;
    }
    if (seq !== parseSeq.current) return;
    setParsing(false);
    if (!outcome.ok) {
      setParsed(outcome);
      setPreview("");
      return;
    }
    const rendered = renderImportedHttp(outcome.result.requests);
    if (rendered.text.trim() === "") {
      setParsed({ ok: false, error: { code: "noRequests" } });
      setPreview("");
      return;
    }
    setParsed({
      ok: true,
      result: {
        ...outcome.result,
        warnings: [...outcome.result.warnings, ...rendered.warnings],
      },
    });
    setPreview(rendered.text);
    setTargetName(sanitizeFileStem(outcome.result.title));
    setEnvName(outcome.result.title.trim() || "imported");
    setWriteEnv(false);
    setTargetMode(outcome.result.requests.length === 1 ? "append" : "new");
  };

  // cURL is paste-driven; debounce while typing.
  useEffect(() => {
    if (!opened || source !== "curl") return;
    if (curlText.trim() === "") {
      resetResult();
      return;
    }
    const timer = setTimeout(() => {
      void runParse(curlText, null, "curl");
    }, 350);
    return () => clearTimeout(timer);
    // runParse is intentionally not a dependency (it reads current state).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [curlText, source, opened]);

  const changeSource = (value: string) => {
    const next = value as ImportSource;
    if (next === source) return;
    setSource(next);
    setCurlText("");
    setPickedFile(null);
    resetResult();
  };

  const pickFile = async () => {
    if (!isTauri() || !isFileSource(source)) return;
    let selected: string | string[] | null;
    try {
      selected = await openDialog({
        multiple: false,
        filters: [
          {
            name: t(FILE_FILTER_KEYS[source]),
            extensions: extensionsFor(source),
          },
          { name: t("import.file.filters.all"), extensions: ["*"] },
        ],
      });
    } catch (error) {
      setActionError(String(error));
      return;
    }
    if (typeof selected !== "string") return;
    setPickedFile(selected);
    resetResult();
    try {
      const openedFile = await api.openFile(selected);
      await runParse(openedFile.content, selected, source);
    } catch (error) {
      setActionError(String(error));
    }
  };

  const chooseDir = async () => {
    if (!isTauri()) return;
    let selected: string | string[] | null;
    try {
      selected = await openDialog({
        directory: true,
        multiple: false,
        title: t("import.target.chooseDir"),
      });
    } catch (error) {
      setActionError(String(error));
      return;
    }
    if (typeof selected === "string") setTargetDir(selected);
  };

  const chooseResult = parsed?.ok ? parsed.result : null;
  const requestCount = chooseResult?.requests.length ?? 0;
  const single = requestCount === 1;
  const needsNewFile = !single && targetMode === "new";
  const canImport =
    chooseResult !== null &&
    preview.trim() !== "" &&
    !parsing &&
    !busy &&
    tab?.kind === "http" &&
    (!needsNewFile || targetName.trim() !== "");

  const importNow = async () => {
    if (!chooseResult || !tab || tab.kind !== "http") return;
    if (preview.trim() === "") {
      setActionError(t("import.previewRequired"));
      return;
    }
    if (needsNewFile && targetName.trim() === "") {
      setActionError(t("import.nameRequired"));
      return;
    }
    const content = `${preview.trimEnd()}\n`;
    const values = chooseResult.variables.filter(
      (variable) => variable.value !== "",
    );
    const envVars = Object.fromEntries(
      values.map((variable) => [variable.name, variable.value]),
    );
    const envDir =
      single || targetMode === "append" ? parentDir(tab.path) : targetDir;
    const name = envName.trim() || "imported";
    setBusy(true);
    setActionError(null);

    if (single || targetMode === "append") {
      const next = appendHttpText(
        tab.content,
        content,
        position,
        detectEol(tab.content),
      );
      setContent(next);
      await save();
    } else {
      const failure = await createHttpFileWithContent(
        targetDir,
        targetName,
        content,
      );
      if (failure) {
        setBusy(false);
        setActionError(failure);
        return;
      }
    }

    // Environment writing is opt-in and never aborts the request import.
    let envError: string | null = null;
    if (writeEnv && values.length > 0) {
      envError = await writeImportEnvironment(envDir, name, envVars);
    }
    if (
      !single &&
      targetMode === "new" &&
      writeEnv &&
      values.length > 0 &&
      envError === null
    ) {
      const current = activeTab(useStore.getState());
      if (current?.environments.includes(name)) setActiveEnv(name);
    }

    setBusy(false);
    notify({
      level: envError ? "warning" : "success",
      title: t("import.success", { count: requestCount }),
      detail: envError
        ? t("import.envWarning", { error: envError })
        : undefined,
      source: t("source.import"),
    });
    onClose();
  };

  const warnings = chooseResult?.warnings ?? [];
  const refs = chooseResult?.variableRefs ?? [];
  const values = chooseResult?.variables.filter(
    (variable) => variable.value !== "",
  ) ?? [];
  const hasSecrets = values.some((variable) => variable.secret);
  const shownRefs =
    refs.length > 12
      ? `${refs.slice(0, 12).join(", ")} +${refs.length - 12}`
      : refs.join(", ");
  const parseError = parsed && !parsed.ok ? parsed.error : null;

  return (
    <Modal
      opened={opened}
      onClose={() => {
        if (!busy) onClose();
      }}
      title={t("import.title")}
      size="820px"
      centered
      trapFocus
      closeOnClickOutside={!busy}
      closeOnEscape={!busy}
    >
      <div className="import-body">
        <Text size="xs" c="dimmed">
          {t("import.description")}
        </Text>

        <SegmentedControl
          fullWidth
          className="st-segment"
          classNames={{ label: "st-segment-item" }}
          value={source}
          onChange={changeSource}
          data={SOURCES.map((entry) => ({
            value: entry.value,
            label: t(entry.labelKey),
          }))}
        />

        {(source === "postman" || source === "openapi") && (
          <Text size="xs" c="dimmed" className="import-source-hint">
            {t("import.apifoxHint")}
          </Text>
        )}

        {source === "curl" ? (
          <Textarea
            label={t("import.curl.label")}
            placeholder={t("import.curl.placeholder")}
            value={curlText}
            onChange={(event) => setCurlText(event.currentTarget.value)}
            autosize
            minRows={4}
            maxRows={8}
            classNames={{ input: "import-curl-input" }}
            data-autofocus
          />
        ) : (
          <Group gap="xs" wrap="nowrap" align="center">
            <Button variant="default" onClick={() => void pickFile()}>
              {t("import.file.choose")}
            </Button>
            <Text size="xs" c="dimmed" className="import-file" title={pickedFile ?? ""}>
              {pickedFile
                ? t("import.file.chosen", { file: fileNameOf(pickedFile) })
                : ""}
            </Text>
          </Group>
        )}

        {parsing && (
          <Group gap="xs">
            <Loader size="xs" />
            <Text size="xs" c="dimmed">
              {t("import.curl.parsing")}
            </Text>
          </Group>
        )}

        {parseError && (
          <div className="import-error">
            <Text size="sm" c="red">
              {t(ERROR_KEYS[parseError.code], {
                detail: parseError.detail ?? "",
              })}
            </Text>
            {parseError.detail &&
              parseError.code !== "sourceMismatch" && (
                <Text size="xs" c="dimmed" className="import-warning-detail">
                  {parseError.detail}
                </Text>
              )}
          </div>
        )}

        {actionError && (
          <div className="import-error">
            <Text size="sm" c="red">
              {actionError}
            </Text>
          </div>
        )}

        {chooseResult && (
          <>
            <div>
              <Text size="xs" c="dimmed">
                {t("import.preview.label")}
              </Text>
              <div className="import-preview">
                {preview.trim() !== "" ? (
                  <Editor
                    height={280}
                    language="http"
                    theme="httpc-dark"
                    path="inmemory://import-preview.http"
                    value={preview}
                    onChange={(value) => setPreview(value ?? "")}
                    options={{
                      minimap: { enabled: false },
                      lineNumbers: "on",
                      wordWrap: "off",
                      automaticLayout: true,
                      scrollBeyondLastLine: false,
                      fontSize: 12,
                      lineHeight: 19,
                      padding: { top: 8, bottom: 8 },
                      scrollbar: {
                        verticalScrollbarSize: 9,
                        horizontalScrollbarSize: 9,
                      },
                    }}
                  />
                ) : (
                  <div className="import-preview-empty">
                    {t("import.preview.empty")}
                  </div>
                )}
              </div>
            </div>

            {warnings.length > 0 && (
              <div>
                <Text size="sm" fw={600}>
                  {t("import.warningsTitle")} ({warnings.length})
                </Text>
                <ul className="import-warnings">
                  {warnings.map((warning, index) => {
                    const primary =
                      warning.code === "curlWarning" && warning.detail
                        ? warning.detail
                        : t(WARNING_KEYS[warning.code], warning.params ?? {});
                    const secondary =
                      warning.code === "curlWarning" ? null : warning.detail;
                    return (
                      <li key={`${warning.code}-${index}`}>
                        <Text size="xs">{primary}</Text>
                        {secondary && (
                          <Text
                            size="xs"
                            c="dimmed"
                            className="import-warning-detail"
                          >
                            {secondary}
                          </Text>
                        )}
                      </li>
                    );
                  })}
                </ul>
              </div>
            )}

            <div className="import-variables">
              <Text size="sm" fw={600}>
                {t("import.variables.title")}
              </Text>
              {refs.length > 0 ? (
                <>
                  <Text size="xs" c="dimmed" className="import-refs">
                    {t("import.variables.refs", { names: shownRefs })}
                  </Text>
                  {values.length === 0 && (
                    <Text size="xs" c="dimmed">
                      {t("import.variables.keepHint")}
                    </Text>
                  )}
                </>
              ) : (
                <Text size="xs" c="dimmed">
                  {t("import.variables.none")}
                </Text>
              )}
              {values.length > 0 && (
                <>
                  <Text size="xs" c="dimmed">
                    {t("import.variables.values", { count: values.length })}
                  </Text>
                  <Checkbox
                    label={t("import.variables.write")}
                    checked={writeEnv}
                    onChange={(event) =>
                      setWriteEnv(event.currentTarget.checked)
                    }
                  />
                  {writeEnv && (
                    <Stack gap={4} className="import-env-fields">
                      <TextInput
                        size="xs"
                        label={t("import.variables.envName")}
                        value={envName}
                        onChange={(event) =>
                          setEnvName(event.currentTarget.value)
                        }
                      />
                      {hasSecrets && (
                        <Text size="xs" c="dimmed">
                          {t("import.variables.secretHint")}
                        </Text>
                      )}
                    </Stack>
                  )}
                </>
              )}
            </div>

            <div className="import-target">
              <Text size="sm" fw={600}>
                {t("import.target.title")}
              </Text>
              <Text size="xs" c="dimmed">
                {t("import.target.count", { count: requestCount })}
              </Text>
              {single ? (
                <Text size="sm">
                  {t("import.target.appendSingle", {
                    file: tab?.fileName ?? "",
                    position: positionLabel,
                  })}
                </Text>
              ) : (
                <Radio.Group
                  value={targetMode}
                  onChange={(value) =>
                    setTargetMode(value as "new" | "append")
                  }
                >
                  <Group gap="lg">
                    <Radio
                      value="new"
                      label={t("import.target.newFile")}
                    />
                    <Radio
                      value="append"
                      label={t("import.target.append")}
                    />
                  </Group>
                </Radio.Group>
              )}

              {needsNewFile && (
                <Stack gap={6}>
                  <Group gap="xs" wrap="nowrap">
                    <div className="import-dir-block">
                      <Text size="xs" c="dimmed">
                        {t("import.target.dir")}
                      </Text>
                      <Text
                        size="xs"
                        className="import-dir"
                        title={targetDir}
                      >
                        {targetDir || "—"}
                      </Text>
                    </div>
                    <Button
                      variant="default"
                      leftSection={<IconFolderOpen size={14} />}
                      onClick={() => void chooseDir()}
                    >
                      {t("import.target.chooseDir")}
                    </Button>
                  </Group>
                  <TextInput
                    size="xs"
                    label={t("import.target.fileName")}
                    value={targetName}
                    onChange={(event) =>
                      setTargetName(event.currentTarget.value)
                    }
                  />
                </Stack>
              )}

              {!single && targetMode === "append" && (
                <Text size="xs" c="dimmed">
                  {t("import.target.appendHint")}
                </Text>
              )}
            </div>
          </>
        )}

        <Group justify="flex-end" gap="xs" className="import-actions">
          <Button
            variant="default"
            onClick={onClose}
            disabled={busy}
          >
            {t("import.actions.cancel")}
          </Button>
          <Button
            className="btn-run"
            onClick={() => void importNow()}
            loading={busy}
            disabled={!canImport}
          >
            {busy
              ? t("import.actions.importing")
              : t("import.actions.run")}
          </Button>
        </Group>
      </div>
    </Modal>
  );
}
