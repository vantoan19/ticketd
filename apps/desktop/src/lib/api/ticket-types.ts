import { g } from "@/lib/wire-guard";
import { syncDeviceSchema } from "@/lib/sync-api";
import { invoke } from "./bridge-failure";
import { ticketSchema } from "./client";
import { lazySchema } from "./lazy-schema";
import { ticketTypeRefSchema } from "./ticket-type-ref";
import {
  mappingGroupSchema,
  resolvedWorkflowOutcomeSchema,
  workflowSchema,
  workflowStepSchema,
  workflowFollowSchema,
  type StatusMoves,
  type TicketMoveRequest,
  type WorkflowChange,
} from "./workflow-contract";
import type { SetupChange as WireSetupChange } from "./bindings/SetupChange";
import type { ChangeTicketsRequest } from "./bindings/ChangeTicketsRequest";
import type { TagConversionDecision as WireTagConversionDecision } from "./bindings/TagConversionDecision";
import type { TagConversionOffer as WireTagConversionOffer } from "./bindings/TagConversionOffer";
import type { SetupAnswer as WireSetupAnswer } from "./bindings/SetupAnswer";
import type { SetupPreview as WireSetupPreview } from "./bindings/SetupPreview";
import type { SetupRequest as WireSetupRequest } from "./bindings/SetupRequest";
import type { SetupUndone as WireSetupUndone } from "./bindings/SetupUndone";
import type { TicketType as WireTicketType } from "./bindings/TicketType";
import type { WorkflowCounts as WireWorkflowCounts } from "./bindings/WorkflowCounts";
import type { WorkflowSetup as WireWorkflowSetup } from "./bindings/WorkflowSetup";
import type { ValidatedWire } from "./validated-wire";

export type { TicketTypeRef } from "./ticket-type-ref";
export type { ChangeTicketsRequest } from "./bindings/ChangeTicketsRequest";
export type { TypeEntries } from "./bindings/TypeEntries";

const ticketTypeSchema = lazySchema(() =>
  ticketTypeRefSchema.extend({
    about: g.string(),
    description: g.string(),
    agent_id: g.string().nullable(),
    instructions: g.string(),
    took_tags: g.array(g.string()).optional(),
    workflow_id: g.string().nullable().default(null),
  }),
);
export type TicketType = ValidatedWire<typeof ticketTypeSchema, WireTicketType>;

const tagConversionDecisionSchema = g.discriminatedUnion("kind", [
  g.object({ kind: g.literal("new_type"), name: g.string() }),
  g.object({ kind: g.literal("existing_type"), type_id: g.string() }),
  g.object({ kind: g.literal("keep_tag") }),
]);

export type TagConversionDecision = ValidatedWire<
  typeof tagConversionDecisionSchema,
  WireTagConversionDecision
>;

export type SetupChange = WireSetupChange | WorkflowChange;

// Rust also accepts an omitted Option at this boundary.
export type SetupRequest = Omit<WireSetupRequest, "basis" | "changes"> & {
  moves?: StatusMoves;
  basis?: NonNullable<WireSetupRequest["basis"]>;
  changes: SetupChange[];
};

const setupSchema = lazySchema(() =>
  g.object({
    ticket_types: g.array(ticketTypeSchema),
    deleted_ticket_types: g
      .array(g.object({ id: g.string(), name: g.string() }))
      .optional(),
    workflows: g.array(workflowSchema).default(() => []),
    project_steps: g.record(g.string(), g.array(workflowStepSchema)).optional(),
    routes: g
      .record(g.string(), g.array(resolvedWorkflowOutcomeSchema))
      .optional(),
    follows: g.array(workflowFollowSchema).default(() => []),
    plans_review_once: g.boolean().optional(),
  }),
);
export type WorkflowSetup = ValidatedWire<
  typeof setupSchema,
  WireWorkflowSetup
>;

const tagConversionOfferSchema = g.object({
  group_name: g.string(),
  ticket_count: g.number().int().nonnegative(),
  tag_count: g.number().int().nonnegative(),
});
export type TagConversionOffer = ValidatedWire<
  typeof tagConversionOfferSchema,
  WireTagConversionOffer
>;

