/** A Project's statuses and what changes them, for its workflow page. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import { lazySchema } from "@/lib/api/lazy-schema";
import { colorSchema, type TicketTagColor } from "@/lib/api/ticket-tag-groups";
import { ticketStatuses, type TicketStatus } from "@/lib/statuses";

const statusesSchema = lazySchema(() =>
  z.object({
    own: z.boolean(),
    statuses: z.array(
      z.object({
        /** Null for a built-in status, which the Project does not own. */
        id: z.string().nullable(),
        name: z.string(),
        kind: z.enum(ticketStatuses),
        color: colorSchema,
        default: z.boolean(),
        tickets: z.number(),
      }),
    ),
  }),
);
export type ProjectStatuses = z.infer<typeof statusesSchema>;
export type ProjectStatus = ProjectStatuses["statuses"][number];

const refSchema = lazySchema(() =>
  z.object({ id: z.string(), name: z.string(), color: colorSchema }),
);
const previewSchema = lazySchema(() =>
  z.object({
    tickets: z.number(),
    /** The Automations the deletion switches off on this computer. */
    automations: z.number().default(0),
    suggested: refSchema.nullable(),
  }),
);
const removedSchema = lazySchema(() =>
  z.object({
    project_id: z.string(),
    status: refSchema,
    target: refSchema.nullable(),
    tickets: z.array(
      z.object({ reference: z.string(), history_number: z.number() }),
    ),
    previous_order: z.array(z.string()),
    // Undo sends this back, so the Automations it paused switch on again.
    switched_off: z.array(z.string()).optional(),
  }),
);
export type RemovedProjectStatus = z.infer<typeof removedSchema>;

/** Beside which status, named by ID or, while built in, by name. */
export type StatusPlace = { before?: string; after?: string };
export type StatusEdit = {
  name?: string;
  kind?: TicketStatus;
  color?: TicketTagColor;
  default?: true;
};

const list = async (command: BridgeCommand, args: Record<string, unknown>) =>
  statusesSchema.parse(await invoke(command, args));

export const projectStatusesClient = {
  workspaceStatuses: () => list("workspace_statuses", {}),
  list: (projectId: string) => list("project_statuses", { projectId }),
  add: (
    projectId: string,
    status: { name: string; kind: TicketStatus; color: TicketTagColor },
    place: StatusPlace,
  ) => list("add_project_status", { projectId, ...status, ...place }),
  edit: (projectId: string, status: string, edit: StatusEdit) =>
    list("edit_project_status", { projectId, status, ...edit }),
  move: (projectId: string, status: string, place: StatusPlace) =>
    list("move_project_status", { projectId, status, ...place }),
  async removal(projectId: string, status: string) {
    return previewSchema.parse(
      await invoke("project_status_removal", { projectId, status }),
    );
  },
  async remove(projectId: string, status: string, to: string | null) {
    return removedSchema.parse(
      await invoke("delete_project_status", { projectId, status, to }),
    );
  },
  /** The references of the tickets left where they are. */
  async undoRemoval(removal: RemovedProjectStatus) {
    return z
      .array(z.string())
      .parse(await invoke("undo_project_status_removal", { removal }));
  },
};
