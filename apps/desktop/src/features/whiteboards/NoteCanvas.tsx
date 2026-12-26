import { memo, useMemo } from "react";
import {
  ReactFlow,
  SelectionMode,
  type Node,
  type NodeChange,
  type NodeProps,
  type ReactFlowProps,
} from "@xyflow/react";
import "@xyflow/react/dist/base.css";
import type { Note } from "./api";
import { estimatedHeight, ZOOM, type View } from "./board-view";
import { NoteCard } from "./NoteCard";

/** How a note that was just added comes in. */
export type Fresh = { id: string; fx: number; fy: number; soft: boolean };

type NoteData = {
  note: Note;
  selected: boolean;
  focused: boolean;
  grip: boolean;
  fresh: Fresh | null;
};
type NoteNode = Node<NoteData, "note">;

const Card = memo(function Card({ data }: NodeProps<NoteNode>) {
  const { note, selected, focused, grip, fresh } = data;
  return (
    <div
      className="wb-node"
      data-note={note.id}
      data-fresh={fresh ? (fresh.soft ? "soft" : "") : undefined}
      style={
        fresh
          ? ({
              "--fx": `${fresh.fx}px`,
              "--fy": `${fresh.fy}px`,
            } as React.CSSProperties)
          : undefined
      }
      tabIndex={focused ? 0 : -1}
    >
      {/* The node places the card; the card itself sits at the node's origin. */}
      <NoteCard note={{ ...note, x: 0, y: 0 }} selected={selected} />
      {grip && <i className="wb-grip" />}
    </div>
  );
});

const NODE_TYPES = { note: Card };

/**
 * Scratchpad's desk and the open board are this one canvas: fixed on the card,
 * moved and selected on when open. Only the notes in sight are drawn.
 */
export function NoteCanvas({
  notes,
  view,
  onView,
  mode,
  selection,
  onSelection,
  focused,
  fresh,
  heights,
  onHeights,
  onOpen,
}: {
  notes: readonly Note[];
  view: View;
  onView: (view: View) => void;
  /** `card` is Scratchpad's card in the gallery. */
  mode: "card" | "select" | "hand";
  selection: ReadonlySet<string>;
  onSelection: (selection: ReadonlySet<string>) => void;
  focused: string | null;
  fresh: Fresh | null;
  /** Each drawn note's height, for framing and for the bar over a selection. */
  heights: ReadonlyMap<string, number>;
  onHeights: (measured: [string, number][]) => void;
  /** A click on the card: the note, or the desk around it. */
  onOpen: (noteId: string | null) => void;
}) {
  const single = selection.size === 1;
  const nodes = useMemo(
    () =>
      notes.map((note): NoteNode => {
        const selected = selection.has(note.id);
        const height = heights.get(note.id);
        return {
          id: note.id,
          type: "note",
          position: { x: note.x, y: note.y },
          data: {
            note,
            selected,
            focused: focused === note.id,
            grip: selected && single && mode !== "card",
            fresh: fresh?.id === note.id ? fresh : null,
          },
          selected,
          initialWidth: note.width,
          initialHeight: estimatedHeight(note),
          ...(height !== undefined && {
            measured: { width: note.width, height },
          }),
          // Given, so an unmeasured note is still left out while out of sight.
          handles: [],
        };
      }),
    [notes, selection, single, focused, fresh, mode, heights],
  );

  const changed = (changes: NodeChange<NoteNode>[]) => {
    const measured: [string, number][] = [];
    let selected: Set<string> | undefined;
    for (const change of changes) {
      if (change.type === "dimensions" && change.dimensions) {
        if (heights.get(change.id) !== change.dimensions.height)
          measured.push([change.id, change.dimensions.height]);
      } else if (change.type === "select" && mode === "select") {
        selected ??= new Set(selection);
        if (change.selected) selected.add(change.id);
        else selected.delete(change.id);
      }
    }
    if (measured.length) onHeights(measured);
    if (selected) onSelection(selected);
  };

  const card = mode === "card";
  const gestures: ReactFlowProps<NoteNode> = card
    ? {
        panOnDrag: false,
        zoomOnScroll: false,
        zoomOnPinch: false,
        panOnScroll: false,
        preventScrolling: false,
        elementsSelectable: false,
        onNodeClick: (_, node) => onOpen(node.id),
        onPaneClick: () => onOpen(null),
      }
    : {
        panOnDrag: mode === "hand" ? true : [1],
        selectionOnDrag: mode === "select",
        elementsSelectable: mode === "select",
        panOnScroll: true,
        zoomOnScroll: false,
        zoomOnPinch: true,
        preventScrolling: true,
        onNodeClick: (event, node) => {
          if (
            mode === "select" &&
            !(event.shiftKey || event.metaKey || event.ctrlKey)
          )
            onSelection(new Set([node.id]));
        },
        onPaneClick: () => onSelection(new Set()),
      };
  return (
    <ReactFlow<NoteNode>
      className="wb-canvas"
      data-mode={mode}
      nodes={nodes}
      edges={[]}
      nodeTypes={NODE_TYPES}
      viewport={{ x: view.x, y: view.y, zoom: view.z }}
      onViewportChange={({ x, y, zoom }) => {
        if (!card) onView({ x, y, z: zoom });
      }}
      onNodesChange={changed}
      minZoom={ZOOM.min}
      maxZoom={ZOOM.max}
      zoomOnDoubleClick={false}
      zoomActivationKeyCode={["Meta", "Control"]}
      multiSelectionKeyCode={["Shift", "Meta", "Control"]}
      selectionMode={SelectionMode.Partial}
      selectionKeyCode={null}
      deleteKeyCode={null}
      panActivationKeyCode={null}
      nodesDraggable={false}
      nodesConnectable={false}
      nodesFocusable={false}
      disableKeyboardA11y
      onlyRenderVisibleElements
      proOptions={{ hideAttribution: true }}
      {...gestures}
    />
  );
}
