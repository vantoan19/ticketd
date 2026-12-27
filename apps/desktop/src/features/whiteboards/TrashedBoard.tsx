import { useEffect, useEffectEvent, useMemo, useState } from "react";
import { overlays, typing } from "@/app/use-command-keys";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { useRead } from "@/lib/workspace-reads";
import { linksByNote, noteLinksRead } from "./note-links";
import { boardGroupsRead, boardNotesRead, type Board } from "./api";
import { ZoomBar } from "./BoardChrome";
import { NoteCanvas } from "./NoteCanvas";
import { FindOnBoard } from "./Find";
import { leftOut } from "./note-tags";
import { TagFilterButton, TagFilterLine } from "./TagFilter";
import {
  fitView,
  estimatedHeight,
  revealView,
  zoomView,
  ZOOM,
  type View,
} from "./board-view";
import { padSize } from "./pad-seat";
import { useElementSize } from "./use-element-size";
import "./whiteboards.css";
import "./trash.css";

/** A board in Trash opens a little lower, so its notice covers no note. */
const UNDER: View = { x: 0, y: 28, z: 1 };
const NONE: ReadonlySet<string> = new Set();
const nothing = () => {};

/** A board in Trash: every note in place, nothing to change. */
export function TrashedBoard({
  board,
  active,
  onBack,
  onRestore,
}: {
  board: Board;
  /** Whether the page is on screen: its keys work only then. */
  active: boolean;
  onBack: () => void;
  /** With the view, so restoring moves nothing. */
  onRestore: (view: View) => void;
}) {
  const notes = useRead(boardNotesRead, board.id);
  const list = useMemo(() => notes.value ?? [], [notes.value]);
  const links = useRead(noteLinksRead, board.id).value;
  const groups = useRead(boardGroupsRead, board.id).value;
  const byNote = useMemo(() => linksByNote(links), [links]);
  const [ref, size] = useElementSize<HTMLDivElement>();
  const [view, setView] = useState(UNDER);
  const [tags, setTags] = useState<string[]>([]);
  const [selection, setSelection] = useState(NONE);
  const faded = useMemo(() => leftOut(list, tags), [list, tags]);
  const matches = list.filter((note) => !faded.has(note.id));
  // The line of filters takes its height off the canvas; notes stay put.
  const filter = (next: string[]) => {
    const line = Number(next.length > 0) - Number(tags.length > 0);
    if (line) setView({ ...view, y: view.y - line * 44 });
    setTags(next);
    setSelection(NONE);
  };
  const [heights, setHeights] = useState<ReadonlyMap<string, number>>(
    () => new Map(),
  );
  const narrow = padSize(size.w);
  const slim = narrow === "slim";
  const count = list.length;
  const [finding, setFinding] = useState<string | null>(null);
  const [marked, setMarked] = useState<{ id: string; words: string } | null>(
    null,
  );
  const boxes = (items: typeof list) =>
    items.map((note) => ({
      x: note.x,
      y: note.y,
      w: note.width,
      h: heights.get(note.id) ?? estimatedHeight(note),
    }));
  const onKey = useEffectEvent((event: KeyboardEvent) => {
    const from = event.target as HTMLElement;
    if (from.closest?.(`${overlays}, [data-tabs-panel]`)) return;
    const mod = event.metaKey || event.ctrlKey;
    // The keys that only move the view work here as on any board.
    const onCanvas =
      from === document.body || Boolean(from.closest?.(".wb-canvas"));
    const still = mod || event.altKey;
    const step = (event.shiftKey ? 32 : 8) * 6;
    if (mod && event.key.toLowerCase() === "f") {
      event.preventDefault();
      setMarked(null);
      setFinding("");
    } else if (event.key === "Escape") setMarked(null);
    else if (still || from.closest?.(typing)) return;
    else if (event.key.startsWith("Arrow") && onCanvas) {
      event.preventDefault();
      const x = { ArrowLeft: -step, ArrowRight: step }[event.key] ?? 0;
      const y = { ArrowUp: -step, ArrowDown: step }[event.key] ?? 0;
      setView({ ...view, x: view.x - x, y: view.y - y });
    } else if (event.key === "+" || event.key === "=") zoom(view.z * ZOOM.step);
    else if (event.key === "-") zoom(view.z / ZOOM.step);
    else if (event.key === "0") fit();
  });
  useEffect(() => {
    if (!active) return;
    const listen = (event: KeyboardEvent) => onKey(event);
    window.addEventListener("keydown", listen);
    return () => window.removeEventListener("keydown", listen);
  }, [active]);
  const zoom = (z: number) => setView(zoomView(view, z, size));
  const fit = () => setView(fitView(boxes(list), size));
  return (
    <div className="wb-trashed">
      <PaneHeader
        title={board.name}
        count={
          count > 0 && (
            <Count>
              {tags.length ? `${matches.length} of ${count}` : count}
            </Count>
          )
        }
        leading={
          <ReturnCrumb
            origin="Trash"
            iconOnly={slim}
            arrowSize={14}
            onReturn={onBack}
          />
        }
        actions={
          <>
            <FindOnBoard
              query={finding}
              onQuery={(query) => {
                setFinding(query);
                if (query === "") setMarked(null);
              }}
              notes={list}
              slim={slim}
              onChoose={(note, words) => {
                setFinding(null);
                setMarked({ id: note.id, words });
                setView(revealView(boxes([note]), view, size, false));
              }}
            />
            <TagFilterButton notes={list} on={tags} onChange={filter} />
          </>
        }
      />
      <TagFilterLine
        on={tags}
        onChange={filter}
        select={{
          count: matches.length,
          run: () => setSelection(new Set(matches.map((note) => note.id))),
        }}
      />
      <div ref={ref} className="wb-body" data-size={narrow} data-plain>
        <div className="wb-gallery">
          <section className="wb-pad" aria-label={`${board.name} notes`}>
            <div
              className="wb-desk"
              onPointerDownCapture={() => setMarked(null)}
            >
              <NoteCanvas
                notes={list}
                view={view}
                onView={setView}
                mode="hand"
                selection={selection}
                onSelection={nothing}
                focused={null}
                aimed={NONE}
                dimmed={faded}
                fresh={null}
                writer={null}
                heights={heights}
                marked={marked}
                links={byNote}
                // Read-only: what a note made is named, not opened.
                onOpenLink={undefined}
                onHeights={(measured) =>
                  setHeights((now) => new Map([...now, ...measured]))
                }
                onOpen={nothing}
                onPlace={nothing}
                onShow={nothing}
                onMoved={nothing}
                groups={groups ?? []}
                naming={null}
                onNamed={nothing}
                onConnect={nothing}
                onDrawn={nothing}
              />
            </div>
          </section>
        </div>
        <div className="wb-gone" role="status">
          <span>
            {`In Trash. Its ${count} ${count === 1 ? "note is" : "notes are"} kept.`}
          </span>
          <Button size="compact" onClick={() => onRestore(view)}>
            <DesktopIcon name="RotateCcw" size={14} />
            Restore
          </Button>
        </div>
        <ZoomBar zoom={view.z} slim={slim} onZoom={zoom} onFit={fit} />
      </div>
    </div>
  );
}
