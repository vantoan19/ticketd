import { memo, useMemo, useRef } from "react";
import {
  ReactFlow,
  SelectionMode,
  type Node,
  type NodeChange,
  type NodeProps,
  type ReactFlowProps,
} from "@xyflow/react";
import "@xyflow/react/dist/base.css";
import type { Note, NoteChange } from "./api";
import { estimatedHeight, snapped, ZOOM, type View } from "./board-view";
import { NoteCard } from "./NoteCard";
import type { NoteLink } from "./note-links";
import { NoteWriter } from "./NoteWriter";

/** How a note that was just added comes in. */
export type Fresh = { id: string; fx: number; fy: number; soft: boolean };

/** The note being written in place, and what writing it does. */
export type Writer = {
  id: string;
  pictures: string;
  text: string;
  onChange: (text: string) => void;
  onDone: () => void;
  /** The note's tags, and one more chosen under `#`. */
  tags: readonly string[];
  onTag: (tag: string) => void;
};

type NoteData = {
  note: Note;
  selected: boolean;
  focused: boolean;
  aimed: boolean;
  grip: boolean;
  dimmed: boolean;
  fresh: Fresh | null;
  writer: Writer | null;
  links: readonly NoteLink[] | undefined;
  onOpenLink: ((link: NoteLink) => void) | undefined;
  going: boolean;
  onOrigin: ((chatId: string) => void) | undefined;
  onResize: (note: Note, event: React.PointerEvent) => void;
};
type NoteNode = Node<NoteData, "note">;

const Card = memo(function Card({ data }: NodeProps<NoteNode>) {
  const { note, selected, focused, aimed, grip, fresh, writer } = data;
  return (
    <div
      className="wb-node"
      data-note={note.id}
      data-aimed={aimed || undefined}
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
      <NoteCard
        note={{ ...note, x: 0, y: 0 }}
        selected={selected}
        dimmed={data.dimmed}
        writer={writer && <NoteWriter {...writer} />}
        links={data.links}
        onOpenLink={data.onOpenLink}
        going={data.going}
        onOrigin={data.onOrigin}
      />
      {grip && (
        <i
          className="wb-grip nodrag nopan"
          onPointerDown={(event) => data.onResize(note, event)}
        />
      )}
    </div>
  );
});

const NODE_TYPES = { note: Card };

/**
 * Scratchpad's desk and every open board are this one canvas: fixed on the card,
 * moved, selected on and arranged when open. Only the notes in sight are drawn.
 */
