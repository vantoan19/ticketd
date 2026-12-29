import { useLayoutEffect, useRef, useState } from "react";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { useInlineImage } from "@/features/markdown/use-inline-image";
import { compactAgo } from "@/lib/format";
import type { BoardPreview, PreviewNote } from "./api";
import { CardMenuRows } from "./BoardMenus";
import { previewLayout, plainText } from "./board-card";
import { NoteCard } from "./NoteCard";

/** A card's width in a wide, middle and narrow window. */
const CARD_WIDTH = { wide: 374, mid: 306, slim: 456 };

type CardActions = {
  onOpen: (boardId: string) => void;
  onRename: (boardId: string) => void;
  onCopy: (boardId: string, name: string) => void;
  onTrash: (boardId: string, name: string) => void;
};

/** Named boards under Scratchpad, each a small drawing of its own layout. */
export function BoardCards({
  boards,
  size,
  ...actions
}: CardActions & {
  boards: readonly BoardPreview[];
  size: keyof typeof CARD_WIDTH;
}) {
  return (
    <div className="wb-boards">
      {boards.map((preview) => (
        <BoardCard
          key={preview.board.id}
          preview={preview}
          width={CARD_WIDTH[size]}
          {...actions}
        />
      ))}
    </div>
  );
}

const noteBody = ({ picture, text }: PreviewNote) =>
  [picture && `![](${picture})`, text].filter(Boolean).join("\n\n");

/**
 * A note's height follows its text, so it is measured: each is drawn once, out of
 * sight, as the board draws it.
 */
function useHeights(notes: readonly PreviewNote[]) {
  const [heights, setHeights] = useState<ReadonlyMap<string, number>>(
    new Map(),
  );
  const measure = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const drawn = measure.current?.querySelectorAll<HTMLElement>("[data-size]");
    if (drawn)
      setHeights(
        new Map(
          [...drawn].map((item) => [
            item.dataset["size"]!,
            (item.firstElementChild as HTMLElement).offsetHeight,
          ]),
        ),
      );
  }, [notes]);
  return { heights, measure };
}

function BoardCard({
  preview,
  width,
  onOpen,
  onRename,
  onCopy,
  onTrash,
}: CardActions & { preview: BoardPreview; width: number }) {
  const { board, count } = preview;
  const { heights, measure } = useHeights(preview.notes);
  const drawing = previewLayout(preview, heights, width);
  const open = () => onOpen(board.id);
  const rows = () => (
    <CardMenuRows
      todayId={board.id}
      onOpen={open}
      onRename={() => onRename(board.id)}
      onCopy={() => onCopy(board.id, board.name)}
      onTrash={() => onTrash(board.id, board.name)}
    />
  );
  const notes = `${count} ${count === 1 ? "note" : "notes"}`;
  return (
    <div className="wb-card">
      <ContextMenuTarget label="Board actions" ring="card" menu={rows}>
        <button
          type="button"
          className="wb-card-open"
          aria-label={`${board.name}, ${notes}`}
          onClick={open}
        >
          <span className="wb-preview">
            {drawing.groups.map((box) => (
              <i
                key={`${box.x} ${box.y}`}
                className="wb-pg"
                style={{
                  left: box.x,
                  top: box.y,
                  width: box.w,
                  height: box.h,
                }}
              />
            ))}
            {drawing.notes.map(({ note, ...box }) => (
              <span
                key={note.id}
                className="wb-pn"
                data-color={note.color ?? undefined}
                data-picture={note.picture ? "" : undefined}
                style={{
                  left: box.x,
                  top: box.y,
                  width: box.w,
                  height: box.h,
                }}
              >
                {note.picture ? (
                  <PreviewPicture uri={note.picture} />
                ) : (
                  <span style={{ WebkitLineClamp: box.lines }}>
                    {plainText(note.text)}
                  </span>
                )}
              </span>
            ))}
            {drawing.d && (
              <svg width="1" height="1" aria-hidden="true">
                <path d={drawing.d} />
              </svg>
            )}
          </span>
          <span className="wb-cap">
            <b>{board.name}</b>
            <small>
              {count
                ? `${notes} · ${compactAgo(preview.changed_at) ?? ""}`
                : "No notes"}
            </small>
          </span>
        </button>
      </ContextMenuTarget>
      <span className="wb-card-more">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <IconButton
              label={`${board.name} actions`}
              tooltipLabel="More"
              size="icon-compact"
            >
              <DesktopIcon name="MoreHorizontal" />
            </IconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="w-64">
            {rows()}
          </DropdownMenuContent>
        </DropdownMenu>
      </span>
      <div ref={measure} className="wb-measure" aria-hidden="true" inert>
        {preview.notes.map((note) => (
          <div key={note.id} data-size={note.id}>
            <NoteCard
              selected={false}
              note={{
                ...note,
                board_id: board.id,
                body: noteBody(note),
                x: 0,
                y: 0,
                created_at: "",
              }}
            />
          </div>
        ))}
      </div>
    </div>
  );
}

function PreviewPicture({ uri }: { uri: string }) {
  const { url } = useInlineImage(uri);
  return url ? <img src={url} alt="" /> : null;
}
