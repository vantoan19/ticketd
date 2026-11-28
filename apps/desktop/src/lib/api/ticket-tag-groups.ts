import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";

export const ticketTagColors = [
  "neutral",
  "red",
  "orange",
  "yellow",
  "green",
  "teal",
  "purple",
] as const;
export const ticketTagLooks = ["dot", "outline", "tint", "solid"] as const;
const colorSchema = z.enum(ticketTagColors);
const lookSchema = z.enum(ticketTagLooks);

const groupSchema = z.object({
  id: z.string(),
  name: z.string(),
  look: lookSchema.default("tint"),
});
const tagSchema = z.object({
  id: z.string(),
  name: z.string(),
  group_id: z.string().nullable(),
  color: colorSchema.default("neutral"),
  description: z.string().nullable().default(null),
  usage_count: z.number().int().nonnegative().default(0),
});
const vocabularySchema = z.object({
  groups: z.array(groupSchema),
  tags: z.array(tagSchema),
  read_only: z.boolean(),
  other_look: lookSchema.default("dot"),
});

export type TicketTag = z.infer<typeof tagSchema>;
export type TicketTagColor = z.infer<typeof colorSchema>;
export type TicketTagLook = z.infer<typeof lookSchema>;
export type TicketTagGroup = z.infer<typeof groupSchema>;
export type TicketTagVocabulary = z.infer<typeof vocabularySchema>;

export const ticketTagGroupsClient = {
  async updateColor(id: string, color: TicketTagColor) {
    await invoke("update_ticket_tag_color", { id, color });
  },
  async updateDescription(id: string, description: string | null) {
    await invoke("update_ticket_tag_description", { id, description });
  },
  async updateLook(groupId: string | null, look: TicketTagLook) {
    await invoke("update_ticket_tag_look", { groupId, look });
  },
  async read(): Promise<TicketTagVocabulary> {
    return vocabularySchema.parse(await invoke("ticket_tag_vocabulary"));
  },
  async create(name: string, tags: string[]) {
    return groupSchema.parse(
      await invoke("create_ticket_tag_group", { name, tags }),
    );
  },
  async addTag(groupId: string, name: string) {
    return tagSchema.parse(
      await invoke("add_ticket_tag_to_group", { groupId, name }),
    );
  },
};
