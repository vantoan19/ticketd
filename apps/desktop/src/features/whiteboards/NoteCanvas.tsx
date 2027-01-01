import { memo, useMemo, useRef, useState } from "react";
import { useSteady } from "@/lib/steady";
import {
  ReactFlow,
  SelectionMode,
  type Node,
  type NodeChange,
  type NodeProps,
  type ReactFlowProps,
} from "@xyflow/react";
import "@xyflow/react/dist/base.css";
import type { Group, Note, NoteChange } from "./api";
import { inside, regroup, wholeGroup, type Placed } from "./arrange";
import { BoardArrangement, type Drawing } from "./BoardArrangement";
import {
  estimatedHeight,
  snapped,
  ZOOM,
  type Box,
  type View,
} from "./board-view";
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
  /** A connector being drawn would reach this note. */
  linked: boolean;
  /** Selected with its whole group, whose ring says so. */
  ringed: boolean;
  grip: boolean;
  dimmed: boolean;
  fresh: Fresh | null;
  writer: Writer | null;
  links: readonly NoteLink[] | undefined;
  onOpenLink: ((link: NoteLink) => void) | undefined;
  going: boolean;
  onOrigin: ((chatId: string) => void) | undefined;
  mark: string | undefined;
  onResize: (note: Note, event: React.PointerEvent) => void;
};
type NoteNode = Node<NoteData, "note">;

function areNotePropsEqual(
  prev: NodeProps<NoteNode>,
  next: NodeProps<NoteNode>,
): boolean {
  const a = prev.data;
  const b = next.data;
  return (
    prev.selected === next.selected &&
    a.note === b.note &&
    a.selected === b.selected &&
    a.focused === b.focused &&
    a.aimed === b.aimed &&
    a.linked === b.linked &&
    a.ringed === b.ringed &&
    a.grip === b.grip &&
    a.dimmed === b.dimmed &&
    a.fresh === b.fresh &&
    a.writer === b.writer &&
    a.links === b.links &&
    a.onOpenLink === b.onOpenLink &&
    a.going === b.going &&
    a.onOrigin === b.onOrigin &&
    a.mark === b.mark &&
    a.onResize === b.onResize
  );
}

const Card = memo(function Card({ data }: NodeProps<NoteNode>) {
  const { note, selected, focused, aimed, linked, grip, fresh, writer } = data;
  return (
    <div
      className="wb-node"
      data-note={note.id}
      data-aimed={aimed || undefined}
      data-linked={linked || undefined}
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
        selected={selected && !data.ringed}
        dimmed={data.dimmed}
        writer={writer && <NoteWriter {...writer} />}
        links={data.links}
        onOpenLink={data.onOpenLink}
        going={data.going}
        onOrigin={data.onOrigin}
        mark={data.mark}
      />
      {grip && (
        <i
          className="wb-grip nodrag nopan"
          onPointerDown={(event) => data.onResize(note, event)}
        />
      )}
    </div>
  );
}, areNotePropsEqual);

const NODE_TYPES = { note: Card };
const NONE: ReadonlySet<string> = new Set();

function placeNotes(
  items: readonly Note[],
  heights: ReadonlyMap<string, number>,
): Placed[] {
  return items.map((note) => ({
    id: note.id,
    group: note.group,
    box: {
      x: note.x,
      y: note.y,
      w: note.width,
      h: heights.get(note.id) ?? estimatedHeight(note),
    },
  }));
}

