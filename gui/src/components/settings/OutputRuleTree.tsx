import { Fragment, useEffect, useMemo, useState, type ReactNode } from "react";
import { ActionIcon, Button, Group, Text, TextInput } from "@mantine/core";
import { isTauri } from "@tauri-apps/api/core";
import {
  IconArrowBackUp,
  IconChevronDown,
  IconChevronRight,
  IconFolder,
  IconFolderOpen,
} from "@tabler/icons-react";
import { useTranslation } from "react-i18next";
import { api } from "../../api";
import { Hint } from "../Hint";
import {
  analyzeOutputRules,
  effectiveOutputPath,
  indexWorkspaceDirs,
  updateNodeOverride,
} from "../../outputRules";
import { normalizePath } from "../../path";
import { useStore } from "../../store";
import type { OutputRule, WorkspaceNode } from "../../types";
import { stField } from "./primitives";

/**
 * Directory-scoped response-output editor: a tree of every workspace
 * folder with a path field per folder. An empty field inherits the
 * nearest ancestor's path (or the default), so editing a parent updates
 * all inheriting descendants; a non-empty field is the folder's own
 * override. Folder rows are keyed by absolute paths in `settings.toml`;
 * rules for folders outside the mounted trees are preserved untouched.
 */
export function OutputRuleTree({
  rules,
  defaultDir,
  onChange,
}: {
  rules: OutputRule[];
  defaultDir: string;
  onChange: (rules: OutputRule[]) => void;
}) {
  const { t } = useTranslation();
  const roots = useStore((state) => state.workspaceRoots);
  const rootsKey = roots.join("\u0000");
  const [dirs, setDirs] = useState<WorkspaceNode[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [reloadSeq, setReloadSeq] = useState(0);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());

  // The folder tree is fetched on open and whenever the mounted roots
  // change; it intentionally lists empty folders too (a path can be
  // configured before the first .http lands there).
  useEffect(() => {
    const currentRoots = useStore.getState().workspaceRoots;
    if (!isTauri() || currentRoots.length === 0) {
      setDirs([]);
      setLoading(false);
      setLoadError(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setLoadError(null);
    api
      .listWorkspaceDirs(currentRoots)
      .then((next) => {
        if (!cancelled) setDirs(next);
      })
      .catch((error) => {
        if (!cancelled) {
          setDirs([]);
          setLoadError(String(error));
        }
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [rootsKey, reloadSeq]);

  const index = useMemo(() => indexWorkspaceDirs(dirs ?? []), [dirs]);
  const analysis = useMemo(() => analyzeOutputRules(rules, roots, index), [rules, roots, index]);

  // Start with the roots expanded so their first-level folders are
  // visible; deeper levels open on demand.
  useEffect(() => {
    if (!dirs) return;
    setExpanded(new Set(dirs.map((node) => normalizePath(node.path))));
  }, [dirs]);

  const toggle = (key: string) => {
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const browse = (nodePath: string) => {
    void api
      .pickDirectory()
      .then((selected) => {
        if (selected) {
          onChange(updateNodeOverride(rules, roots, index, nodePath, selected));
        }
      })
      .catch(() => {
        // Dialog unavailable (browser/mock) — typing still works.
      });
  };

  const renderNode = (node: WorkspaceNode, depth: number): ReactNode => {
    const nodeKey = normalizePath(node.path);
    const hasChildren = (node.children?.length ?? 0) > 0;
    const isExpanded = expanded.has(nodeKey);
    const explicit = analysis.explicit.get(nodeKey);
    const isOverride = explicit !== undefined;
    const inherited = effectiveOutputPath(analysis, index, defaultDir, nodeKey);
    const inheritedText = inherited === "" ? t("settings.workspace.rules.besideFile") : inherited;

    return (
      <Fragment key={`${node.path}\u0000${depth}`}>
        <div
          className="out-rule-row"
          data-override={isOverride || undefined}
          style={{ paddingLeft: depth * 14 }}
        >
          {hasChildren ? (
            <Hint
              label={
                isExpanded
                  ? t("settings.workspace.rules.collapse")
                  : t("settings.workspace.rules.expand")
              }
            >
              <button
                type="button"
                className="out-rule-chevron"
                aria-label={
                  isExpanded
                    ? t("settings.workspace.rules.collapse")
                    : t("settings.workspace.rules.expand")
                }
                onClick={() => toggle(nodeKey)}
              >
                {isExpanded ? <IconChevronDown size={14} /> : <IconChevronRight size={14} />}
              </button>
            </Hint>
          ) : (
            <span className="out-rule-chevron" />
          )}
          <IconFolder size={14} className="out-rule-folder" />
          <span className="out-rule-name" title={node.path}>
            {node.name}
          </span>
          <TextInput
            aria-label={t("settings.workspace.rules.pathColumn")}
            placeholder={inheritedText}
            title={
              isOverride
                ? t("settings.workspace.rules.overrideTitle", {
                    path: explicit ?? "",
                  })
                : t("settings.workspace.rules.inheritedTitle", {
                    path: inheritedText,
                  })
            }
            value={explicit ?? ""}
            {...stField}
            style={{ flex: 1, minWidth: 0 }}
            onChange={(event) =>
              onChange(
                updateNodeOverride(rules, roots, index, node.path, event.currentTarget.value),
              )
            }
          />
          <Hint label={t("settings.workspace.output.browse")}>
            <ActionIcon
              size={26}
              variant="subtle"
              color="gray"
              aria-label={t("settings.workspace.output.browse")}
              onClick={() => browse(node.path)}
            >
              <IconFolderOpen size={15} />
            </ActionIcon>
          </Hint>
          <Hint label={t("settings.workspace.rules.reset")}>
            <ActionIcon
              size={26}
              variant="subtle"
              color="gray"
              disabled={!isOverride}
              aria-label={t("settings.workspace.rules.reset")}
              onClick={() => onChange(updateNodeOverride(rules, roots, index, node.path, ""))}
            >
              <IconArrowBackUp size={15} />
            </ActionIcon>
          </Hint>
        </div>
        {hasChildren && isExpanded
          ? node.children!.map((child) => renderNode(child, depth + 1))
          : null}
      </Fragment>
    );
  };

  const showTree = !loading && !loadError && (dirs?.length ?? 0) > 0;

  return (
    <>
      <Group justify="flex-end" gap="xs">
        <Hint label={t("settings.workspace.rules.expandAll")}>
          <Button
            size="xs"
            variant="subtle"
            disabled={!showTree}
            onClick={() => setExpanded(new Set(index.keys()))}
          >
            {t("settings.workspace.rules.expandAll")}
          </Button>
        </Hint>
        <Hint label={t("settings.workspace.rules.collapseAll")}>
          <Button
            size="xs"
            variant="subtle"
            disabled={!showTree}
            onClick={() => setExpanded(new Set())}
          >
            {t("settings.workspace.rules.collapseAll")}
          </Button>
        </Hint>
      </Group>

      {loading ? (
        <Text size="xs" c="dimmed">
          {t("settings.workspace.rules.loading")}
        </Text>
      ) : null}
      {!loading && loadError ? (
        <Group gap="xs">
          <Text size="xs" c="red" style={{ flex: 1 }}>
            {t("settings.workspace.rules.loadFailed", { error: loadError })}
          </Text>
          <Button size="xs" variant="subtle" onClick={() => setReloadSeq((value) => value + 1)}>
            {t("settings.workspace.rules.retry")}
          </Button>
        </Group>
      ) : null}
      {!loading && !loadError && roots.length === 0 ? (
        <Text size="xs" c="dimmed">
          {t("settings.workspace.rules.noWorkspace")}
        </Text>
      ) : null}
      {!loading && !loadError && roots.length > 0 && (dirs?.length ?? 0) === 0 ? (
        <Text size="xs" c="dimmed">
          {t("settings.workspace.rules.noDirs")}
        </Text>
      ) : null}

      {showTree ? (
        <div className="out-rule-tree">
          <div className="out-rule-head">
            <span className="out-rule-chevron" />
            <span className="out-rule-folder" />
            <span className="out-rule-name">{t("settings.workspace.rules.dirColumn")}</span>
            <span className="out-rule-path-head">{t("settings.workspace.rules.pathColumn")}</span>
            <span className="out-rule-icon-spacer" />
            <span className="out-rule-icon-spacer" />
          </div>
          {dirs!.map((node) => renderNode(node, 0))}
        </div>
      ) : null}
    </>
  );
}
