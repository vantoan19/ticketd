import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { Discussion as WireDiscussion } from "./bindings/Discussion";
import type { DiscussionEntry as WireEntry } from "./bindings/DiscussionEntry";
import type { DiscussionPage as WirePage } from "./bindings/DiscussionPage";
import type { DiscussionThread as WireThread } from "./bindings/DiscussionThread";
import type { NewSelection } from "./bindings/NewSelection";
import type { ValidatedWire } from "./validated-wire";

export type { NewSelection };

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

export const discussionSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    source: z.object({ kind: z.enum(["document", "plan"]), id: z.string() }),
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
    anchor_state: z.discriminatedUnion("state", [
      z.object({ state: z.literal("whole") }),
      z.object({
        state: z.literal("attached"),
        occurrence: z.number().int().nonnegative(),
      }),
      z.object({ state: z.literal("ambiguous") }),
      z.object({ state: z.literal("missing") }),
    ]),
    resolved_at: z.string().nullable(),
    created_at: z.string(),
    updated_at: z.string(),
    entry_count: z.number().int().nonnegative(),
    first_entry: discussionEntrySchema.nullable(),
  }),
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
  relocate: async (
    id: string,
    selection: NewSelection | null,
    requestId: string,
  ) =>
    discussionSchema.parse(
      await invoke("discussion_relocate", { id, selection, requestId }),
    ),
};
