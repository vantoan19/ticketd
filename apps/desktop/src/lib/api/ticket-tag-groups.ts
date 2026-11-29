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
export const ticketTagGlyphs = [
  "bug",
  "pen_tool",
  "sparkles",
  "flask_conical",
  "wrench",
] as const;
export const ticketTagLooks = ["dot", "outline", "tint", "solid"] as const;
const colorSchema = z.enum(ticketTagColors);
const lookSchema = z.enum(ticketTagLooks);

const glyphSchema = z.enum(ticketTagGlyphs);
const iconSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("builtin"), glyph: glyphSchema }),
  z.object({ kind: z.literal("image"), png: z.string() }),
]);

export const tagCollections = ["tickets", "documents", "files"] as const;
export const tagCollectionSchema = z.enum(tagCollections);
export type TagCollection = z.infer<typeof tagCollectionSchema>;
export const tagCollectionLabels: Record<TagCollection, string> = {
  tickets: "Tickets",
  documents: "Documents",
  files: "Files",
};

const groupSchema = z.object({
  id: z.string(),
  name: z.string(),
  look: lookSchema.default("tint"),
  scope: z.array(tagCollectionSchema).default(["tickets"]),
});
const tagSchema = z.object({
  id: z.string(),
  name: z.string(),
  group_id: z.string().nullable(),
  color: colorSchema.default("neutral"),
  description: z.string().nullable().default(null),
  icon: iconSchema.nullable().default(null),
  usage_count: z.number().int().nonnegative().default(0),
  document_usage_count: z.number().int().nonnegative().default(0),
  file_usage_count: z.number().int().nonnegative().default(0),
});
const vocabularySchema = z.object({
  groups: z.array(groupSchema),
  tags: z.array(tagSchema),
  read_only: z.boolean(),
  other_look: lookSchema.default("dot"),
});

const removalSchema = z.object({
  group: groupSchema,
  removal_id: z.uuid(),
  previous_order: z.array(z.string()),
  tags: z.array(z.object({ id: z.string(), name: z.string() })),
});

export type TicketTag = z.infer<typeof tagSchema>;
export type TicketTagGlyph = z.infer<typeof glyphSchema>;
export type TicketTagIcon = z.infer<typeof iconSchema>;
export type TicketTagColor = z.infer<typeof colorSchema>;
export type TicketTagLook = z.infer<typeof lookSchema>;
export type TicketTagGroup = z.infer<typeof groupSchema>;
export type TicketTagVocabulary = z.infer<typeof vocabularySchema>;

/** Vocabulary for an assignment or filter surface in one collection. */
export function tagVocabularyForCollection(
  vocabulary: TicketTagVocabulary | undefined,
  collection: TagCollection,
) {
  if (!vocabulary) return undefined;
  const groups = vocabulary.groups.filter((group) =>
    group.scope.includes(collection),
  );
  if (groups.length === vocabulary.groups.length) return vocabulary;
  const applicable = new Set(groups.map(({ id }) => id));
  return {
    ...vocabulary,
    groups,
    tags: vocabulary.tags.map((tag) =>
      tag.group_id === null || applicable.has(tag.group_id)
        ? tag
        : { ...tag, group_id: null },
    ),
  };
}

export const ticketTagGroupsClient = {
  async updateIcon(id: string, icon: TicketTagIcon | null) {
    await invoke("update_ticket_tag_icon", { id, icon });
  },
  async updateColor(id: string, color: TicketTagColor) {
    await invoke("update_ticket_tag_color", { id, color });
  },
  async updateDescription(id: string, description: string | null) {
    await invoke("update_ticket_tag_description", { id, description });
  },
  async updateLook(groupId: string | null, look: TicketTagLook) {
    await invoke("update_ticket_tag_look", { groupId, look });
  },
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
  async addTag(groupId: string, name: string, requestId: string) {
    return tagSchema.parse(
      await invoke("add_ticket_tag_to_group", { groupId, name, requestId }),
    );
  },
};