export function NoteCanvas({
  notes,
  view,
  onView,
  mode,
  selection,
  onSelection,
  focused,
  aimed,
  fresh,
  writer,
  dimmed,
  links,
  onOpenLink,
  heights,
  onHeights,
  onOpen,
  onPlace,
  onShow,
  onMoved,
  going,
  onOrigin,
}: {
  /** The notes that go with the next message of the Chat beside the board. */
  going?: ReadonlySet<string> | undefined;
  onOrigin?: ((chatId: string) => void) | undefined;
  notes: readonly Note[];
  view: View;
  onView: (view: View) => void;
  /** `card` is Scratchpad's card in the gallery; `note` places a note. */
  mode: "card" | "select" | "hand" | "note";
  selection: ReadonlySet<string>;
  onSelection: (selection: ReadonlySet<string>) => void;
  focused: string | null;
  /** The notes a right-click menu acts on without selecting them. */
  aimed: ReadonlySet<string>;
  fresh: Fresh | null;
  writer: Writer | null;
  /** The notes a tag filter fades. */
  dimmed: ReadonlySet<string>;
  /** What was made from each note, and opening it (not on the card). */
  links: ReadonlyMap<string, readonly NoteLink[]>;
  onOpenLink: (link: NoteLink) => void;
  /** Each drawn note's height, for framing and for the bar over a selection. */
  heights: ReadonlyMap<string, number>;
  onHeights: (measured: [string, number][]) => void;
  /** A click on the card: the note, or the desk around it. */
  onOpen: (noteId: string | null) => void;
  /** A click with the note tool, at a screen point. */
  onPlace: (point: { clientX: number; clientY: number }) => void;
  /** Where a drag or resize has notes now, and where it left them. */
  onShow: (changes: NoteChange[]) => void;
  onMoved: (changes: NoteChange[], saved: readonly Note[]) => void;
}) {
  const single = selection.size === 1;
  // What a drag or resize started from: the way back.
  const saved = useRef<readonly Note[]>(notes);
  const dragging = useRef<Map<string, NoteChange>>(new Map());
  const zoom = view.z;
  const resize = (note: Note, down: React.PointerEvent) => {
    if (down.button) return;
    down.preventDefault();
    down.stopPropagation();
    const before = notes;
    const at = (event: PointerEvent) => [
      {
        id: note.id,
        width: Math.round(
          Math.min(
            560,
            Math.max(160, note.width + (event.clientX - down.clientX) / zoom),
          ),
        ),
      },
    ];
    const move = (event: PointerEvent) => onShow(at(event));
    const up = (event: PointerEvent) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      onMoved(at(event), before);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };
  const nodes = useMemo(
    () =>
      notes.map((note): NoteNode => {
        const selected = selection.has(note.id);
        const height = heights.get(note.id);
        const written = writer?.id === note.id ? writer : null;
        return {
          id: note.id,
          type: "note",
          position: { x: note.x, y: note.y },
          data: {
            note,
            selected,
            focused: focused === note.id,
            aimed: aimed.has(note.id),
            grip: selected && single && !written && mode === "select",
            dimmed: dimmed.has(note.id),
            fresh: fresh?.id === note.id ? fresh : null,
            writer: written,
            links: links.get(note.id),
            onOpenLink: mode === "card" ? undefined : onOpenLink,
            going: Boolean(going?.has(note.id)),
            onOrigin,
            onResize: resize,
          },
          selected,
          draggable: mode === "select" && !written,
          ...(written && { zIndex: 3 }),
          initialWidth: note.width,
          initialHeight: estimatedHeight(note),
          ...(height !== undefined && {
            measured: { width: note.width, height },
          }),
          // Given, so an unmeasured note is still left out while out of sight.
          handles: [],
        };
      }),
    // `resize` reads this render's notes and zoom, which are dependencies.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [
      notes,
      selection,
      single,
      focused,
      aimed,
      fresh,
      mode,
      writer,
      dimmed,
      links,
      heights,
      zoom,
      going,
    ],
  );

  const changed = (changes: NodeChange<NoteNode>[]) => {
    const measured: [string, number][] = [];
    const moved: { id: string; x: number; y: number }[] = [];
    let selected: Set<string> | undefined;
    for (const change of changes) {
      if (change.type === "dimensions" && change.dimensions) {
        if (heights.get(change.id) !== change.dimensions.height)
          measured.push([change.id, change.dimensions.height]);
      } else if (change.type === "select" && mode === "select") {
        selected ??= new Set(selection);
        if (change.selected) selected.add(change.id);
        else selected.delete(change.id);
      } else if (change.type === "position" && change.position) {
        if (change.dragging) moved.push({ id: change.id, ...change.position });
      }
    }
    if (measured.length) onHeights(measured);
    if (selected) onSelection(selected);
    if (moved.length) {
      if (!dragging.current.size) saved.current = notes;
      const places = snapped(moved, saved.current);
      for (const place of places) dragging.current.set(place.id, place);
      onShow(places);
    }
  };
  const dropped = () => {
    if (!dragging.current.size) return;
    onMoved([...dragging.current.values()], saved.current);
    dragging.current = new Map();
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
          if (mode === "note") onPlace(event);
          else if (
            mode === "select" &&
            writer?.id !== node.id &&
            !(event.shiftKey || event.metaKey || event.ctrlKey)
          )
            onSelection(new Set([node.id]));
        },
        onPaneClick: (event) => {
          if (mode === "note") onPlace(event);
          else onSelection(new Set());
        },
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
      onNodeDragStop={dropped}
      onSelectionDragStop={dropped}
      nodeDragThreshold={3}
      autoPanOnNodeDrag={false}
      minZoom={ZOOM.min}
      maxZoom={ZOOM.max}
      zoomOnDoubleClick={false}
      zoomActivationKeyCode={["Meta", "Control"]}
      multiSelectionKeyCode={["Shift", "Meta", "Control"]}
      selectionMode={SelectionMode.Partial}
      selectionKeyCode={null}
      deleteKeyCode={null}
      panActivationKeyCode={null}
      nodesConnectable={false}
      nodesFocusable={false}
      disableKeyboardA11y
      onlyRenderVisibleElements
      proOptions={{ hideAttribution: true }}
      {...gestures}
    />
  );
}
