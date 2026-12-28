import { recordOriginSchema } from "@/lib/api/provenance";
import { invoke } from "@/lib/api/bridge-failure";
import { creditedSubAgentSchema } from "@/lib/api/credit";
import { lazySchema } from "@/lib/api/lazy-schema";
import { z } from "zod";
import { projectStatusRefSchema } from "@/lib/api/project-status-ref";

const baseHistoryEntrySchema = lazySchema(() =>
  z.object({
    kind: z.string(),
    from_value: z.string(),
    to_value: z.string(),
    timestamp: z.string(),
    editing_agent: z.string().nullable(),
    origin: recordOriginSchema.nullish(),
    /** The Project's statuses on a `status` change; the values are kinds. */
    from_project_status: projectStatusRefSchema.optional(),
    to_project_status: projectStatusRefSchema.optional(),
    /** The Agents' names on an `assigned_agent` change; the values are IDs. */
    from_agent: z.string().optional(),
    to_agent: z.string().optional(),
    /** The field of a `field:<id>` change. */
    field: z.object({ id: z.string(), name: z.string() }).optional(),
  }),
);

export const historyEntrySchema = lazySchema(() =>
  baseHistoryEntrySchema.extend({
    /** The sub-agent that made this change, on this computer. */
    credited_to: creditedSubAgentSchema.nullish(),
  }),
);

export type Entry = z.infer<typeof historyEntrySchema>;

function parseEntries(value: unknown): Entry[] {
  if (!Array.isArray(value))
    throw new Error("Invalid history returned by workspace");
  return value.map((item: unknown) => {
    const base = baseHistoryEntrySchema.safeParse(item);
    if (!base.success) throw new Error("Invalid history entry");
    const rawCredited =
      typeof item === "object" && item !== null && "credited_to" in item
        ? item.credited_to
        : undefined;
    const credited = creditedSubAgentSchema.nullish().safeParse(rawCredited);
    return {
      ...base.data,
      ...(credited.success && credited.data && { credited_to: credited.data }),
    };
  });
}

export const historyClient = {
  async list(reference: string) {
    return parseEntries(await invoke("ticket_history", { reference }));
  },
};
