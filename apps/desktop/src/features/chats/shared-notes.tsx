import { useContext, useEffect, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { BoardChatContext } from "@/features/chats/board-chat";
import { WhiteboardNavigation } from "@/features/documents/navigation";
import { ChevronDown, ChevronRight, X } from "@/lib/icons";
import type { ChatSharedNotes, SharedNote } from "@/features/chats/client";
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

function TrayNote({
  id,
  held,
  onRemove,
}: {
  id: string;
  /** How an edited message already shared it; that is what goes again. */
  held?: SharedNote | undefined;
  onRemove: (id: string) => void;
}) {
  const note = useRead(noteRead, id);
  const beside = useContext(BoardChatContext);
  const openBoard = useContext(WhiteboardNavigation);
  const boards = useRead(boardsRead, null);
  // Any other failure is passing: the note stays in the message.
  const gone = Boolean(
    !held &&
    (note.failure?.code === "not_found" ||
      (note.value &&
        boards.value &&
        !boards.value.some((board) => board.id === note.value!.board_id))),
  );
  const shown = held ?? note.value;
  // A note moved to Trash leaves the list, so nothing unseen is sent.
  useEffect(() => {
    if (gone) onRemove(id);
  }, [gone, id, onRemove]);
  if (gone || (!shown && !note.failure)) return null;
  return (
    <div className="chat-notes-row">
      <span className="chat-note-pin" data-color={shown?.color ?? undefined}>
        <DesktopIcon name="Note" size={14} />
      </span>
      {!shown ? (
        <span className="chat-notes-text">{note.failure?.title}</span>
      ) : beside && !held?.gone ? (
        <button
          type="button"
          className="chat-notes-text"
          onClick={() => openBoard?.({ note: id })}
        >
          {firstLine(shown.body)}
        </button>
      ) : (
        <span className="chat-notes-text">{firstLine(shown.body)}</span>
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
  held,
  onRemove,
}: {
  ids: string[];
  held: SharedNote[];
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
        <TrayNote
          key={id}
          id={id}
          held={held.find((note) => note.note_id === id)}
          onRemove={onRemove}
        />
      ))}
    </div>
  );
}

/** The notes a sent message shared, folded to their number. */
export function SentNotes({ notes }: { notes: ChatSharedNotes["notes"] }) {
  const [open, setOpen] = useState(false);
  const beside = useContext(BoardChatContext);
  const openBoard = useContext(WhiteboardNavigation);
  return (
    <>
      <button
        type="button"
        className="chat-sent-notes"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <DesktopIcon name="Note" size={14} />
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
                      onClick={() => openBoard?.({ note: note.note_id })}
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
