/** A Project's fields and what changes them, for its workflow page. */
import { invoke } from "@/lib/api/bridge-failure";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import { projectFieldSchema, type FieldType } from "@/lib/api/client";
import { lazySchema } from "@/lib/api/lazy-schema";
import { colorSchema, type TicketTagColor } from "@/lib/api/ticket-tag-groups";
import { g, type Infer } from "@/lib/wire-guard";

const fieldsSchema = lazySchema(() =>
  g.array(
    g.object({
      id: g.string(),
      name: g.string(),
      type: g.enum([
        "text",
        "number",
        "date",
        "link",
        "checkbox",
        "single",
        "multiple",
        "agent",
      ]),
      on_cards: g.boolean(),
      workspace: g.boolean().optional(),
      position: g.number().int().optional(),
      position_overridden: g.boolean().optional(),
      cards_overridden: g.boolean().optional(),
      types_overridden: g.boolean().optional(),
      /** The ticket types it shows on; empty means all. */
      types: g.array(g.string()),
      /** Tickets of the Project holding a value. */
      tickets: g.number(),
      /** Those of them whose type the field is not shown on. */
      kept: g.number(),
      options: g
        .array(
          g.object({ id: g.string(), name: g.string(), color: colorSchema }),
        )
        .default([]),
    }),
  ),
);
export type ProjectFieldDetail = Infer<typeof fieldsSchema>[number];

const removedSchema = lazySchema(() =>
  g.object({ id: g.string(), name: g.string(), tickets: g.number() }),
);
export type FieldRemoval = Infer<typeof removedSchema>;
const workspaceDeleteSchema = lazySchema(() =>
  g.object({ result: g.enum(["deleted", "changed"]), preview: removedSchema }),
);

/** Beside which field, by ID. */
export type FieldPlace = { before?: string; after?: string };
export type FieldEdit = { name?: string; onCards?: boolean; types?: string[] };
export type OptionEdit = { name?: string; color?: TicketTagColor };

const list = async (command: BridgeCommand, args: Record<string, unknown>) =>
  fieldsSchema.parse(await invoke(command, args));
const removal = async (command: BridgeCommand, args: Record<string, unknown>) =>
  removedSchema.parse(await invoke(command, args));

const columnsSchema = lazySchema(() => g.array(projectFieldSchema));

const inScope =
  <Result>(
    read: (
      command: BridgeCommand,
      args: Record<string, unknown>,
    ) => Promise<Result>,
  ) =>
  (
    projectId: string | null,
    project: BridgeCommand,
    workspace: BridgeCommand,
    args: Record<string, unknown> = {},
  ) =>
    projectId === null
      ? read(workspace, args)
      : read(project, { projectId, ...args });

const scopedList = inScope(list);
const scopedRemoval = inScope(removal);

export const projectFieldsClient = {
  workspaceColumns: async () =>
    columnsSchema.parse(await invoke("workspace_field_columns", {})),
  list: (projectId: string | null) =>
    scopedList(projectId, "project_fields", "workspace_fields"),
  excluded: (projectId: string) =>
    list("excluded_project_fields", { projectId }),
  add: (
    projectId: string | null,
    field: { name: string; kind: FieldType; onCards: boolean },
    place: FieldPlace,
  ) =>
    scopedList(projectId, "add_project_field", "add_workspace_field", {
      ...field,
      ...place,
    }),
  /** A field another Project uses. */
  addExisting: (projectId: string, field: string) =>
    list("add_existing_project_field", { projectId, field }),
  promote: async (projectId: string, field: string) =>
    fieldsSchema.element.parse(
      await invoke("promote_project_field", { projectId, field }),
    ),
  edit: (projectId: string | null, field: string, edit: FieldEdit) =>
    scopedList(projectId, "edit_project_field", "edit_workspace_field", {
      field,
      ...edit,
    }),
  move: (projectId: string | null, field: string, place: FieldPlace) =>
    scopedList(projectId, "move_project_field", "move_workspace_field", {
      field,
      ...place,
    }),
  previewWorkspaceDelete: (field: string) =>
    removal("preview_workspace_field_delete", { field }),
  removeWorkspace: async (field: string, preview: FieldRemoval) =>
    workspaceDeleteSchema.parse(
      await invoke("delete_workspace_field", { field, preview }),
    ),
  remove: (projectId: string, field: string) =>
    removal("delete_project_field", { projectId, field }),
  restore: (projectId: string | null, field: string) =>
    scopedList(projectId, "restore_project_field", "restore_workspace_field", {
      field,
    }),
  addOption: (
    projectId: string | null,
    field: string,
    name: string,
    color: TicketTagColor,
  ) =>
    scopedList(projectId, "add_field_option", "add_workspace_field_option", {
      field,
      name,
      color,
    }),
  editOption: (
    projectId: string | null,
    field: string,
    option: string,
    edit: OptionEdit,
  ) =>
    scopedList(projectId, "edit_field_option", "edit_workspace_field_option", {
      field,
      option,
      ...edit,
    }),
  moveWorkspaceOption: (field: string, option: string, place: FieldPlace) =>
    list("move_workspace_field_option", { field, option, ...place }),
  removeOption: (projectId: string | null, field: string, option: string) =>
    scopedRemoval(
      projectId,
      "delete_field_option",
      "delete_workspace_field_option",
      { field, option },
    ),
  restoreOption: (projectId: string | null, field: string, option: string) =>
    scopedList(
      projectId,
      "restore_field_option",
      "restore_workspace_field_option",
      { field, option },
    ),
};
