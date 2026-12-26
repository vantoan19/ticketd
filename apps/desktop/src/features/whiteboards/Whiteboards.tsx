import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import { useRead } from "@/lib/workspace-reads";
import { boardNotesRead, boardsRead, SCRATCHPAD_BOARD_ID } from "./api";
import { NoteCard } from "./NoteCard";
import { padSeat, padSize } from "./pad-seat";
import "./whiteboards.css";

/** A note to bring into view; the key changes each time it is asked for. */
export type NoteTarget = { noteId: string; key: number };

/**
 * The gallery: Scratchpad's desk with its notes. The sheet to write on, the
 * named boards and the header's controls arrive with their own tickets.
 */
export function Whiteboards({ target }: { target?: NoteTarget | undefined }) {
  const boards = useRead(boardsRead, null);
  const notes = useRead(boardNotesRead, SCRATCHPAD_BOARD_ID);
  const gallery = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const element = gallery.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      const next = entry?.contentRect.width ?? 0;
      if (next > 0) setWidth(next);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    if (target) gallery.current?.scrollTo?.({ top: 0 });
  }, [target]);

  const size = padSize(width);
  const list = notes.value ?? [];
  const seat = padSeat(list, size);
  const failed = [boards, notes].find(
    (state) => state.value === undefined && state.failure,
  );
  return (
    <section className="wb-pane" aria-label="Whiteboards">
      <PaneHeader
        title="Whiteboards"
        count={boards.value && <Count>{boards.value.length}</Count>}
        actions={
          <>
            {/* Search, filters, the menu and new boards arrive with their tickets. */}
            <IconButton label="Search whiteboards">
              <DesktopIcon name="Search" />
            </IconButton>
            <IconButton label="Filter notes">
              <DesktopIcon name="ListFilter" />
            </IconButton>
            <IconButton label="More">
              <DesktopIcon name="MoreHorizontal" />
            </IconButton>
            <span className="wb-new">
              <Button variant="default" size="sm">
                <DesktopIcon name="Plus" size="inherit" />
                <span>New board</span>
              </Button>
            </span>
          </>
        }
      />
      <div className="wb-gallery" ref={gallery} data-size={size}>
        {failed?.failure ? (
          <FailureState
            failure={failed.failure}
            onRetry={() => void failed.retry()}
          />
        ) : (
          <>
            <section className="wb-pad" aria-label="Scratchpad">
              <div
                className="wb-desk"
                style={
                  {
                    "--wb-x": `${seat.x}px`,
                    "--wb-y": `${seat.y}px`,
                    "--wb-z": seat.z,
                  } as React.CSSProperties
                }
              >
                <div
                  className="wb-world"
                  style={{
                    transform: `translate(${seat.x}px, ${seat.y}px) scale(${seat.z})`,
                  }}
                >
                  {list.map((note) => (
                    <NoteCard
                      key={note.id}
                      note={note}
                      selected={note.id === target?.noteId}
                    />
                  ))}
                </div>
              </div>
              <div className="wb-label">
                <h2>Scratchpad</h2>
                {notes.value && <Count>{list.length}</Count>}
                <span className="wb-fill" />
                {/* Opening the board arrives with its ticket. */}
                <IconButton label="Open Scratchpad" size="icon-compact">
                  <DesktopIcon name="Maximize2" />
                </IconButton>
              </div>
            </section>
            <div className="wb-over" />
          </>
        )}
      </div>
    </section>
  );
}
