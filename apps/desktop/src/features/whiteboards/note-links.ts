import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { projectStatusRefZodSchema as projectStatusRefSchema } from "@/lib/api/zod-shared";
import { lazySchema } from "@/lib/api/lazy-schema";
import { TITLE_MAX_LENGTH } from "@/lib/limits";
import { read } from "@/lib/workspace-reads";
import { plainText } from "./board-card";

const linkSchema = lazySchema(() =>
  z.object({
    note_id: z.string(),
    kind: z.enum(["ticket", "document"]),
    record_id: z.string(),
    /** A ticket's reference, or a Document's heading. */
    label: z.string(),
    title: z.string(),
    status: z.string().nullable(),
    project_status: projectStatusRefSchema.optional(),
    trashed: z.boolean(),
  }),
);

/** A ticket or Document made from a note, as the note shows it. */
export type NoteLink = z.infer<typeof linkSchema>;

export const noteLinksRead = read({
  key: "board-note-links",
  call: async (boardId: string) =>
    z.array(linkSchema).parse(await invoke("board_note_links", { boardId })),
  failure: "load what was made from the notes",
});

/** `record` is a ticket's reference or ID, or a Document's ID. */
export const setNoteLink = async (
  noteId: string,
  record: string,
  linked: boolean,
) =>
  void (await invoke("set_note_link", {
    noteId,
    record,
    linked,
    requestId: crypto.randomUUID(),
  }));

/** A line that is only a file, such as a recording from Quick Capture. */
const FILE_LINE = /^\s*\[.*\]\(ticketd:\/\/attachment\/\S*\)\s*$/;

/**
 * A note as the start of a ticket or Document: its first line of text is the
 * title, and everything else, pictures and files included, is the body.
 */
export function fromNote(markdown: string) {
  const lines = markdown.split("\n");
  const titleOf = (line: string) =>
    /^\s*(!\[|```|~~~)/.test(line) || FILE_LINE.test(line)
      ? ""
      : plainText(line.trim().replace(/^#{1,6}\s+/, ""));
  const at = lines.findIndex((line) => titleOf(line));
  const title = at < 0 ? "" : titleOf(lines[at]!);
  // A first line longer than a title can be stays whole in the body.
  const long = title.length > TITLE_MAX_LENGTH;
  return {
    title: title.slice(0, TITLE_MAX_LENGTH),
    body: lines
      .filter((_, index) => long || index !== at)
      .join("\n")
      .replace(/^\s*\n/, "")
      .trimEnd(),
  };
}

/** Each note's links, to show under its text. */
export function linksByNote(links: readonly NoteLink[] | undefined) {
  const map = new Map<string, NoteLink[]>();
  for (const link of links ?? [])
    map.set(link.note_id, [...(map.get(link.note_id) ?? []), link]);
  return map;
}
