import {
  projectStatusRefZodSchema as projectStatusRefSchema,
  recordOriginZodSchema as recordOriginSchema,
} from "@/lib/api/zod-shared";
import type { LibraryTagFilter } from "@/lib/api/library-tag-filter";
import { invoke } from "@/lib/api/bridge-failure";
import { z } from "zod";
import { loadPreferences } from "@/lib/preferences";
import { plainLabel, plainSnippet } from "@/lib/plain-text";

export const instructionTopicSchema = z.enum([
  "tickets",
  "updates",
  "documents",
  "files",
  "evidence",
  "plans",
  "whiteboards",
  "today",
]);
export type InstructionTopic = z.infer<typeof instructionTopicSchema>;

export const instructionModeSchema = z.enum(["append", "replace"]);
export type InstructionMode = z.infer<typeof instructionModeSchema>;

const documentRoleSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("workflow_guide") }),
  z.object({ kind: z.literal("instructions"), topic: instructionTopicSchema }),
]);
export type DocumentRole = z.infer<typeof documentRoleSchema>;

export const documentSchema = z.object({
  id: z.string(),
  title: z.string().nullable(),
  body: z.string(),
  heading: z.string().optional(),
  created_at: z.string(),
  updated_at: z.string(),
  trashed: z.boolean(),
  origin_brief: z.string().nullable().optional(),
  origin_ticket: z.string().nullable().optional(),
  kept: z.boolean().optional(),
  /** The author's one-line summary; absent when there is none. */
  summary: z.string().nullable().optional(),
  role: documentRoleSchema.optional(),
  project_id: z.string().optional(),
  instruction_mode: instructionModeSchema.optional(),
});
export type Document = z.infer<typeof documentSchema>;
const linkSchema = z.object({
  source_id: z.string(),
  target_id: z.string(),
  source_kind: z.string(),
  target_kind: z.string(),
  passage: z.string(),
  source_label: z.string(),
  target_label: z.string(),
  source_trashed: z.boolean(),
  target_trashed: z.boolean(),
  explicit: z.boolean().optional(),
  origin: recordOriginSchema.nullish(),
  link_origin: recordOriginSchema.nullish(),
  target_created_at: z.string().nullish(),
  /** The update that mentions the target, when the link comes from one. */
  activity_id: z.string().nullable().optional(),
});
/** One link between a Document and another record, as the core reports it. */
export type DocumentLink = z.infer<typeof linkSchema>;
const linkDocuments = {
  linkMarkdown: async (reference: string) =>
    z.string().parse(await invoke("context_link_markdown", { reference })),
  links: async (id: string, offset = 0) =>
    z
      .tuple([z.array(linkSchema), z.array(linkSchema)])
      .parse(await invoke("document_context_links", { id, offset })),
  /** Attach or detach a Document to a ticket's context without touching its description. */
  setTicketDocument: async (
    reference: string,
    documentId: string,
    present: boolean,
  ) => {
    await invoke("set_ticket_document", {
      reference,
      documentId,
      present,
      requestId: crypto.randomUUID(),
    });
  },
  createTicket: async (id: string, title: string, requestId: string) =>
    z.object({ reference: z.string() }).parse(
      await invoke("ticket_from_document", {
        id,
        title,
        requestId,
        follow: loadPreferences().followCreated,
      }),
    ),
};
// A derived heading is the body's first line and can hold Markdown; list rows show plain text.
export const documentSummarySchema = z.object({
  id: z.string(),
  heading: z.string().transform(plainLabel),
  origin_ticket: z.string().nullable().optional(),
  snippet: z.string().transform(plainSnippet).optional(),
  tags: z.array(z.string()).optional(),
  updated_at: z.string().optional(),
  /** Where the Document belongs, read with the row so a list never asks per row. */
  plans: z
    .array(
      z.object({
        id: z.string(),
        name: z.string(),
        archived: z.boolean(),
        spec: z.boolean(),
      }),
    )
    .optional(),
  tickets: z
    .array(
      z.object({
        reference: z.string(),
        title: z.string(),
        status: z.string(),
        project_status: projectStatusRefSchema.optional(),
        /** The core's rule: Todo, In progress or In review. */
        open: z.boolean().optional(),
      }),
    )
    .optional(),
  /** Whether this computer has opened the Document; a row without it counts as opened. */
  opened: z.boolean().optional(),
  pinned: z.boolean().optional(),
  role: documentRoleSchema.optional(),
  active_workflow_guide: z.boolean().optional(),
  instruction_project: z
    .object({ id: z.string(), name: z.string(), archived: z.boolean() })
    .optional(),
  instruction_mode: instructionModeSchema.optional(),
});
const summary = documentSummarySchema;
const searchResult = summary;
export type DocumentSummary = z.infer<typeof documentSummarySchema>;
export type DocumentSearchResult = z.infer<typeof searchResult>;
const currentWorkSchema = z.object({
  /** Active Plans by their newest Document, then the Documents of open tickets with no Plan. */
  groups: z.array(
    z.object({
      plan: z.object({ id: z.string(), name: z.string() }).nullable(),
      documents: z.array(summary),
    }),
  ),
  /** Live workflow guides and topic instructions, after the open-ticket group. */
  instructions: z.array(summary).optional(),
  /** Linked Documents with no Active Plan and no open ticket; read them with `finished`. */
  finished: z.number(),
  /** Documents with no Plan and no ticket; read them with `unlinked`. */
  unlinked: z.number(),
  trashed: z.number(),
});
export type CurrentWork = z.infer<typeof currentWorkSchema>;
export const documents = {
  ...linkDocuments,
  currentWork: async (includeSupport = false, tagFilter?: LibraryTagFilter) =>
    currentWorkSchema.parse(
      await invoke("current_work_documents", {
        includeSupport,
        ...(tagFilter && { tagFilter }),
      }),
    ),
  finished: async (
    offset: number,
    includeSupport = false,
    tagFilter?: LibraryTagFilter,
  ) =>
    z.array(summary).parse(
      await invoke("finished_documents", {
        offset,
        includeSupport,
        ...(tagFilter && { tagFilter }),
      }),
    ),
  unlinked: async (
    offset: number,
    includeSupport = false,
    tagFilter?: LibraryTagFilter,
  ) =>
    z.array(summary).parse(
      await invoke("unlinked_documents", {
        offset,
        includeSupport,
        ...(tagFilter && { tagFilter }),
      }),
    ),
  byTitle: async (
    offset: number,
    includeSupport = false,
    tagFilter?: LibraryTagFilter,
  ) =>
    z.array(summary).parse(
      await invoke("documents_by_title", {
        offset,
        includeSupport,
        ...(tagFilter && { tagFilter }),
      }),
    ),
  recent: async (
    offset: number,
    includeSupport = false,
    tagFilter?: LibraryTagFilter,
  ) =>
    z.array(summary).parse(
      await invoke("recent_documents", {
        offset,
        includeSupport,
        ...(tagFilter && { tagFilter }),
      }),
    ),
  pins: async (offset: number, tagFilter?: LibraryTagFilter) =>
    z.array(summary).parse(
      await invoke("pinned_documents", {
        offset,
        ...(tagFilter && { tagFilter }),
      }),
    ),
  search: async (
    query: string,
    tag: string | null,
    offset: number,
    includeSupport = false,
    tagFilter?: LibraryTagFilter,
  ) =>
    z.array(searchResult).parse(
      await invoke("search_documents", {
        query,
        tag,
        offset,
        includeSupport,
        ...(tagFilter && { tagFilter }),
      }),
    ),
  /** One Document's row: the same Plans, tickets and tags a list row carries. */
  row: async (id: string) =>
    summary.parse(await invoke("document_row", { id })),
  keep: async (id: string, requestId: string) =>
    documentSchema.parse(await invoke("keep_document", { id, requestId })),
  pin: async (id: string, pinned: boolean) =>
    invoke("set_document_pin", { id, pinned }),
  tags: async (id: string) =>
    z.array(z.string()).parse(await invoke("document_tags", { id })),
  setOrdinaryTag: async (id: string, tag: string, present: boolean) =>
    invoke("set_document_tag", { id, tag, present, ordinaryOnly: true }),
  setTagGroupValue: async (
    id: string,
    groupId: string,
    expectedTagId: string | null,
    nextTagId: string | null,
  ) =>
    z.array(z.string()).parse(
      await invoke("set_document_tag_group_value", {
        id,
        groupId,
        expectedTagId,
        nextTagId,
      }),
    ),
  all: async (
    offset: number,
    includeSupport = false,
    tagFilter?: LibraryTagFilter,
  ) =>
    z.array(summary).parse(
      await invoke("all_documents", {
        offset,
        includeSupport,
        ...(tagFilter && { tagFilter }),
      }),
    ),
  trash: async (offset: number, tagFilter?: LibraryTagFilter) =>
    z.array(summary).parse(
      await invoke("trashed_documents", {
        offset,
        ...(tagFilter && { tagFilter }),
      }),
    ),
  setTrashed: async (id: string, trashed: boolean, requestId: string) =>
    documentSchema.parse(
      await invoke("set_document_trashed", { id, trashed, requestId }),
    ),
  show: async (id: string) =>
    documentSchema.parse(await invoke("show_document", { id })),
  version: async (id: string) =>
    z
      .tuple([z.string(), z.boolean()])
      .parse(await invoke("document_version", { id })),
  open: async (id: string) =>
    documentSchema.parse(await invoke("open_document", { id })),
  save: async (
    id: string | null,
    title: string | null,
    body: string | null,
    titleChanged: boolean,
    expectedUpdatedAt: string | null,
    requestId: string,
    /** The summary to store (empty clears it); leave it out to keep the stored one. */
    summary?: string,
  ) =>
    documentSchema.parse(
      await invoke("save_document", {
        id,
        title,
        body,
        titleChanged,
        expectedUpdatedAt,
        requestId,
        summary,
      }),
    ),
};
