import { useEffect, useRef, useState } from "react";
import { Button, Group, Text } from "@mantine/core";
import { IconChevronLeft, IconChevronRight } from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { monaco } from "../editor/setup";
import { languageIdForPath } from "../editor/fileLanguage";
import {
  analyzeMerge,
  buildConflictResult,
  hasMarkerNoise,
  scanConflictBlocks,
  type ConflictBlock,
  type MergeAnalysis,
} from "../editor/merge";

export interface MergePanelProps {
  path: string;
  base: string;
  ours: string;
  theirs: string;
  busy: boolean;
  onApply: (merged: string) => void;
  onCancel: () => void;
}

interface Editors {
  mine: monaco.editor.IStandaloneCodeEditor;
  result: monaco.editor.IStandaloneCodeEditor;
  disk: monaco.editor.IStandaloneCodeEditor;
}

const EDITOR_OPTIONS: monaco.editor.IStandaloneEditorConstructionOptions = {
  theme: "httpc-dark",
  automaticLayout: true,
  minimap: { enabled: false },
  scrollBeyondLastLine: false,
  wordWrap: "off",
  fontSize: 12,
  lineNumbersMinChars: 3,
  renderWhitespace: "none",
  smoothScrolling: true,
  padding: { top: 8, bottom: 8 },
};

/**
 * IDEA-style three-pane merge editor: mine | result | disk.
 *
 * The result buffer starts as a diff3 merge with explicit marker blocks
 * for conflicts. Resolving a block rewrites it in place; the apply
 * button stays disabled while a complete marker block remains (or the
 * user left malformed marker fragments behind).
 */
