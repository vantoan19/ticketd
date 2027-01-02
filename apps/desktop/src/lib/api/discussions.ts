import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { Discussion as WireDiscussion } from "./bindings/Discussion";
import type { DiscussionEntry as WireEntry } from "./bindings/DiscussionEntry";
import type { DiscussionPage as WirePage } from "./bindings/DiscussionPage";
import type { DiscussionThread as WireThread } from "./bindings/DiscussionThread";
import type { DiscussionSource } from "./bindings/DiscussionSource";
import type { FileLocator } from "./bindings/FileLocator";
import type { DiscussionOutcome as WireOutcome } from "./bindings/DiscussionOutcome";
import type { NewSelection } from "./bindings/NewSelection";
import type { OutcomeTicket } from "./bindings/OutcomeTicket";
import type { TicketDiscussionOrigin as WireOrigin } from "./bindings/TicketDiscussionOrigin";
import type { ValidatedWire } from "./validated-wire";

export type { DiscussionSource, FileLocator, NewSelection };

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

export const discussionSourceSchema = lazySchema(() =>
  z.object({
    kind: z.enum([
      "document",
      "ticket",
      "ticket_update",
      "attachment",
      "plan",
      "artifact",
    ]),
    id: z.string(),
  }),
);

export const fileLocatorSchema = lazySchema(() =>
  z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("whole") }),
    z.object({
      kind: z.literal("image_region"),
      x: z.number().int().nonnegative(),
      y: z.number().int().nonnegative(),
      width: z.number().int().nonnegative(),
      height: z.number().int().nonnegative(),
    }),
    z.object({
      kind: z.literal("time"),
      start_ms: z.number().int().nonnegative(),
      end_ms: z.number().int().nonnegative().nullable(),
    }),
    z.object({
      kind: z.literal("pdf_region"),
      page: z.number().int().positive(),
      x: z.number().int().nonnegative(),
      y: z.number().int().nonnegative(),
      width: z.number().int().nonnegative(),
      height: z.number().int().nonnegative(),
      excerpt: z.string(),
    }),
    z.object({
      kind: z.literal("html_passage"),
      page: z.string(),
      selector: z.string(),
      quote: z.string(),
      heading: z.string(),
      excerpt: z.string(),
      steps: z
        .array(
          z.object({
            selector: z.string(),
            value: z.string().exactOptional(),
            checked: z.boolean().exactOptional(),
          }),
        )
        .exactOptional(),
    }),
    z.object({
      kind: z.literal("design"),
      screen: z.string(),
      state: z.string().nullable(),
      flow: z.string().nullable(),
      step: z.number().int().nonnegative().nullable(),
      title: z.string(),
      selector: z.string().nullable(),
      words: z.string(),
      control: z.boolean(),
      x: z.number().int().nonnegative(),
      y: z.number().int().nonnegative(),
      width: z.number().int().nonnegative(),
      height: z.number().int().nonnegative(),
      wish: z
        .object({
          width: z.number().int().positive(),
          height: z.number().int().positive(),
        })
        .exactOptional(),
    }),
    z.object({
      kind: z.literal("slide"),
      number: z.number().int().positive(),
      id: z.number().int().nonnegative(),
      title: z.string(),
    }),
    z.object({
      kind: z.literal("cells"),
      sheet_id: z.number().int().nonnegative().nullable(),
      sheet: z.string(),
      range: z.string(),
    }),
    z.object({ kind: z.literal("unread"), words: z.string() }),
  ]),
);

export const fileRevisionSchema = lazySchema(() =>
  z.object({
    revision_id: z.string().nullable(),
    payload_id: z.string().nullable(),
    filename: z.string(),
    locator: fileLocatorSchema,
    artifact: z
      .object({ version_id: z.string(), member: z.string() })
      .nullish(),
  }),
);

export const discussionOutcomeSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    discussion_id: z.string(),
    kind: z.enum(["ticket", "document", "implementation", "artifact"]),
    revision: z.string().nullable(),
    partial: z.boolean(),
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
    source: discussionSourceSchema,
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
        version_number: z.number().int().positive().nullish(),
        original_version_number: z.number().int().positive().nullish(),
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
      source_ticket_reference: z.string().nullable(),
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
  list: async (
    source: DiscussionSource,
    includeResolved: boolean,
    offset = 0,
  ) =>
    pageSchema.parse(
      await invoke("source_discussions", {
        source,
        includeResolved,
        offset,
      }),
    ),
  /** The person is reading these: their Chats' published answers are read. */
  seen: async (discussionIds: string[]) => {
    await invoke("discussions_seen", { discussionIds });
  },
  thread: async (id: string, offset = 0) =>
    threadSchema.parse(await invoke("discussion_thread", { id, offset })),
  start: async (
    source: DiscussionSource,
    selection: NewSelection | null,
    body: string,
    requestId: string,
  ) =>
    discussionSchema.parse(
      await invoke("discussion_start", {
        source,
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
  startArtifact: async (
    artifactId: string,
    target: ArtifactPlaceTarget,
    body: string,
    requestId: string,
  ) =>
    discussionSchema.parse(
      await invoke("artifact_discussion_start", {
        artifactId,
        ...target,
        body,
        requestId,
      }),
    ),
  relocateArtifact: async (
    id: string,
    target: ArtifactPlaceTarget,
    requestId: string,
  ) =>
    discussionSchema.parse(
      await invoke("artifact_discussion_relocate", {
        id,
        ...target,
        requestId,
      }),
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

/** A place in one member of one exact Artifact version. */
export type ArtifactPlaceTarget = {
  versionId: string;
  member: string;
  locator: FileLocator;
};
