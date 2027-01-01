import { g, type Infer } from "@/lib/wire-guard";
import { invoke } from "./bridge-failure";
import { ticketSchema } from "./client";
import { lazySchema } from "./lazy-schema";
import { ticketTypeRefSchema } from "./ticket-type-ref";
import { syncDeviceSchema } from "@/lib/sync-api";
import type { TicketTagColor } from "./ticket-tag-groups";

export type { TicketTypeRef } from "./ticket-type-ref";

const ticketTypeSchema = lazySchema(() =>
  ticketTypeRefSchema.extend({
    about: g.string(),
    description: g.string(),
    agent_id: g.string().nullable(),
    instructions: g.string(),
  }),
);
export type TicketType = Infer<typeof ticketTypeSchema>;

export type TypeEntries = {
  name?: string;
  icon?: string;
  color?: TicketTagColor;
  about?: string;
  description?: string;
  agent_id?: string | null;
  instructions?: string;
};
export type SetupChange =
  | { kind: "save_type"; id: string | null; entries: TypeEntries }
  | { kind: "delete_type"; id: string }
  | { kind: "set_type_fields"; id: string; field_ids: string[] };
export type SetupRequest = { changes: SetupChange[]; basis?: string };

const setupSchema = lazySchema(() =>
  g.object({ ticket_types: g.array(ticketTypeSchema) }),
);
export type WorkflowSetup = Infer<typeof setupSchema>;

const countsSchema = lazySchema(() =>
  g.object({
    ticket_types: g.record(g.string(), g.number().int().nonnegative()),
  }),
);

const previewSchema = lazySchema(() =>
  g.object({
    basis: g.string(),
    affected_tickets: g.number().int().nonnegative(),
    older_devices: g.array(syncDeviceSchema),
    inactive_devices: g.array(syncDeviceSchema),
  }),
);
export type SetupPreview = Infer<typeof previewSchema>;

const answerSchema = lazySchema(() =>
  g.discriminatedUnion("kind", [
    g.object({
      kind: g.literal("applied"),
      change: g.string(),
      setup: setupSchema,
      affected_tickets: g.number().int().nonnegative(),
    }),
    previewSchema.extend({ kind: g.literal("review") }),
  ]),
);
const undoneSchema = lazySchema(() =>
  g.object({
    setup: setupSchema,
    restored_tickets: g.number().int().nonnegative(),
    skipped_tickets: g.array(g.string()),
  }),
);

export type ChangeTicketsRequest = {
  tickets: string[];
  ticket_type: string | null;
};
const changedTicketsSchema = lazySchema(() =>
  g.object({ tickets: g.array(ticketSchema), change: g.string() }),
);
const undoneTicketsSchema = lazySchema(() =>
  g.object({
    tickets: g.array(ticketSchema),
    skipped_tickets: g.array(g.string()),
  }),
);

export const ticketTypesClient = {
  async setup() {
    return setupSchema.parse(await invoke("workflow_setup"));
  },
  async counts(project: string | null) {
    return countsSchema.parse(await invoke("workflow_counts", { project }));
  },
  async preview(request: SetupRequest) {
    return previewSchema.parse(await invoke("preview_setup", { request }));
  },
  async changeSetup(requestId: string, request: SetupRequest) {
    return answerSchema.parse(
      await invoke("change_setup", { requestId, request }),
    );
  },
  async undoSetup(requestId: string, change: string) {
    return undoneSchema.parse(
      await invoke("undo_setup", { requestId, change }),
    );
  },
  async changeTickets(requestId: string, request: ChangeTicketsRequest) {
    return changedTicketsSchema.parse(
      await invoke("change_tickets", { requestId, request }),
    );
  },
  async undoChangeTickets(requestId: string, change: string) {
    return undoneTicketsSchema.parse(
      await invoke("undo_change_tickets", { requestId, change }),
    );
  },
};
