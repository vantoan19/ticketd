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

const removalSchema = z.object({
  group: groupSchema,
  previous_order: z.array(z.string()),
  tags: z.array(z.object({ id: z.string(), name: z.string() })),
});

export type TicketTagGroup = z.infer<typeof groupSchema>;
export type TicketTagVocabulary = z.infer<typeof vocabularySchema>;

export const ticketTagGroupsClient = {
  async rename(group: TicketTagGroup, name: string) {
    await invoke("rename_ticket_tag_group", {
      groupId: group.id,
      expectedName: group.name,
      name,
    });
  },
  async move(groupId: string, targetId: string, expectedOrder: string[]) {
    await invoke("move_ticket_tag_group", { groupId, targetId, expectedOrder });
  },
  async remove(groupId: string) {
    return removalSchema.parse(
      await invoke("remove_ticket_tag_group", { groupId }),
    );
  },
  async undoRemoval(removal: z.infer<typeof removalSchema>) {
    await invoke("undo_ticket_tag_group_removal", { removal });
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