/** Follows a press until it is let go; a move under 3px is no drag. */
function follow(
  down: { clientX: number; clientY: number },
  move: (event: PointerEvent) => void,
  done: (moved: boolean, event: PointerEvent) => void,
) {
  let moved = false;
  const moving = (event: PointerEvent) => {
    moved ||=
      Math.hypot(event.clientX - down.clientX, event.clientY - down.clientY) >=
      3;
    if (moved) move(event);
  };
  const up = (event: PointerEvent) => {
    window.removeEventListener("pointermove", moving);
    window.removeEventListener("pointerup", up);
    done(moved, event);
  };
  window.addEventListener("pointermove", moving);
  window.addEventListener("pointerup", up);
}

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
  marked,
  onHeights,
  onOpen,
  onPlace,
  onShow,
  onMoved,
  groups,
  naming,
  onNamed,
  onConnect,
  onDrawn,
  going,
  onOrigin,
}: {
  /** The notes that go with the next message of the Chat beside the board. */
  going?: ReadonlySet<string> | undefined;
  onOrigin?: ((chatId: string) => void) | undefined;
  /** The note a search or Find led to, and its words. */
  marked: { id: string; words: string } | null;
  notes: readonly Note[];
  view: View;
  onView: (view: View) => void;
  /**
   * `card` is Scratchpad's card in the gallery; `note` places a note, `link`
   * draws a connector and `group` draws around notes.
   */
  mode: "card" | "select" | "hand" | "note" | "link" | "group";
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
  onOpenLink: ((link: NoteLink) => void) | undefined;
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
  groups: readonly Group[];
  /** The group whose name is being written. */
  naming: string | null;
  onNamed: (id: string, name: string) => void;
  onConnect: (from: string, to: string) => void;
  /** What the group tool drew around. */
  onDrawn: (ids: string[]) => void;
}) {
  const [drawing, setDrawing] = useState<Drawing | null>(null);
  const [lasso, setLasso] = useState<Box | null>(null);
  // Notes a drag is taking out of their group: its box closes behind them.
  const [lifted, setLifted] = useState(NONE);
  const placedNotes = useMemo(
    () => placeNotes(notes, heights),
    [notes, heights],
  );
  const connectors = useMemo(
    () =>
      notes.flatMap((note) =>
        (note.connects ?? []).map((to): [string, string] => [note.id, to]),
      ),
    [notes],
  );
  const ringed = wholeGroup(notes, selection);
  const aimedGroup = wholeGroup(notes, aimed);
  const single = selection.size === 1;
  // What a drag or resize started from: the way back.
  const saved = useRef<readonly Note[]>(notes);
  const dragging = useRef<Map<string, NoteChange>>(new Map());
  const zoom = view.z;
  const resize = useSteady((note: Note, down: React.PointerEvent) => {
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
  });
  const nodes = useMemo(() => {
    const onOpenLinkForMode = mode === "card" ? undefined : onOpenLink;
    return notes.map((note): NoteNode => {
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
          aimed: aimed.has(note.id) && !aimedGroup,
          linked: drawing?.to === note.id,
          ringed: ringed !== null && note.group === ringed,
          grip: selected && single && !written && mode === "select",
          dimmed: dimmed.has(note.id),
          fresh: fresh?.id === note.id ? fresh : null,
          writer: written,
          links: links.get(note.id),
          onOpenLink: onOpenLinkForMode,
          going: Boolean(going?.has(note.id)),
          onOrigin,
          mark: marked?.id === note.id ? marked.words : undefined,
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
    });
  }, [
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
    drawing?.to,
    ringed,
    aimedGroup,
    going,
    marked,
    onOpenLink,
    onOrigin,
    resize,
  ]);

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
      const taken = dragging.current;
      // A group carried whole keeps its box and moves with its notes.
      setLifted(
        new Set(
          saved.current
            .filter(
              (note) =>
                taken.has(note.id) &&
                saved.current.some(
                  (other) => other.group === note.group && !taken.has(other.id),
                ),
            )
            .map((note) => note.id),
        ),
      );
      onShow(places);
    }
  };
  const dropped = () => {
    if (!dragging.current.size) return;
    onMoved(
      regroup(
        [...dragging.current.values()],
        placeNotes(saved.current, heights),
      ),
      saved.current,
    );
    dragging.current = new Map();
    setLifted(NONE);
  };

  /* A group is picked up by its box: its notes move as one. */
  const moveGroup = useSteady((id: string, down: React.PointerEvent) => {
    if (down.button || mode !== "select") return;
    down.preventDefault();
    down.stopPropagation();
    const before = notes;
    const members = before.filter((note) => note.group === id);
    onSelection(new Set(members.map((note) => note.id)));
    const at = (event: PointerEvent) =>
      snapped(
        members.map((note) => ({
          id: note.id,
          x: note.x + (event.clientX - down.clientX) / zoom,
          y: note.y + (event.clientY - down.clientY) / zoom,
        })),
        before,
      );
    follow(
      down,
      (event) => onShow(at(event)),
      (moved, event) => moved && onMoved(at(event), before),
    );
  });
  const handleNamed = useSteady(onNamed);

  /* The connect and group tools take a press before the canvas can. */
  const press = (down: React.PointerEvent) => {
    if (down.button || (mode !== "link" && mode !== "group")) return;
    // A file opened from a note is shown over the board, not on it.
    if (!down.currentTarget.contains(down.target as Element)) return;
    const from = (down.target as Element).closest<HTMLElement>("[data-note]")
      ?.dataset["note"];
    if (mode === "link" && !from) return;
    // Cancelling the press also keeps React Flow's own drag from starting.
    down.preventDefault();
    down.stopPropagation();
    const frame = down.currentTarget.getBoundingClientRect();
    const on = (event: { clientX: number; clientY: number }) => ({
      x: (event.clientX - frame.left - view.x) / zoom,
      y: (event.clientY - frame.top - view.y) / zoom,
    });
    const boxes = placedNotes;
    if (mode === "link") {
      const under = (event: PointerEvent) => {
        const { x, y } = on(event);
        const to = boxes.find(
          (note) => note.id !== from && inside(note.box, x, y),
        )?.id;
        return { from: from!, x, y, ...(to && { to }) };
      };
      return follow(
        down,
        (event) => setDrawing(under(event)),
        (moved, event) => {
          setDrawing(null);
          const { to } = under(event);
          if (moved && to) onConnect(from!, to);
        },
      );
    }
    const start = on(down);
    let drawn: string[] = [];
    onSelection(NONE);
    follow(
      down,
      (event) => {
        const to = on(event);
        const x = Math.min(start.x, to.x);
        const y = Math.min(start.y, to.y);
        const w = Math.abs(to.x - start.x);
        const h = Math.abs(to.y - start.y);
        setLasso({
          x: x * zoom + view.x,
          y: y * zoom + view.y,
          w: w * zoom,
          h: h * zoom,
        });
        drawn = boxes
          .filter(
            ({ box }) =>
              box.x < x + w &&
              box.x + box.w > x &&
              box.y < y + h &&
              box.y + box.h > y,
          )
          .map((note) => note.id);
        onSelection(new Set(drawn));
      },
      (moved) => {
        setLasso(null);
        if (moved) onDrawn(drawn);
      },
    );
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
          if (mode === "link" || mode === "group") return;
          if (mode === "note") onPlace(event);
          else if (
            mode === "select" &&
            writer?.id !== node.id &&
            !(event.shiftKey || event.metaKey || event.ctrlKey)
          )
            onSelection(new Set([node.id]));
        },
        onPaneClick: (event) => {
          if (mode === "link" || mode === "group") return;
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
      onPointerDownCapture={press}
    >
      <BoardArrangement
        notes={placedNotes}
        connectors={connectors}
        groups={groups}
        lifted={lifted}
        faded={dimmed}
        selection={selection}
        ringed={ringed}
        aimed={aimedGroup}
        drawing={drawing}
        naming={naming}
        onNamed={handleNamed}
        onGroupDown={moveGroup}
      />
      {lasso && (
        <div
          className="wb-lasso"
          style={{
            left: lasso.x,
            top: lasso.y,
            width: lasso.w,
            height: lasso.h,
          }}
        />
      )}
    </ReactFlow>
  );
}
