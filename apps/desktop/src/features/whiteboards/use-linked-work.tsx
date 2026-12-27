import { useMemo, useRef, useState } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { DocumentEditor } from "@/features/documents/DocumentEditor";
import { requestNewTicket } from "@/features/tickets/new-ticket-request";
import { useRead, useWrote } from "@/lib/workspace-reads";
import type { Note } from "./api";
import {
  fromNote,
  noteLinksRead,
  setNoteLink,
  type NoteLink,
} from "./note-links";

type Made = Pick<NoteLink, "kind" | "record_id" | "label" | "title">;
const NONE: readonly NoteLink[] = [];

/**
 * A board's linked work: what each note made, and making a ticket or Document
 * from one. The note stays as it is.
 */
export function useLinkedWork({
  boardId,
  boardName,
  open,
  onMade,
}: {
  boardId: string;
  boardName: string;
  /** Opens the record beside the board. */
  open: (link: Made) => void;
  /** A link the person just made, so Undo can take it off again. */
  onMade: (noteId: string, recordId: string, boardId: string) => void;
}) {
  const statusLine = useStatusLine();
  const wrote = useWrote();
  const links = useRead(noteLinksRead, boardId).value;
  const byNote = useMemo(() => {
    const map = new Map<string, NoteLink[]>();
    for (const link of links ?? NONE)
      map.set(link.note_id, [...(map.get(link.note_id) ?? []), link]);
    return map;
  }, [links]);

  const said = (message: string, record: Made) =>
    statusLine.show({
      message,
      action: { label: "Open", run: () => open(record) },
    });

  const [writing, setWriting] = useState<{
    note: Note;
    board: string;
    key: number;
  } | null>(null);
  const made = useRef<Made | null>(null);

  return {
    byNote,
    createTicket(note: Note) {
      const { title, body } = fromNote(note.body);
      // A later tag on notes comes along.
      const { tags } = note as Note & { tags?: string[] };
      requestNewTicket({
        title,
        body: [body, `From ${boardName}`].filter(Boolean).join("\n\n"),
        tags: tags ?? [],
        note: note.id,
        onLinked: (reference) => {
          onMade(note.id, reference, boardId);
          said(`Created ${reference}`, {
            kind: "ticket",
            record_id: reference,
            label: reference,
            title,
          });
          void wrote();
        },
      });
    },
    createDocument(note: Note) {
      made.current = null;
      setWriting((now) => ({ note, board: boardId, key: (now?.key ?? 0) + 1 }));
    },
    editor: writing && (
      <DocumentEditor
        key={writing.key}
        initial={null}
        seed={{
          owner: `document:note:${writing.note.id}`,
          ...fromNote(writing.note.body),
          // Part of the save: the draft is kept until the note has its link.
          link: async (document) => {
            await setNoteLink(writing.note.id, document.id, true);
            if (!made.current)
              onMade(writing.note.id, document.id, writing.board);
            made.current = {
              kind: "document",
              record_id: document.id,
              label: document.heading ?? "",
              title: document.heading ?? "",
            };
          },
        }}
        onClose={() => {
          setWriting(null);
          if (made.current)
            said(`Created “${made.current.title}”`, made.current);
        }}
      />
    ),
  };
}
