import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type ReactElement,
} from "react";
import { Button, Menu, ScrollArea, Text } from "@mantine/core";
import { useTranslation } from "react-i18next";
import { useVirtualizer } from "@tanstack/react-virtual";
import { isHeadersPath } from "../editor/fileLanguage";
import { FileKindIcon } from "./FileKindIcon";
import {
  IconBraces,
  IconChevronDown,
  IconChevronRight,
  IconFileCode,
  IconFileImport,
  IconFileText,
  IconFolder,
  IconFolderOff,
  IconFolderOpen,
  IconFolderPlus,
  IconPlus,
  IconRefresh,
  IconSettings,
  IconTrash,
  IconX,
} from "@tabler/icons-react";
import { useStore, type OpenTab } from "../store";
import { useLayout } from "../layout";
import { isPathWithin } from "../path";
import {
  collapseSelection,
  flattenRoots,
  flattenVisible,
  indexNodes,
  rangePaths,
  rootEntries,
  topmostPaths,
} from "../workspaceSelection";
import { LIST_OVERSCAN, virtualRowStyle } from "../virtualList";
import { NewFileDialog } from "./NewFileDialog";
import { DeleteConfirmDialog, type DeleteCandidate } from "./DeleteConfirmDialog";
import type { WorkspaceNode } from "../types";

/** Stable empty tab list used while no delete confirmation is open. */
const NO_TABS: OpenTab[] = [];

/** Big repositories flatten into a windowed list; small trees keep the
 *  recursive render (fewer wrappers, same DOM as before). */
const VIRTUALIZE_TREE_AFTER = 400;

interface NodeRowProps {
  node: WorkspaceNode;
  depth: number;
  expanded: Set<string>;
  toggle: (path: string) => void;
  activePath: string | null;
  selected: Set<string>;
  onRowClick: (node: WorkspaceNode, event: ReactMouseEvent<HTMLElement>) => void;
  onRowContextMenu: (node: WorkspaceNode) => void;
  onRequestDelete: () => void;
  /** Virtualized lists render one flat row per node, without recursion. */
  withChildren?: boolean;
}

function RowMenu({
  node,
  depth,
  opened,
  onOpenChange,
  onRequestDelete,
  onRemoveRoot,
  children,
}: {
  node: WorkspaceNode;
  depth: number;
  opened: boolean;
  onOpenChange: (open: boolean) => void;
  onRequestDelete: () => void;
  onRemoveRoot: (path: string) => void;
  children: ReactElement;
}) {
  const { t } = useTranslation();
  return (
    <Menu
      opened={opened}
      // Controlled: only the context menu opens it — a left click must
      // keep its selection/open behavior (mirrors HistoryPanel).
      onChange={(open) => {
        if (!open) onOpenChange(false);
      }}
      position="right-start"
      shadow="md"
      classNames={{
        dropdown: "tool-menu",
        item: "tool-menu-item",
        label: "tool-menu-label",
        divider: "tool-menu-divider",
      }}
    >
      <Menu.Target>{children}</Menu.Target>
      <Menu.Dropdown>
        <Menu.Item
          leftSection={<IconTrash size={14} />}
          style={{ color: "var(--s4xx)" }}
          onClick={onRequestDelete}
        >
          {t("common.delete")}
        </Menu.Item>
        {depth === 0 && node.is_dir && (
          <Menu.Item leftSection={<IconX size={14} />} onClick={() => onRemoveRoot(node.path)}>
            {t("workspace.removeRoot")}
          </Menu.Item>
        )}
      </Menu.Dropdown>
    </Menu>
  );
}