export function MergePanel({
  path,
  base,
  ours,
  theirs,
  busy,
  onApply,
  onCancel,
}: MergePanelProps) {
  const { t } = useTranslation();
  const mineHost = useRef<HTMLDivElement | null>(null);
  const resultHost = useRef<HTMLDivElement | null>(null);
  const diskHost = useRef<HTMLDivElement | null>(null);
  const editors = useRef<Editors | null>(null);
  const analysis = useRef<MergeAnalysis | null>(null);
  const blocks = useRef<ConflictBlock[]>([]);
  const activeIndexRef = useRef(0);
  const mineDecorations =
    useRef<monaco.editor.IEditorDecorationsCollection | null>(null);
  const diskDecorations =
    useRef<monaco.editor.IEditorDecorationsCollection | null>(null);
  const refreshRef = useRef<() => void>(() => undefined);
  const revealRef = useRef<(index: number) => void>(() => undefined);

  const [activeIndex, setActiveIndex] = useState(0);
  const [unresolved, setUnresolved] = useState(0);
  const [markerNoise, setMarkerNoise] = useState(false);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    activeIndexRef.current = activeIndex;
  }, [activeIndex]);

  useEffect(() => {
    const mineEl = mineHost.current;
    const resultEl = resultHost.current;
    const diskEl = diskHost.current;
    if (!mineEl || !resultEl || !diskEl) return;

    const language = languageIdForPath(path);
    const session = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
    const uri = (pane: string) =>
      monaco.Uri.parse(`inmemory://httpc-merge/${session}/${pane}`);
    const mineModel = monaco.editor.createModel(ours, language, uri("mine"));
    const diskModel = monaco.editor.createModel(theirs, language, uri("disk"));
    const merged = analyzeMerge(base, ours, theirs);
    analysis.current = merged;
    const resultModel = monaco.editor.createModel(
      buildConflictResult(merged),
      language,
      uri("result"),
    );

    const mine = monaco.editor.create(mineEl, {
      ...EDITOR_OPTIONS,
      model: mineModel,
      readOnly: true,
    });
    const result = monaco.editor.create(resultEl, {
      ...EDITOR_OPTIONS,
      model: resultModel,
    });
    const disk = monaco.editor.create(diskEl, {
      ...EDITOR_OPTIONS,
      model: diskModel,
      readOnly: true,
    });
    editors.current = { mine, result, disk };
    mineDecorations.current = mine.createDecorationsCollection();
    diskDecorations.current = disk.createDecorationsCollection();

    let syncing = false;
    const sync = (
      source: monaco.editor.IStandaloneCodeEditor,
      targets: monaco.editor.IStandaloneCodeEditor[],
    ) => {
      if (syncing) return;
      syncing = true;
      const viewport = source.getLayoutInfo().height;
      const sourceMax = Math.max(0, source.getScrollHeight() - viewport);
      const ratio = sourceMax > 0 ? source.getScrollTop() / sourceMax : 0;
      for (const target of targets) {
        const max = Math.max(
          0,
          target.getScrollHeight() - target.getLayoutInfo().height,
        );
        target.setScrollTop(Math.round(ratio * max));
      }
      requestAnimationFrame(() => {
        syncing = false;
      });
    };
    const subscriptions = [
      mine.onDidScrollChange(() => sync(mine, [result, disk])),
      result.onDidScrollChange(() => sync(result, [mine, disk])),
      disk.onDidScrollChange(() => sync(disk, [mine, result])),
    ];

    function applyDecorations(): void {
      const current = analysis.current;
      if (!current) return;
      const active = blocks.current[activeIndexRef.current]?.id ?? null;
      const mineDelta: monaco.editor.IModelDeltaDecoration[] = [];
      const diskDelta: monaco.editor.IModelDeltaDecoration[] = [];
      current.conflicts.forEach((conflict, index) => {
        const className =
          index + 1 === active
            ? "merge-conflict-line merge-conflict-current"
            : "merge-conflict-line";
        mineDelta.push({
          range: new monaco.Range(
            conflict.aIndex + 1,
            1,
            conflict.aIndex + 1 + Math.max(1, conflict.a.length),
            1,
          ),
          options: { isWholeLine: true, className },
        });
        diskDelta.push({
          range: new monaco.Range(
            conflict.bIndex + 1,
            1,
            conflict.bIndex + 1 + Math.max(1, conflict.b.length),
            1,
          ),
          options: { isWholeLine: true, className },
        });
      });
      mineDecorations.current?.set(mineDelta);
      diskDecorations.current?.set(diskDelta);
    }

    function refresh(): void {
      const text = resultModel.getValue();
      blocks.current = scanConflictBlocks(text);
      setUnresolved(blocks.current.length);
      setMarkerNoise(hasMarkerNoise(text));
      setActiveIndex((index) =>
        blocks.current.length === 0
          ? 0
          : Math.min(index, blocks.current.length - 1),
      );
      applyDecorations();
    }

    function reveal(index: number): void {
      const block = blocks.current[index];
      if (!block) return;
      const conflict = analysis.current?.conflicts[block.id - 1];
      result.revealLineInCenter(block.startLine + 1);
      if (conflict) {
        mine.revealLineInCenter(conflict.aIndex + 1);
        disk.revealLineInCenter(conflict.bIndex + 1);
      }
      result.setPosition({ lineNumber: block.startLine + 1, column: 1 });
    }
    revealRef.current = reveal;
    refreshRef.current = refresh;

    const contentSubscription = resultModel.onDidChangeContent(() => {
      refreshRef.current();
    });

    refresh();
    reveal(0);
    setReady(true);

    return () => {
      contentSubscription.dispose();
      for (const subscription of subscriptions) subscription.dispose();
      mine.dispose();
      result.dispose();
      disk.dispose();
      mineModel.dispose();
      resultModel.dispose();
      diskModel.dispose();
      editors.current = null;
      analysis.current = null;
      mineDecorations.current = null;
      diskDecorations.current = null;
      setReady(false);
    };
    // Recreate only when the conflict snapshot changes; the dialog resets
    // itself on every disk revision change.
  }, [path, base, ours, theirs]);

  useEffect(() => {
    if (!ready) return;
    refreshRef.current();
  }, [activeIndex, ready]);

  const currentBlock = blocks.current[activeIndex];
  const conflictCount = analysis.current?.conflicts.length ?? 0;
  const canApply =
    ready && !busy && unresolved === 0 && !markerNoise;

  const move = (delta: number) => {
    if (blocks.current.length === 0) return;
    const next =
      (activeIndex + delta + blocks.current.length) % blocks.current.length;
    setActiveIndex(next);
    revealRef.current(next);
  };

  /** Replace a full block line range, including the end marker's EOL. */
  const replaceBlock = (
    editor: monaco.editor.IStandaloneCodeEditor,
    block: ConflictBlock,
    text: string,
  ) => {
    const model = editor.getModel();
    if (!model) return;
    const startLine = block.startLine + 1;
    const endLine = block.endLine + 1;
    const lastLine = model.getLineCount();
    const end =
      endLine < lastLine
        ? new monaco.Position(endLine + 1, 1)
        : new monaco.Position(endLine, model.getLineMaxColumn(endLine));
    editor.executeEdits("merge-resolve", [
      {
        range: new monaco.Range(
          startLine,
          1,
          end.lineNumber,
          end.column,
        ),
        text,
        forceMoveMarkers: true,
      },
    ]);
    editor.pushUndoStop();
  };

  const take = (side: "mine" | "disk") => {
    const editor = editors.current?.result;
    const block = blocks.current[activeIndex];
    const conflict = analysis.current?.conflicts[(block?.id ?? 0) - 1];
    if (!editor || !block || !conflict) return;
    // Use the original diff3 side (not the scanned block, which has a
    // synthetic EOL before the end marker at EOF).
    replaceBlock(
      editor,
      block,
      (side === "mine" ? conflict.a : conflict.b).join(""),
    );
    requestAnimationFrame(() => revealRef.current(activeIndexRef.current));
  };

  const takeAll = (side: "mine" | "disk") => {
    const editor = editors.current?.result;
    const model = editor?.getModel();
    const current = analysis.current;
    if (!editor || !model || !current) return;
    const lines: string[] = [];
    for (const region of current.regions) {
      if (region.conflict) {
        lines.push(...(side === "mine" ? region.conflict.a : region.conflict.b));
      } else {
        lines.push(...(region.ok ?? []));
      }
    }
    editor.executeEdits("merge-resolve-all", [
      {
        range: model.getFullModelRange(),
        text: lines.join(""),
        forceMoveMarkers: true,
      },
    ]);
    editor.pushUndoStop();
  };

  const resultText = () => editors.current?.result.getModel()?.getValue() ?? "";

  return (
    <div className="merge-panel">
      <div className="merge-header">
        <Text fw={600} className="merge-file">
          {t("merge.title")}
        </Text>
        <Text size="xs" c="dimmed">
          {t("merge.conflictCount", {
            current: currentBlock ? activeIndex + 1 : 0,
            total: conflictCount,
          })}
        </Text>
        <Group gap={4} ml="auto">
          <Button
            size="compact-xs"
            variant="default"
            leftSection={<IconChevronLeft size={13} />}
            onClick={() => move(-1)}
            disabled={unresolved === 0}
            data-testid="merge-prev"
          >
            {t("merge.prev")}
          </Button>
          <Button
            size="compact-xs"
            variant="default"
            rightSection={<IconChevronRight size={13} />}
            onClick={() => move(1)}
            disabled={unresolved === 0}
            data-testid="merge-next"
          >
            {t("merge.next")}
          </Button>
          <Button
            size="compact-xs"
            variant="light"
            onClick={() => take("mine")}
            disabled={!currentBlock || busy}
            data-testid="merge-take-mine"
          >
            {t("merge.takeMine")}
          </Button>
          <Button
            size="compact-xs"
            variant="light"
            color="orange"
            onClick={() => take("disk")}
            disabled={!currentBlock || busy}
            data-testid="merge-take-disk"
          >
            {t("merge.takeDisk")}
          </Button>
          <Button
            size="compact-xs"
            variant="subtle"
            onClick={() => takeAll("mine")}
            disabled={unresolved === 0 || busy}
            data-testid="merge-all-mine"
          >
            {t("merge.takeAllMine")}
          </Button>
          <Button
            size="compact-xs"
            variant="subtle"
            color="orange"
            onClick={() => takeAll("disk")}
            disabled={unresolved === 0 || busy}
            data-testid="merge-all-disk"
          >
            {t("merge.takeAllDisk")}
          </Button>
        </Group>
      </div>
      {(unresolved > 0 || markerNoise) && (
        <Text size="xs" c="dimmed" className="merge-hint">
          {markerNoise ? t("merge.markerNoise") : t("merge.unresolved")}
        </Text>
      )}
      <div className="merge-grid">
        <section className="merge-pane">
          <div className="merge-pane-label">{t("merge.mine")}</div>
          <div ref={mineHost} className="merge-editor" />
        </section>
        <section className="merge-pane merge-pane-result">
          <div className="merge-pane-label">{t("merge.result")}</div>
          <div ref={resultHost} className="merge-editor" />
        </section>
        <section className="merge-pane">
          <div className="merge-pane-label">{t("merge.disk")}</div>
          <div ref={diskHost} className="merge-editor" />
        </section>
      </div>
      <Group justify="flex-end" gap="xs" className="merge-actions">
        <Button
          size="xs"
          variant="default"
          onClick={onCancel}
          disabled={busy}
          data-testid="merge-cancel"
        >
          {t("merge.cancel")}
        </Button>
        <Button
          size="xs"
          onClick={() => onApply(resultText())}
          disabled={!canApply}
          loading={busy}
          data-testid="merge-apply"
        >
          {t("merge.apply")}
        </Button>
      </Group>
    </div>
  );
}
