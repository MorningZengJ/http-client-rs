import { useEffect, type CSSProperties, type ReactElement } from "react";
import { useTranslation } from "react-i18next";
import {
  useEditorLayout,
  findLeaf,
  startSplitDrag,
  type EditorNode,
  type EditorSplit,
} from "../editorLayout";
import { useStore } from "../store";
import { EditorLeaf } from "./EditorPane";
import { FileKindIcon } from "./FileKindIcon";
import { displayName } from "./TabBar";

/**
 * Renders the editor split tree: split nodes become flex containers with
 * a draggable splitter between their two children, leaves become
 * EditorLeaf windows. Also hosts the floating tab-drag ghost and keeps
 * the store's global `activePath` in sync with the focused window.
 */

function renderNode(
  node: EditorNode,
  childStyle?: CSSProperties,
): ReactElement {
  if (node.type === "leaf") {
    return <EditorLeaf key={node.id} leafId={node.id} style={childStyle} />;
  }
  return (
    <div
      key={node.id}
      className={`esplit ${node.direction === "horizontal" ? "row" : "col"}`}
      style={childStyle}
      data-split-node={node.id}
      data-split-dir={node.direction}
    >
      {renderNode(node.children[0], childFlex(node.ratio))}
      <SplitterHandle node={node} />
      {renderNode(node.children[1], childFlex(1 - node.ratio))}
    </div>
  );
}

/** Inline flex share for one child of a split node. */
function childFlex(ratio: number): CSSProperties {
  return { flex: `${ratio} 1 0`, minWidth: 0, minHeight: 0 };
}

function SplitterHandle({ node }: { node: EditorSplit }) {
  const { t } = useTranslation();
  const horizontal = node.direction === "horizontal";
  return (
    <div
      className={`esplit-handle ${horizontal ? "v" : "h"}`}
      role="separator"
      aria-orientation={horizontal ? "vertical" : "horizontal"}
      title={t("app.splitter.editorPane")}
      onPointerDown={(e) => startSplitDrag(node.id, e)}
      onDoubleClick={() => useEditorLayout.getState().setRatio(node.id, 0.5)}
    />
  );
}

/** Floating chip that follows the pointer while a tab is dragged. */
function TabDragGhost() {
  const drag = useEditorLayout((s) => s.drag);
  const tab = useStore((s) =>
    drag ? (s.tabs.find((t) => t.path === drag.path) ?? null) : null,
  );
  if (!drag || !tab) return null;
  return (
    <div className="tab-drag-ghost" style={{ left: drag.x, top: drag.y }}>
      <span className={`tab-icon f-${tab.kind}`}>
        <FileKindIcon kind={tab.kind} size={16} />
      </span>
      <span className="tab-name">{displayName(tab.fileName)}</span>
    </div>
  );
}

export function EditorLayout() {
  const layout = useEditorLayout((s) => s.layout);
  const activeLeafId = useEditorLayout((s) => s.activeLeafId);

  // Focus follows the active window: the store's global active file is
  // always the active window's active tab, so every surrounding surface
  // (toolbar, request list, status bar) keeps showing the right file.
  useEffect(() => {
    const leaf = findLeaf(layout, activeLeafId);
    const path = leaf?.activeTabId;
    if (path) useStore.getState().activateTab(path);
  }, [activeLeafId, layout]);

  return (
    <div className="editor-layout">
      {renderNode(layout)}
      <TabDragGhost />
    </div>
  );
}
