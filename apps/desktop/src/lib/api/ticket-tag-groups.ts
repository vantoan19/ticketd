import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";

const groupSchema = z.object({ id: z.string(), name: z.string() });
const tagSchema = z.object({
  id: z.string(),
  name: z.string(),
  group_id: z.string().nullable(),
});
const vocabularySchema = z.object({
  groups: z.array(groupSchema),
  tags: z.array(tagSchema),
  read_only: z.boolean(),
});

export type TicketTagGroup = z.infer<typeof groupSchema>;
export type TicketTagVocabulary = z.infer<typeof vocabularySchema>;

export const ticketTagGroupsClient = {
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
