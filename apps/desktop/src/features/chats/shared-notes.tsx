import { useContext, useEffect, useState, type SVGProps } from "react";
import { IconButton } from "@/components/ui/icon-button";
import { BoardChatContext } from "@/features/chats/board-chat";
import { ChevronDown, ChevronRight, X } from "@/lib/icons";
import type { ChatSharedNotes } from "@/features/chats/client";
import { boardsRead, noteRead } from "@/features/whiteboards/api";
import { useRead } from "@/lib/workspace-reads";
import "./shared-notes.css";

/** A note's words without their Markdown, on one line. */
const plain = (body: string) =>
  body
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/^#{1,3}\s+/gm, "")
    .replace(/^[-*]\s+/gm, "")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .trim()
    .replace(/\s*\n+\s*/g, " · ");

const firstLine = (body: string) =>
  body.split("\n").map(plain).find(Boolean) ?? "Image";

function NoteIcon(props: SVGProps<SVGSVGElement>) {
  return (
    <svg
      width="14"
      height="14"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      {...props}
    >
      <path d="M14.25 21H7.05A4.05 4.05 0 0 1 3 16.95V7.05A4.05 4.05 0 0 1 7.05 3H16.95A4.05 4.05 0 0 1 21 7.05V14.25Q21 15.45 20.15 16.3L16.3 20.15Q15.45 21 14.25 21Z" />
      <path d="M14.4 20.8V17.4A3 3 0 0 1 17.4 14.4H20.8" />
    </svg>
  );
}

function TrayNote({
  id,
  onRemove,
}: {
  id: string;
  onRemove: (id: string) => void;
}) {
  const note = useRead(noteRead, id);
  const beside = useContext(BoardChatContext);
  const boards = useRead(boardsRead, null);
  const gone = Boolean(
    note.failure ||
    (note.value &&
      boards.value &&
      !boards.value.some((board) => board.id === note.value!.board_id)),
  );
  // A note moved to Trash leaves the list, so nothing unseen is sent.
  useEffect(() => {
    if (gone) onRemove(id);
  }, [gone, id, onRemove]);
  if (!note.value) return null;
  return (
    <div className="chat-notes-row">
      <span
        className="chat-note-pin"
        data-color={note.value.color ?? undefined}
      >
        <NoteIcon />
      </span>
      {beside ? (
        <button
          type="button"
          className="chat-notes-text"
          onClick={() => beside.show(id)}
        >
          {firstLine(note.value.body)}
        </button>
      ) : (
        <span className="chat-notes-text">{firstLine(note.value.body)}</span>
      )}
      <IconButton
        type="button"
        size="icon-row-action"
        label="Leave this note out"
        onClick={() => onRemove(id)}
      >
        <X aria-hidden />
      </IconButton>
    </div>
  );
}

/** What goes with the next message. */
export function ComposerNotes({
  ids,
  onRemove,
}: {
  ids: string[];
  onRemove: (id: string) => void;
}) {
  if (ids.length === 0) return null;
  return (
    <div
      className="chat-notes-tray"
      role="group"
      aria-label="Goes with your next message"
    >
      {ids.map((id) => (
        <TrayNote key={id} id={id} onRemove={onRemove} />
      ))}
    </div>
  );
}

/** The notes a sent message shared, folded to their number. */
export function SentNotes({ notes }: { notes: ChatSharedNotes["notes"] }) {
  const [open, setOpen] = useState(false);
  const beside = useContext(BoardChatContext);
  return (
    <>
      <button
        type="button"
        className="chat-sent-notes"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <NoteIcon />
        {notes.length === 1 ? "1 note" : `${notes.length} notes`}
        {open ? <ChevronDown aria-hidden /> : <ChevronRight aria-hidden />}
      </button>
      {open && (
        <div className="chat-note-snapshots">
          {notes.map((note) => (
            <div key={note.note_id} data-color={note.color ?? undefined}>
              {plain(note.body) || "Image"}
              {note.changed && (
                <small>
                  Edited since
                  {beside && (
                    <button
                      type="button"
                      onClick={() => beside.show(note.note_id)}
                    >
                      Show note
                    </button>
                  )}
                </small>
              )}
              {note.gone && <small>In Trash</small>}
            </div>
          ))}
        </div>
      )}
    </>
  );
}
