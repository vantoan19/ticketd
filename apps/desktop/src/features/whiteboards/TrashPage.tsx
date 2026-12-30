import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureState } from "@/components/ui/failure-alert";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { emptyCopy } from "@/lib/empty-copy-views";
import { compactAgo } from "@/lib/format";
import { useRead } from "@/lib/workspace-reads";
import { trashRead, type Trashed } from "./api";
import { plainText } from "./board-card";
import { useElementSize } from "./use-element-size";
import { padSize } from "./pad-seat";
import "./trash.css";

/** Whiteboards' own Trash: boards, and notes whose board is not in it. */
export function TrashPage({
  onBack,
  onOpenBoard,
  onRestore,
}: {
  onBack: () => void;
  onOpenBoard: (boardId: string) => void;
  onRestore: (item: Trashed) => void;
}) {
  const trash = useRead(trashRead, null);
  const [ref, size] = useElementSize<HTMLDivElement>();
  const empty = emptyCopy("whiteboards-trash");
  return (
    <div ref={ref} className="wb-trash" data-size={padSize(size.w)}>
      <PaneHeader
        title="Trash"
        count={
          trash.value && trash.value.length > 0 ? (
            <Count>{trash.value.length}</Count>
          ) : null
        }
        leading={
          <ReturnCrumb
            origin="Whiteboards"
            iconOnly={padSize(size.w) === "slim"}
            arrowSize={14}
            onReturn={onBack}
          />
        }
      />
      {trash.value === undefined && trash.failure ? (
        <FailureState
          failure={trash.failure}
          onRetry={() => void trash.retry()}
        />
      ) : trash.value?.length === 0 ? (
        <div className="wb-trash-none">
          <EmptyState
            anchor="center"
            icon={<DesktopIcon name="Trash2" size={20} />}
            title={empty.title}
            description={empty.sentence}
          />
        </div>
      ) : (
        <ul className="wb-trash-rows" aria-label="Trash">
          {trash.value?.map((item) => (
            <Row
              key={item.note?.id ?? item.board.id}
              item={item}
              onOpenBoard={onOpenBoard}
              onRestore={onRestore}
            />
          ))}
        </ul>
      )}
    </div>
  );
}

/** A note as one line: its words without their marks. */
const line = (body: string) =>
  plainText(body.replace(/!\[[^\]]*\]\([^)]*\)/g, "")).trim() || "Picture";

function Row({
  item,
  onOpenBoard,
  onRestore,
}: {
  item: Trashed;
  onOpenBoard: (boardId: string) => void;
  onRestore: (item: Trashed) => void;
}) {
  const { board, note, count } = item;
  const title = note ? line(note.body) : board.name;
  const ago = compactAgo(item.trashed_at);
  const text = (
    <>
      <DesktopIcon name={note ? "Note" : "Whiteboard"} size={14} />
      <span className="wb-trash-main">{title}</span>
      <span className="wb-trash-where">
        {note ? board.name : `${count} ${count === 1 ? "note" : "notes"}`}
      </span>
      <span className="wb-trash-when">{ago === "now" ? "Now" : ago}</span>
    </>
  );
  return (
    <li className="wb-trash-row">
      {/* A board opens read-only; a note has nowhere of its own to open. */}
      {note ? (
        <div className="wb-trash-open">{text}</div>
      ) : (
        <button
          type="button"
          className="wb-trash-open"
          onClick={() => onOpenBoard(board.id)}
        >
          {text}
        </button>
      )}
      <Button
        variant="outline"
        size="compact"
        aria-label={note ? "Restore this note" : `Restore ${board.name}`}
        onClick={() => onRestore(item)}
      >
        Restore
      </Button>
    </li>
  );
}
