import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import {
  ticketTagColors,
  type TicketTagIcon,
} from "@/lib/api/ticket-tag-groups";
import { read } from "@/lib/workspace-reads";
import { noteSchema } from "./api";

const choiceSchema = lazySchema(() =>
  z.object({
    name: z.string(),
    color: z.enum(ticketTagColors).default("neutral"),
    icon: z.custom<TicketTagIcon>().optional(),
    /** A value of a group such as Type: never offered on a note. */
    grouped: z.boolean().default(false),
    /** A note that shows has it. */
    used: z.boolean().default(false),
  }),
);
export type NoteTagChoice = z.infer<typeof choiceSchema>;

/** Every tag of the Workspace, oldest first. */
export const noteTagsRead = read({
  key: "note-tags",
  call: async () => z.array(choiceSchema).parse(await invoke("list_note_tags")),
  failure: "load tags",
});

/** The notes with all of these tags, from every board. */
export const taggedNotesRead = read({
  key: "tagged-notes",
  call: async (tags: string) =>
    z
      .array(
        z.object({
          note: noteSchema,
          board: z.string(),
          changed_at: z.string(),
        }),
      )
      .parse(
        await invoke("tagged_notes", { tags: JSON.parse(tags) as string[] }),
      ),
  failure: "filter notes",
});
export type TaggedNote = NonNullable<
  Awaited<ReturnType<typeof taggedNotesRead.call>>
>[number];

/** Puts a tag on notes or takes it off; returns the notes that changed. */
export const tagNotes = async (
  ids: readonly string[],
  tag: string,
  present: boolean,
  /** Undo and Redo put back what was there, grouped since or not. */
  restore = false,
) =>
  z.array(noteSchema).parse(
    await invoke("tag_notes", {
      ids,
      tag,
      present,
      restore,
      requestId: crypto.randomUUID(),
    }),
  );

/** A tag's name as the core stores it. */
export const tagName = (typed: string) => typed.trim().toLowerCase();

/** The `#` word being typed, ending at the caret. A number is not a tag. */
export function hashAt(textBeforeCaret: string) {
  const match = /(?:^|\s)#([^\s#.,;:!?]*)$/.exec(textBeforeCaret);
  if (!match || /^\d/.test(match[1]!)) return null;
  return match[1]!;
}

export type HashOption = NoteTagChoice & { create?: boolean };

/** At most five: the tags that hold what was typed, then making it. */
export function hashOptions(
  query: string,
  tags: readonly NoteTagChoice[],
  have: readonly string[],
): HashOption[] {
  const needle = query.toLowerCase();
  const options: HashOption[] = tags
    .filter(
      (tag) =>
        !tag.grouped && tag.name.includes(needle) && !have.includes(tag.name),
    )
    .sort((a, b) => a.name.indexOf(needle) - b.name.indexOf(needle));
  if (needle && !tags.some((tag) => tag.name === needle))
    options.push({
      name: needle,
      color: "neutral",
      grouped: false,
      used: false,
      create: true,
    });
  return options.slice(0, 5);
}

/** `text` without the `#query` that ends at `caret`. */
export function cutHash(text: string, caret: number, query: string) {
  const start = caret - query.length - 1;
  const left = text.slice(0, start);
  const right = text.slice(caret);
  const rest = right ? left + right : left.replace(/[ \t]+$/, "");
  return { text: rest, caret: Math.min(start, rest.length) };
}

/** The notes a tag filter leaves out: those without every chosen tag. */
export const leftOut = (
  notes: readonly { id: string; tags?: string[] | undefined }[],
  chosen: readonly string[],
): ReadonlySet<string> =>
  new Set(
    notes
      .filter((note) => !chosen.every((tag) => note.tags?.includes(tag)))
      .map((note) => note.id),
  );
