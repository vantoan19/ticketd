/** A Project's statuses and what changes them, for its workflow page. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { TicketTagColor } from "@/lib/api/ticket-tag-groups";
import { colorZodSchema as colorSchema } from "@/lib/api/zod-shared";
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
    // Undo sends this back too, so outcomes lead to the restored status again.
    outcomes_before: z
      .array(z.tuple([z.string(), z.array(z.unknown())]))
      .optional(),
  }),
);
export type RemovedProjectStatus = z.infer<typeof removedSchema>;

const impactSchema = lazySchema(() => {
  const count = z.number().int().nonnegative();
  return z.object({
    tickets: count,
    trashed_tickets: count,
    automations: count,
    target: refSchema.nullable(),
    projects: z.array(
      z.object({
        id: z.string(),
        name: z.string(),
        tickets: count,
        trashed_tickets: count,
      }),
    ),
  });
});
export type StatusChangePreview = z.infer<typeof impactSchema>;

const changed = z.object({ result: z.literal("changed"), value: impactSchema });
const editResultSchema = z.discriminatedUnion("result", [
  z.object({ result: z.literal("applied"), value: statusesSchema }),
  changed,
]);
const deleteResultSchema = z.discriminatedUnion("result", [
  z.object({ result: z.literal("applied"), value: removedSchema }),
  changed,
]);

/** Beside which status, named by ID or, while built in, by name. */
export type StatusPlace = { before?: string; after?: string };
export type StatusEdit = {
  name?: string;
  kind?: TicketStatus;
  color?: TicketTagColor;
  default?: true;
};
export type NewStatus = {
  name: string;
  kind: TicketStatus;
  color: TicketTagColor;
};

const list = async (command: BridgeCommand, args: Record<string, unknown>) =>
  statusesSchema.parse(await invoke(command, args));

export const projectStatusesClient = {
  workspaceStatuses: () => list("workspace_statuses", {}),
  list: (projectId: string) => list("project_statuses", { projectId }),
  add: (projectId: string, status: NewStatus, place: StatusPlace) =>
    list("add_project_status", { projectId, ...status, ...place }),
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

export const workspaceStatusesClient = {
  add: (status: NewStatus, place: StatusPlace) =>
    list("add_workspace_status", { ...status, ...place }),
  move: (status: string, place: StatusPlace) =>
    list("move_workspace_status", { status, ...place }),
  previewDelete: async (status: string, to: string | null) =>
    impactSchema.parse(
      await invoke("preview_workspace_status_delete", { status, to }),
    ),
  previewEdit: async (status: string, edit: StatusEdit) =>
    impactSchema.parse(
      await invoke("preview_workspace_status_edit", { status, ...edit }),
    ),
  edit: async (
    status: string,
    edit: StatusEdit,
    preview?: StatusChangePreview,
  ) =>
    editResultSchema.parse(
      await invoke("edit_workspace_status", {
        status,
        ...edit,
        ...(preview && { preview }),
      }),
    ),
  remove: async (
    status: string,
    to: string | null,
    preview: StatusChangePreview,
  ) =>
    deleteResultSchema.parse(
      await invoke("delete_workspace_status", { status, to, preview }),
    ),
  undoRemoval: async (removal: RemovedProjectStatus) =>
    z
      .array(z.string())
      .parse(await invoke("undo_workspace_status_removal", { removal })),
};
