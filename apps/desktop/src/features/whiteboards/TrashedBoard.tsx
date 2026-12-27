import { useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { useRead } from "@/lib/workspace-reads";
import { linksByNote, noteLinksRead } from "./note-links";
import { boardGroupsRead, boardNotesRead, type Board } from "./api";
import { ZoomBar } from "./BoardChrome";
import { chordKeys } from "./chord";
import { NoteCanvas } from "./NoteCanvas";
import { fitView, estimatedHeight, zoomView, type View } from "./board-view";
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
  onBack,
  onRestore,
}: {
  board: Board;
  onBack: () => void;
  /** With the view, so restoring moves nothing. */
  onRestore: (view: View) => void;
}) {
  const notes = useRead(boardNotesRead, board.id);
  const list = notes.value ?? [];
  const links = useRead(noteLinksRead, board.id).value;
  const groups = useRead(boardGroupsRead, board.id).value;
  const byNote = useMemo(() => linksByNote(links), [links]);
  const [ref, size] = useElementSize<HTMLDivElement>();
  const [view, setView] = useState(UNDER);
  const [heights, setHeights] = useState<ReadonlyMap<string, number>>(
    () => new Map(),
  );
  const narrow = padSize(size.w);
  const slim = narrow === "slim";
  const count = list.length;
  const zoom = (z: number) => setView(zoomView(view, z, size));
  return (
    <div className="wb-trashed">
      <PaneHeader
        title={board.name}
        count={count > 0 && <Count>{count}</Count>}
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
            {/* Find and filters arrive with their tickets. */}
            <IconButton label="Find on this board" shortcut={chordKeys("F")}>
              <DesktopIcon name="Search" />
            </IconButton>
            <IconButton label="Filter by tag">
              <DesktopIcon name="ListFilter" />
            </IconButton>
          </>
        }
      />
      <div ref={ref} className="wb-body" data-size={narrow} data-plain>
        <div className="wb-gallery">
          <section className="wb-pad" aria-label={`${board.name} notes`}>
            <div className="wb-desk">
              <NoteCanvas
                notes={list}
                view={view}
                onView={setView}
                mode="hand"
                selection={NONE}
                onSelection={nothing}
                focused={null}
                aimed={NONE}
                fresh={null}
                writer={null}
                heights={heights}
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
        <ZoomBar
          zoom={view.z}
          slim={slim}
          onZoom={zoom}
          onFit={() =>
            setView(
              fitView(
                list.map((note) => ({
                  x: note.x,
                  y: note.y,
                  w: note.width,
                  h: heights.get(note.id) ?? estimatedHeight(note),
                })),
                size,
              ),
            )
          }
        />
      </div>
    </div>
  );
}
