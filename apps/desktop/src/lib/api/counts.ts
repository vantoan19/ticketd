import { invoke } from "@/lib/api/bridge-failure";
import { g, type Infer } from "@/lib/wire-guard";

const countSchema = g.number().int().nonnegative();
const sidebarCountsSchema = g.object({
  unread_inbox: countSchema,
  total: countSchema.optional(),
  has_projectless_tickets: g.boolean().optional(),
  ready: countSchema,
  in_progress: countSchema,
  /** Automation runs that need attention and have not been acted on. */
  runs_needing_you: countSchema.optional(),
});

export type SidebarCounts = Infer<typeof sidebarCountsSchema>;

export const countsClient = {
  async sidebar(): Promise<SidebarCounts> {
    return sidebarCountsSchema.parse(await invoke("sidebar_counts"));
  },
};
