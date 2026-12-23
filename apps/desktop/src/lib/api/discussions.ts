import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { Discussion as WireDiscussion } from "./bindings/Discussion";
import type { DiscussionEntry as WireEntry } from "./bindings/DiscussionEntry";
import type { DiscussionPage as WirePage } from "./bindings/DiscussionPage";
import type { DiscussionThread as WireThread } from "./bindings/DiscussionThread";
import type { FileLocator } from "./bindings/FileLocator";
import type { DiscussionOutcome as WireOutcome } from "./bindings/DiscussionOutcome";
import type { NewSelection } from "./bindings/NewSelection";
import type { OutcomeTicket } from "./bindings/OutcomeTicket";
import type { TicketDiscussionOrigin as WireOrigin } from "./bindings/TicketDiscussionOrigin";
import type { ValidatedWire } from "./validated-wire";

export type { FileLocator, NewSelection };

const createdTicketSchema = lazySchema(() =>
  z.object({ reference: z.string() }),
);

export const discussionEntrySchema = lazySchema(() =>
  z.object({
    id: z.string(),
    discussion_id: z.string(),
    parent_id: z.string().nullable(),
    body: z.string(),
    editing_agent: z.string().nullable(),
    created_at: z.string(),
    updated_at: z.string(),
  }),
);

const fileLocatorSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("whole") }),
    z.object({
      kind: z.literal("image_region"),
      x: z.number().int().nonnegative(),
      y: z.number().int().nonnegative(),
      width: z.number().int().nonnegative(),
      height: z.number().int().nonnegative(),
    }),
  ]),
);

const fileRevisionSchema = lazySchema(() =>
  z.object({
    revision_id: z.string().nullable(),
    payload_id: z.string().nullable(),
    filename: z.string(),
    locator: fileLocatorSchema,
  }),
);

export const discussionOutcomeSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    discussion_id: z.string(),
    kind: z.literal("ticket"),
    target_id: z.string(),
    quote: z.string().nullable(),
    editing_agent: z.string().nullable(),
    created_at: z.string(),
    target: z
      .object({
        reference: z.string(),
        title: z.string(),
        trashed: z.boolean(),
      })
      .nullable(),
  }),
);

export const discussionSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    source: z.object({
      kind: z.enum(["document", "attachment", "plan"]),
      id: z.string(),
    }),
    anchor: z
      .object({
        quote: z.string(),
        original_quote: z.string(),
        prefix: z.string(),
        suffix: z.string(),
        position: z.number().int().nonnegative(),
        revision: z.string(),
      })
      .nullable(),
    file: z
      .object({
        pinned: fileRevisionSchema,
        original: fileRevisionSchema,
        reviewed_available: z.boolean(),
      })
      .nullable(),
    anchor_state: z.discriminatedUnion("state", [
      z.object({ state: z.literal("whole") }),
      z.object({
        state: z.literal("attached"),
        occurrence: z.number().int().nonnegative(),
      }),
      z.object({ state: z.literal("ambiguous") }),
      z.object({ state: z.literal("missing") }),
      z.object({ state: z.literal("changed") }),
      z.object({ state: z.literal("unavailable") }),
    ]),
    resolved_at: z.string().nullable(),
    created_at: z.string(),
    updated_at: z.string(),
    entry_count: z.number().int().nonnegative(),
    first_entry: discussionEntrySchema.nullable(),
    outcomes: z.array(discussionOutcomeSchema),
  }),
);

const originsSchema = lazySchema(() =>
  z.array(
    z.object({
      outcome: discussionOutcomeSchema,
      discussion: discussionSchema,
      source_title: z.string(),
    }),
  ),
);

const pageSchema = lazySchema(() =>
  z.object({
    discussions: z.array(discussionSchema),
    next_offset: z.number().int().nullable(),
  }),
);

const threadSchema = lazySchema(() =>
  z.object({
    discussion: discussionSchema,
    entries: z.array(discussionEntrySchema),
    next_offset: z.number().int().nullable(),
  }),
);

