/** A Project's fields and what changes them, for its workflow page. */
import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import type { FieldType } from "@/lib/api/client";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { TicketTagColor } from "@/lib/api/ticket-tag-groups";
import { colorZodSchema as colorSchema } from "@/lib/api/zod-shared";

const fieldsSchema = lazySchema(() =>
  z.array(
    z.object({
      id: z.string(),
      name: z.string(),
      type: z.enum([
        "text",
        "number",
        "date",
        "link",
        "checkbox",
        "single",
        "multiple",
        "agent",
      ]),
      on_cards: z.boolean(),
      /** The ticket types it shows on; empty means all. */
      types: z.array(z.string()),
      /** Tickets of the Project holding a value. */
      tickets: z.number(),
      /** Those of them whose type the field is not shown on. */
      kept: z.number(),
      options: z
        .array(
          z.object({ id: z.string(), name: z.string(), color: colorSchema }),
        )
        .default([]),
    }),
  ),
);
export type ProjectFieldDetail = z.infer<typeof fieldsSchema>[number];

const removedSchema = lazySchema(() =>
  z.object({ id: z.string(), name: z.string(), tickets: z.number() }),
);

/** Beside which field, by ID. */
export type FieldPlace = { before?: string; after?: string };
export type FieldEdit = { name?: string; onCards?: boolean; types?: string[] };
export type OptionEdit = { name?: string; color?: TicketTagColor };

const list = async (command: BridgeCommand, args: Record<string, unknown>) =>
  fieldsSchema.parse(await invoke(command, args));
const removal = async (command: BridgeCommand, args: Record<string, unknown>) =>
  removedSchema.parse(await invoke(command, args));

export const projectFieldsClient = {
  list: (projectId: string) => list("project_fields", { projectId }),
  add: (
    projectId: string,
    field: { name: string; kind: FieldType; onCards: boolean },
    place: FieldPlace,
  ) => list("add_project_field", { projectId, ...field, ...place }),
  /** A field another Project uses. */
  addExisting: (projectId: string, field: string) =>
    list("add_existing_project_field", { projectId, field }),
  edit: (projectId: string, field: string, edit: FieldEdit) =>
    list("edit_project_field", { projectId, field, ...edit }),
  move: (projectId: string, field: string, place: FieldPlace) =>
    list("move_project_field", { projectId, field, ...place }),
  remove: (projectId: string, field: string) =>
    removal("delete_project_field", { projectId, field }),
  restore: (projectId: string, field: string) =>
    list("restore_project_field", { projectId, field }),
  addOption: (
    projectId: string,
    field: string,
    name: string,
    color: TicketTagColor,
  ) => list("add_field_option", { projectId, field, name, color }),
  editOption: (
    projectId: string,
    field: string,
    option: string,
    edit: OptionEdit,
  ) => list("edit_field_option", { projectId, field, option, ...edit }),
  removeOption: (projectId: string, field: string, option: string) =>
    removal("delete_field_option", { projectId, field, option }),
  restoreOption: (projectId: string, field: string, option: string) =>
    list("restore_field_option", { projectId, field, option }),
};