function NodeRow({
  node,
  depth,
  expanded,
  toggle,
  activePath,
  selected,
  onRowClick,
  onRowContextMenu,
  onRequestDelete,
  withChildren = true,
}: NodeRowProps) {
  const { t } = useTranslation();
  const removeFolder = useStore((s) => s.removeFolder);
  const [newOpen, setNewOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const isSelected = selected.has(node.path);

  const openContextMenu = (event: ReactMouseEvent<HTMLElement>) => {
    event.preventDefault();
    event.stopPropagation();
    // Right-clicking a nested affordance keeps its own behavior.
    if ((event.target as HTMLElement).closest(".tree-chevron, .tree-new, .tree-remove")) {
      return;
    }
    onRowContextMenu(node);
    setMenuOpen(true);
  };

  if (node.is_dir) {
    const isOpen = expanded.has(node.path);
    return (
      <>
        <RowMenu
          node={node}
          depth={depth}
          opened={menuOpen}
          onOpenChange={setMenuOpen}
          onRequestDelete={onRequestDelete}
          onRemoveRoot={(path) => void removeFolder(path)}
        >
          <div
            className={`tree-row dir${isSelected ? " selected" : ""}`}
            style={{ paddingLeft: 8 + depth * 14 }}
            title={t("workspace.folderHint", { path: node.path })}
            tabIndex={0}
            data-path={node.path}
            data-selected={isSelected || undefined}
            onClick={(event) => onRowClick(node, event)}
            onContextMenu={openContextMenu}
          >
            <button
              type="button"
              className="tree-chevron"
              onClick={(event) => {
                event.stopPropagation();
                toggle(node.path);
              }}
              aria-label={isOpen ? t("common.collapse") : t("common.expand")}
            >
              {isOpen ? <IconChevronDown size={14} /> : <IconChevronRight size={14} />}
            </button>
            <span className="tree-folder-icon" aria-hidden="true">
              {isOpen ? <IconFolderOpen size={14} /> : <IconFolder size={14} />}
            </span>
            <span className="tree-name" title={node.path}>
              {node.name}
            </span>
            {/* IDEA-style: hover the folder, click ＋ to create a file in it. */}
            <button
              type="button"
              className="tree-new"
              title={t("workspace.newFileIn", { name: node.name })}
              aria-label={t("workspace.newFileIn", { name: node.name })}
              onClick={(event) => {
                event.stopPropagation();
                setNewOpen(true);
              }}
            >
              <IconPlus size={14} />
            </button>
            {depth === 0 && (
              <button
                type="button"
                className="tree-remove"
                title={t("workspace.removeRoot")}
                onClick={(event) => {
                  event.stopPropagation();
                  void removeFolder(node.path);
                }}
              >
                <IconX size={14} />
              </button>
            )}
          </div>
        </RowMenu>
        <NewFileDialog
          dir={node.path}
          dirName={node.name}
          kind="http"
          opened={newOpen}
          onClose={() => setNewOpen(false)}
        />
        {withChildren &&
          isOpen &&
          node.children?.map((child) => (
            <NodeRow
              key={child.path}
              node={child}
              depth={depth + 1}
              expanded={expanded}
              toggle={toggle}
              activePath={activePath}
              selected={selected}
              onRowClick={onRowClick}
              onRowContextMenu={onRowContextMenu}
              onRequestDelete={onRequestDelete}
            />
          ))}
      </>
    );
  }

  const lower = node.name.toLowerCase();
  // Header-rule files keep one identity regardless of format (matching
  // their tab icon), instead of scattering over json/code/other icons.
  const isHeaders = isHeadersPath(node.name);
  const isJson = !isHeaders && (lower.endsWith(".json") || lower.endsWith(".jsonc"));
  const isHttp = lower.endsWith(".http") || lower.endsWith(".rest");
  const isCode =
    !isHeaders &&
    /\.(js|jsx|mjs|cjs|ts|tsx|mts|cts|html|htm|css|scss|less|xml|svg|md|markdown|ya?ml)$/.test(
      lower,
    );
  const isActive = activePath === node.path;

  return (
    <RowMenu
      node={node}
      depth={depth}
      opened={menuOpen}
      onOpenChange={setMenuOpen}
      onRequestDelete={onRequestDelete}
      onRemoveRoot={(path) => void removeFolder(path)}
    >
      <button
        type="button"
        className={`tree-row file${isActive ? " active" : ""}${isSelected ? " selected" : ""}`}
        style={{ paddingLeft: 8 + depth * 14 + 20 }}
        onClick={(event) => onRowClick(node, event)}
        onContextMenu={openContextMenu}
        title={node.path}
        data-path={node.path}
        data-selected={isSelected || undefined}
      >
        <span
          className={`tree-file-icon ${
            isHeaders
              ? "f-headers"
              : isJson
                ? "f-json"
                : isHttp
                  ? "f-http"
                  : isCode
                    ? "f-code"
                    : "f-other"
          }`}
          aria-hidden="true"
        >
          {isHeaders ? (
            <FileKindIcon kind="headers" size={14} />
          ) : isJson ? (
            <IconBraces size={14} />
          ) : isCode ? (
            <IconFileCode size={14} />
          ) : (
            <IconFileText size={14} />
          )}
        </span>
        <span className="tree-name">{node.name}</span>
      </button>
    </RowMenu>
  );
}

/**
 * A persisted mount whose folder no longer exists. Not selectable for
 * deletion (there is nothing on disk); the always-visible × unmounts it.
 */
function MissingRootRow({ path, onRemove }: { path: string; onRemove: (path: string) => void }) {
  const { t } = useTranslation();
  const name = path.split(/[\\/]/).filter(Boolean).pop() ?? path;
  return (
    <div
      className="tree-row dir missing"
      title={t("workspace.missingRoot", { path })}
      data-missing-path={path}
    >
      <span className="tree-chevron-spacer" aria-hidden="true" />
      <span className="tree-folder-icon missing" aria-hidden="true">
        <IconFolderOff size={14} />
      </span>
      <span className="tree-name">{name}</span>
      <span className="tree-missing-badge">{t("workspace.missingBadge")}</span>
      <button
        type="button"
        className="tree-remove missing-remove"
        title={t("workspace.removeRoot")}
        aria-label={t("workspace.removeRoot")}
        onClick={(event) => {
          event.stopPropagation();
          onRemove(path);
        }}
      >
        <IconX size={14} />
      </button>
    </div>
  );
}

export function WorkspaceTree() {
  const { t } = useTranslation();
  const roots = useStore((s) => s.workspaceRoots);
  const workspace = useStore((s) => s.workspace);
  const activePath = useStore((s) => s.activePath);
  const addFolder = useStore((s) => s.addFolder);
  const openFilePicker = useStore((s) => s.openFilePicker);
  const rescan = useStore((s) => s.rescanWorkspace);
  const openPath = useStore((s) => s.openPath);
  const deleteWorkspacePaths = useStore((s) => s.deleteWorkspacePaths);
  const removeFolder = useStore((s) => s.removeFolder);

  // Expansion lives in the layout store so moving the window between
  // edges (remount) doesn't collapse the tree.
  const layoutExpanded = useLayout((s) => s.treeExpanded);
  const toggleTreeExpanded = useLayout((s) => s.toggleTreeExpanded);
  const expandRoots = useLayout((s) => s.expandRoots);

  // Mount roots expanded whenever the root set changes.
  useEffect(() => {
    expandRoots(roots);
  }, [roots, expandRoots]);

  // The active tab's ancestor chain is ALWAYS expanded (derived, not
  // written back), so switching tabs keeps the selected file visible
  // even when the user collapsed that branch. Files outside the
  // workspace roots contribute no ancestors → plain layout state.
  const expanded = useMemo(() => {
    if (!activePath) return layoutExpanded;
    const target = activePath.replace(/\\/g, "/");
    const forced = new Set<string>();
    const walk = (nodes: WorkspaceNode[]) => {
      for (const node of nodes) {
        if (!node.is_dir) continue;
        const dir = node.path.replace(/\\/g, "/");
        if (target.startsWith(dir + "/")) {
          forced.add(node.path);
          walk(node.children ?? []);
        }
      }
    };
    walk(workspace);
    if (forced.size === 0) return layoutExpanded;
    const merged = new Set(layoutExpanded);
    for (const path of forced) merged.add(path);
    return merged;
  }, [layoutExpanded, workspace, activePath]);

  const allNodes = useMemo(() => indexNodes(workspace), [workspace]);
  const rootPairs = useMemo(() => rootEntries(roots, workspace), [roots, workspace]);
  const flat = useMemo(() => flattenVisible(workspace, expanded), [workspace, expanded]);
  const flatIndex = useMemo(() => new Map(flat.map((node, index) => [node.path, index])), [flat]);
  const treeRows = useMemo(() => flattenRoots(rootPairs, expanded), [rootPairs, expanded]);
  const treeRowIndex = useMemo(
    () =>
      new Map(
        treeRows.map((row, index) => [row.kind === "missing" ? row.path : row.node.path, index]),
      ),
    [treeRows],
  );
  const virtualTree = treeRows.length > VIRTUALIZE_TREE_AFTER;
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const virtualizer = useVirtualizer({
    count: treeRows.length,
    getScrollElement: () => viewportRef.current,
    estimateSize: () => 24,
    overscan: LIST_OVERSCAN,
    getItemKey: (index) => {
      const row = treeRows[index];
      return row.kind === "missing" ? `m:${row.path}` : `n:${row.node.path}`;
    },
  });

  // Scroll the selected file into view after each open/tab switch — one
  // frame later so the derived expansion above is already painted. In the
  // windowed tree the row may not be mounted, so scroll by index instead.
  useEffect(() => {
    if (!activePath) return;
    if (virtualTree) {
      const index = treeRowIndex.get(activePath);
      if (index !== undefined) virtualizer.scrollToIndex(index, { align: "auto" });
      return;
    }
    const frame = requestAnimationFrame(() => {
      const rows = document.querySelectorAll<HTMLElement>("[data-path]");
      for (const row of rows) {
        if (row.dataset.path === activePath) {
          row.scrollIntoView({ block: "nearest" });
          break;
        }
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [activePath, workspace, virtualTree, treeRowIndex, virtualizer]);

  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [anchor, setAnchor] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<{ items: DeleteCandidate[] } | null>(null);
  // Open tabs are only read by the delete confirmation (unsaved-change
  // warning). Returning a stable empty list while it is closed keeps the
  // keystroke-driven `tabs` replacement from re-rendering the whole tree.
  const tabs = useStore((s) => (confirm ? s.tabs : NO_TABS));
  const [busy, setBusy] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);

  // Drop selections whose paths vanished from the full tree (a folder
  // that became empty is pruned by the scan); collapsed-but-existing
  // rows stay selected.
  useEffect(() => {
    setSelected((previous) => {
      let changed = false;
      const next = new Set<string>();
      for (const path of previous) {
        if (allNodes.has(path)) next.add(path);
        else changed = true;
      }
      return changed ? next : previous;
    });
    setAnchor((previous) => (previous && !allNodes.has(previous) ? null : previous));
  }, [allNodes]);

  // A root change means a different tree: selection is no longer meaningful.
  useEffect(() => {
    setSelected(new Set());
    setAnchor(null);
  }, [roots]);

  const selectRequest = useStore((s) => s.treeSelectRequest);
  // Membership checks must not depend on the scan's identity: a
  // background rescan (new Map every time) would otherwise re-run the
  // effects below and clobber a multi-selection.
  const allNodesRef = useRef(allNodes);
  allNodesRef.current = allNodes;

  // IDEA's "always select opened file": switching the active tab (tab
  // bar click, keyboard navigation, close, programmatic activation)
  // collapses the tree selection to that file, replacing any multi-select.
  useEffect(() => {
    if (!activePath) return;
    const { selected, anchor } = collapseSelection(activePath, allNodesRef.current.has(activePath));
    setSelected(selected);
    setAnchor(anchor);
  }, [activePath]);

  // Clicking a tab that is already active doesn't change activePath, so
  // the tab strip emits an explicit request on every file-tab click.
  useEffect(() => {
    if (!selectRequest) return;
    const { selected, anchor } = collapseSelection(
      selectRequest.path,
      allNodesRef.current.has(selectRequest.path),
    );
    setSelected(selected);
    setAnchor(anchor);
  }, [selectRequest]);

  const requestDelete = useCallback(() => {
    if (selected.size === 0) return;
    const items: DeleteCandidate[] = [];
    for (const path of topmostPaths(selected)) {
      const node = allNodes.get(path);
      if (node) {
        items.push({ path: node.path, name: node.name, isDir: node.is_dir });
      }
    }
    if (items.length === 0) return;
    items.sort((a, b) => (flatIndex.get(a.path) ?? 0) - (flatIndex.get(b.path) ?? 0));
    setDeleteError(null);
    setConfirm({ items });
  }, [allNodes, flatIndex, selected]);

  const deleteCount = useMemo(() => topmostPaths(selected).length, [selected]);

  const handleRowClick = useCallback(
    (node: WorkspaceNode, event: ReactMouseEvent<HTMLElement>) => {
      if (node.is_dir) (event.currentTarget as HTMLElement).focus();
      const modified = event.ctrlKey || event.metaKey;
      const shifted = event.shiftKey;

      if (shifted && anchor) {
        const range = rangePaths(flat, anchor, node.path);
        if (range) {
          setSelected((previous) => (modified ? new Set([...previous, ...range]) : new Set(range)));
          return;
        }
      }

      if (modified) {
        setSelected((previous) => {
          const next = new Set(previous);
          if (next.has(node.path)) next.delete(node.path);
          else next.add(node.path);
          return next;
        });
        setAnchor(node.path);
        return;
      }

      setSelected(new Set([node.path]));
      setAnchor(node.path);
      if (!node.is_dir) void openPath(node.path);
    },
    [anchor, flat, openPath],
  );

  const handleRowContextMenu = useCallback((node: WorkspaceNode) => {
    setSelected((previous) => (previous.has(node.path) ? previous : new Set([node.path])));
    setAnchor(node.path);
  }, []);

  const handlePanelKeyDown = (event: ReactKeyboardEvent<HTMLElement>) => {
    const target = event.target as HTMLElement | null;
    if (target?.closest("input, textarea, select, [contenteditable='true']")) {
      return;
    }
    if (event.key === "Escape") {
      if (confirm) return;
      setSelected(new Set());
      setAnchor(null);
      return;
    }
    if (event.key === "Delete" && !event.repeat && !confirm && deleteCount > 0) {
      event.preventDefault();
      requestDelete();
    }
  };

  const affectedTabs = useMemo(() => {
    if (!confirm) return [];
    const prefixes = confirm.items.map((item) => item.path);
    return tabs
      .filter((tab) => prefixes.some((prefix) => isPathWithin(tab.path, prefix)))
      .map((tab) => ({ name: tab.fileName, dirty: tab.dirty }));
  }, [confirm, tabs]);

  const cancelDelete = useCallback(() => {
    if (busy) return;
    setConfirm(null);
    setDeleteError(null);
  }, [busy]);

  const confirmDelete = useCallback(async () => {
    if (!confirm || busy) return;
    setBusy(true);
    setDeleteError(null);
    try {
      const outcome = await deleteWorkspacePaths(confirm.items.map((item) => item.path));
      const failed = new Set(outcome.failed.map((failure) => failure.path));
      // Keep failed paths selected for an immediate retry.
      setSelected((previous) => new Set([...previous].filter((path) => failed.has(path))));
      setAnchor((previous) => (previous && failed.has(previous) ? previous : null));
      if (outcome.deleted.length === 0 && outcome.failed.length > 0) {
        setDeleteError(
          outcome.failed
            .map((failure) =>
              t("workspace.deleteFailedDetail", {
                path: failure.path,
                error: failure.error,
              }),
            )
            .join("\n"),
        );
        return;
      }
      setConfirm(null);
    } catch (error) {
      setDeleteError(String(error));
    } finally {
      setBusy(false);
    }
  }, [busy, confirm, deleteWorkspacePaths, t]);

  const toggle = toggleTreeExpanded;
  const hasRoots = roots.length > 0;
  const fileCount = useMemo(() => countFiles(workspace), [workspace]);

  return (
    <section className="workspace-panel" onKeyDown={handlePanelKeyDown}>
      <div className="panel-label-row">
        {deleteCount > 0 && (
          <span className="workspace-sel-count">
            {t("workspace.selectionCount", { count: deleteCount })}
          </span>
        )}
        <div className="panel-actions">
          {deleteCount > 0 && (
            <button
              type="button"
              className="panel-btn"
              title={t("workspace.deleteSelected", { count: deleteCount })}
              onClick={requestDelete}
            >
              <IconTrash size={16} />
            </button>
          )}
          <button
            type="button"
            className="panel-btn"
            title={t("workspace.openFile")}
            onClick={() => void openFilePicker()}
          >
            <IconFileImport size={16} />
          </button>
          <button
            type="button"
            className="panel-btn"
            title={t("workspace.rescan")}
            onClick={() => void rescan()}
            disabled={!hasRoots}
          >
            <IconRefresh size={16} />
          </button>
          <button
            type="button"
            className="panel-btn"
            title={t("workspace.addFolder")}
            onClick={() => void addFolder()}
          >
            <IconFolderPlus size={16} />
          </button>
          <button
            type="button"
            className="panel-btn"
            title={t("common.settings")}
            onClick={() => useStore.getState().openSettings()}
          >
            <IconSettings size={16} />
          </button>
        </div>
      </div>

      {!hasRoots ? (
        <div className="rail-empty">
          {t("workspace.empty")}
          <div style={{ marginTop: 10 }}>
            <Button size="xs" variant="default" onClick={() => void addFolder()}>
              {t("workspace.addFolderButton")}
            </Button>
          </div>
        </div>
      ) : (
        <ScrollArea.Autosize
          className="tree-scroll"
          mah="100%"
          offsetScrollbars
          viewportRef={viewportRef}
        >
          <div
            className="tree-content"
            onClick={(event) => {
              if (event.target === event.currentTarget) {
                setSelected(new Set());
                setAnchor(null);
              }
            }}
          >
            {virtualTree ? (
              <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
                {virtualizer.getVirtualItems().map((item) => {
                  const row = treeRows[item.index];
                  return (
                    <div
                      key={item.key}
                      data-index={item.index}
                      ref={virtualizer.measureElement}
                      style={virtualRowStyle(item)}
                    >
                      {row.kind === "missing" ? (
                        <MissingRootRow
                          path={row.path}
                          onRemove={(path) => void removeFolder(path)}
                        />
                      ) : (
                        <NodeRow
                          node={row.node}
                          depth={row.depth}
                          expanded={expanded}
                          toggle={toggle}
                          activePath={activePath}
                          selected={selected}
                          onRowClick={handleRowClick}
                          onRowContextMenu={handleRowContextMenu}
                          onRequestDelete={requestDelete}
                          withChildren={false}
                        />
                      )}
                    </div>
                  );
                })}
              </div>
            ) : (
              <>
                {rootPairs.map(({ root, node }) =>
                  node ? (
                    <NodeRow
                      key={node.path}
                      node={node}
                      depth={0}
                      expanded={expanded}
                      toggle={toggle}
                      activePath={activePath}
                      selected={selected}
                      onRowClick={handleRowClick}
                      onRowContextMenu={handleRowContextMenu}
                      onRequestDelete={requestDelete}
                    />
                  ) : (
                    <MissingRootRow
                      key={root}
                      path={root}
                      onRemove={(path) => void removeFolder(path)}
                    />
                  ),
                )}
                {fileCount === 0 && workspace.length > 0 && (
                  <Text size="xs" c="dimmed" p="sm">
                    {t("workspace.noFiles")}
                  </Text>
                )}
              </>
            )}
          </div>
        </ScrollArea.Autosize>
      )}

      <DeleteConfirmDialog
        opened={confirm !== null}
        items={confirm?.items ?? []}
        affectedTabs={affectedTabs}
        busy={busy}
        error={deleteError}
        onCancel={cancelDelete}
        onConfirm={() => void confirmDelete()}
      />
    </section>
  );
}

function countFiles(nodes: WorkspaceNode[]): number {
  let total = 0;
  for (const node of nodes) {
    if (node.is_dir) total += countFiles(node.children ?? []);
    else total += 1;
  }
  return total;
}
