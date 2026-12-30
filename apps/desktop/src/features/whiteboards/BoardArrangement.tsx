import { memo, useEffect, useRef } from "react";
import { ViewportPortal } from "@xyflow/react";
import type { Group } from "./api";
import { wells, wire, type Placed } from "./arrange";
import type { Box } from "./board-view";
import "./arrangement.css";

/** A connector being dragged: from a note to the pointer, or to the note under it. */
export type Drawing = { from: string; x: number; y: number; to?: string };

/**
 * A board's groups and connectors, on the canvas under its notes. `notes` are
 * where they are drawn now; `lifted` are those being dragged out of a group.
 */
export const BoardArrangement = memo(function BoardArrangement({
  notes,
  connectors,
  groups,
  lifted,
  faded,
  selection,
  ringed,
  aimed,
  drawing,
  naming,
  onNamed,
  onGroupDown,
}: {
  notes: readonly Placed[];
  connectors: readonly [string, string][];
  groups: readonly Group[];
  lifted: ReadonlySet<string>;
  /** The notes a tag filter leaves out. */
  faded: ReadonlySet<string>;
  selection: ReadonlySet<string>;
  /** The wholly selected group, and the one a right-click menu acts on. */
  ringed: string | null;
  aimed: string | null;
  drawing: Drawing | null;
  naming: string | null;
  onNamed: (id: string, name: string) => void;
  onGroupDown: (id: string, event: React.PointerEvent) => void;
}) {
  const boxes = wells(notes.filter((note) => !lifted.has(note.id)));
  const found = new Map(notes.map((note) => [note.id, note.box]));
  const plain = { d: "", head: "" };
  const hot = { d: "", head: "" };
  const add = (into: typeof plain, from: Box, to: Box) => {
    const path = wire(from, to);
    into.d += path.d;
    into.head += path.head;
  };
  for (const [from, to] of connectors) {
    const a = found.get(from);
    const z = found.get(to);
    if (a && z)
      add(selection.has(from) || selection.has(to) ? hot : plain, a, z);
  }
  const start = drawing && found.get(drawing.from);
  if (start)
    add(
      hot,
      start,
      found.get(drawing.to ?? "") ?? { x: drawing.x, y: drawing.y, w: 0, h: 0 },
    );
  return (
    <ViewportPortal>
      <div className="wb-arrangement">
        {groups.map((group) => {
          const box = boxes.get(group.id);
          return (
            box && (
              <div
                key={group.id}
                className="wb-group"
                data-group={group.id}
                data-ring={ringed === group.id || undefined}
                data-aimed={aimed === group.id || undefined}
                data-dimmed={
                  (faded.size > 0 &&
                    !notes.some(
                      (note) => note.group === group.id && !faded.has(note.id),
                    )) ||
                  undefined
                }
                style={{
                  left: box.x,
                  top: box.y,
                  width: box.w,
                  height: box.h,
                }}
                onPointerDown={(event) => onGroupDown(group.id, event)}
              >
                {naming === group.id ? (
                  <GroupName
                    name={group.name}
                    onDone={(name) => onNamed(group.id, name)}
                  />
                ) : (
                  <b>{group.name}</b>
                )}
              </div>
            )
          );
        })}
        <svg className="wb-wires" aria-hidden="true">
          <path d={plain.d} />
          <path d={plain.head} />
          <path className="wb-hot" d={hot.d} />
          <path className="wb-hot" d={hot.head} />
        </svg>
      </div>
    </ViewportPortal>
  );
});

/** A group's name, changed where it is read. A press anywhere else ends it. */
function GroupName({
  name,
  onDone,
}: {
  name: string;
  onDone: (name: string) => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    // After a menu has handed focus back to what opened it.
    const timer = setTimeout(() => {
      input.current?.focus({ preventScroll: true });
      input.current?.select();
    });
    const pressed = (event: PointerEvent) => {
      if (event.target !== input.current) input.current?.blur();
    };
    document.addEventListener("pointerdown", pressed, true);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("pointerdown", pressed, true);
    };
  }, []);
  return (
    <input
      ref={input}
      aria-label="Group name"
      className="nodrag nopan"
      defaultValue={name}
      onPointerDown={(event) => event.stopPropagation()}
      onBlur={(event) => onDone(event.target.value)}
      onKeyDown={(event) => {
        if (event.key !== "Enter" && event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        event.currentTarget.blur();
      }}
    />
  );
}