export type DiscussionEntry = ValidatedWire<
  typeof discussionEntrySchema,
  WireEntry
>;
export type Discussion = ValidatedWire<typeof discussionSchema, WireDiscussion>;
export type DiscussionOutcome = ValidatedWire<
  typeof discussionOutcomeSchema,
  WireOutcome
>;
export type TicketDiscussionOrigin = ValidatedWire<
  typeof originsSchema,
  WireOrigin[]
>[number];
export type DiscussionPage = ValidatedWire<typeof pageSchema, WirePage>;
export type DiscussionThread = ValidatedWire<typeof threadSchema, WireThread>;

export const discussions = {
  list: async (documentId: string, includeResolved: boolean, offset = 0) =>
    pageSchema.parse(
      await invoke("document_discussions", {
        documentId,
        includeResolved,
        offset,
      }),
    ),
  /** The person is reading these: their Chats' published answers are read. */
  seen: async (discussionIds: string[]) => {
    await invoke("discussions_seen", { discussionIds });
  },
  listPlan: async (planId: string, includeResolved: boolean, offset = 0) =>
    pageSchema.parse(
      await invoke("plan_discussions", { planId, includeResolved, offset }),
    ),
  startOnPlan: async (planId: string, body: string, requestId: string) =>
    discussionSchema.parse(
      await invoke("plan_discussion_start", { planId, body, requestId }),
    ),
  thread: async (id: string, offset = 0) =>
    threadSchema.parse(await invoke("discussion_thread", { id, offset })),
  start: async (
    documentId: string,
    selection: NewSelection | null,
    body: string,
    requestId: string,
  ) =>
    discussionSchema.parse(
      await invoke("discussion_start", {
        documentId,
        selection,
        body,
        requestId,
      }),
    ),
  reply: async (
    id: string,
    parentId: string | null,
    body: string,
    requestId: string,
  ) =>
    discussionEntrySchema.parse(
      await invoke("discussion_reply", { id, parentId, body, requestId }),
    ),
  setResolved: async (id: string, resolved: boolean, requestId: string) =>
    discussionSchema.parse(
      await invoke("discussion_set_resolved", { id, resolved, requestId }),
    ),
  /** `actionId` names the outcome: repeating it cannot make a second ticket. */
  createTicket: async (
    id: string,
    actionId: string,
    ticket: OutcomeTicket,
  ): Promise<{ reference: string }> =>
    createdTicketSchema.parse(
      await invoke("discussion_create_ticket", { id, actionId, ticket }),
    ),
  outcome: async (actionId: string) =>
    discussionOutcomeSchema
      .nullable()
      .parse(await invoke("discussion_outcome", { actionId })),
  ticketOrigins: async (reference: string) =>
    originsSchema.parse(
      await invoke("ticket_discussion_origins", { reference }),
    ),
  relocate: async (
    id: string,
    selection: NewSelection | null,
    requestId: string,
  ) =>
    discussionSchema.parse(
      await invoke("discussion_relocate", { id, selection, requestId }),
    ),
  listFile: async (
    attachmentId: string,
    includeResolved: boolean,
    offset = 0,
  ) =>
    pageSchema.parse(
      await invoke("file_discussions", {
        attachmentId,
        includeResolved,
        offset,
      }),
    ),
  startFile: async (
    attachmentId: string,
    target: FileTarget,
    body: string,
    requestId: string,
  ) =>
    discussionSchema.parse(
      await invoke("file_discussion_start", {
        attachmentId,
        ...target,
        body,
        requestId,
      }),
    ),
  relocateFile: async (id: string, target: FileTarget, requestId: string) =>
    discussionSchema.parse(
      await invoke("file_discussion_relocate", { id, ...target, requestId }),
    ),
};

/** The location a person picked, and the File bytes they were looking at. */
export type FileTarget = {
  revisionId: string | null;
  locator: FileLocator;
  expectedLocator: string | null;
};