const tagConversionPreviewSchema = g.object({
  offer: tagConversionOfferSchema,
  tags: g.array(
    g.object({
      tag_id: g.string(),
      name: g.string(),
      ticket_count: g.number().int().nonnegative(),
      field_count: g.number().int().nonnegative(),
      automation_count: g.number().int().nonnegative(),
      keeps_chosen_type_count: g.number().int().nonnegative(),
      decision: tagConversionDecisionSchema.nullable(),
    }),
  ),
  ready: g.boolean(),
});

const countsSchema = lazySchema(() =>
  g.object({
    ticket_types: g.record(g.string(), g.number().int().nonnegative()),
    tag_conversion_offer: tagConversionOfferSchema.optional(),
    steps: g
      .record(g.string(), g.number().int().nonnegative())
      .default(() => ({})),
  }),
);

export const setupPreviewSchema = lazySchema(() =>
  g.object({
    basis: g.string(),
    tag_conversion: tagConversionPreviewSchema.optional(),
    affected_tickets: g.number().int().nonnegative(),
    affected_automations: g.number().int().nonnegative().optional(),
    requires_review: g.boolean().default(false),
    mappings: g.array(mappingGroupSchema).default(() => []),
    automations_paused: g.number().int().nonnegative().default(0),
    older_devices: g.array(syncDeviceSchema),
    inactive_devices: g.array(syncDeviceSchema),
  }),
);
export type SetupPreview = ValidatedWire<
  typeof setupPreviewSchema,
  WireSetupPreview
>;

const answerSchema = lazySchema(() =>
  g.discriminatedUnion("kind", [
    g.object({
      kind: g.literal("applied"),
      change: g.string(),
      setup: setupSchema,
      affected_tickets: g.number().int().nonnegative(),
    }),
    setupPreviewSchema.extend({ kind: g.literal("review") }),
  ]),
);
export type SetupAnswer = ValidatedWire<typeof answerSchema, WireSetupAnswer>;

const undoneSchema = lazySchema(() =>
  g.object({
    setup: setupSchema,
    restored_tickets: g.number().int().nonnegative(),
    skipped_tickets: g.array(g.string()),
  }),
);

const changedTicketsSchema = lazySchema(() =>
  g.object({ tickets: g.array(ticketSchema), change: g.string() }),
);
const moveNotesSchema = lazySchema(() =>
  g.object({
    stops: g.array(g.object({ agent: g.string(), ticket: g.string() })),
    keeps: g.number().int().nonnegative(),
    dropped_fields: g.array(g.string()),
    added_fields: g.array(g.string()),
  }),
);
const ticketMoveAnswerSchema = lazySchema(() =>
  g.discriminatedUnion("kind", [
    changedTicketsSchema.extend({ kind: g.literal("applied") }),
    g.object({
      kind: g.literal("asks"),
      basis: g.string(),
      mappings: g.array(mappingGroupSchema),
      notes: moveNotesSchema,
    }),
  ]),
);
const undoneTicketsSchema = lazySchema(() =>
  g.object({
    tickets: g.array(ticketSchema),
    skipped_tickets: g.array(g.string()),
  }),
);

export const ticketTypesClient = {
  async setup(): Promise<WorkflowSetup> {
    return setupSchema.parse(await invoke("workflow_setup"));
  },
  async counts(
    project: string | null,
  ): Promise<ValidatedWire<typeof countsSchema, WireWorkflowCounts>> {
    return countsSchema.parse(await invoke("workflow_counts", { project }));
  },
  async preview(request: SetupRequest): Promise<SetupPreview> {
    return setupPreviewSchema.parse(await invoke("preview_setup", { request }));
  },
  async changeSetup(
    requestId: string,
    request: SetupRequest,
  ): Promise<SetupAnswer> {
    return answerSchema.parse(
      await invoke("change_setup", { requestId, request }),
    );
  },
  async undoSetup(
    requestId: string,
    change: string,
  ): Promise<ValidatedWire<typeof undoneSchema, WireSetupUndone>> {
    return undoneSchema.parse(
      await invoke("undo_setup", { requestId, change }),
    );
  },
  async changeTickets(requestId: string, request: ChangeTicketsRequest) {
    return changedTicketsSchema.parse(
      await invoke("change_tickets", { requestId, request }),
    );
  },
  async moveTickets(requestId: string, request: TicketMoveRequest) {
    return ticketMoveAnswerSchema.parse(
      await invoke("change_tickets", { requestId, request }),
    );
  },
  async undoChangeTickets(requestId: string, change: string) {
    return undoneTicketsSchema.parse(
      await invoke("undo_change_tickets", { requestId, change }),
    );
  },
};
