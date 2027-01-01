import { invoke } from "@/lib/api/bridge-failure";
import { g, type Infer } from "@/lib/wire-guard";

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
export const colorSchema = g.enum(ticketTagColors);
const lookSchema = g.enum(ticketTagLooks);

/** A built-in glyph's stored name. Rust validates it; newer versions may add names this one cannot draw. */
const glyphSchema = g.string();
const iconSchema = g.discriminatedUnion("kind", [
  g.object({ kind: g.literal("builtin"), glyph: glyphSchema }),
  g.object({ kind: g.literal("image"), png: g.string() }),
]);

export const tagCollections = ["tickets", "documents", "files"] as const;
export const tagCollectionSchema = g.enum(tagCollections);
export type TagCollection = Infer<typeof tagCollectionSchema>;
export const tagCollectionLabels: Record<TagCollection, string> = {
  tickets: "Tickets",
  documents: "Documents",
  files: "Files",
};

const groupSchema = g.object({
  id: g.string(),
  name: g.string(),
  look: lookSchema.default("tint"),
  scope: g.array(tagCollectionSchema).default(["tickets"]),
});
const tagSchema = g.object({
  id: g.string(),
  name: g.string(),
  group_id: g.string().nullable(),
  color: colorSchema.default("neutral"),
  description: g.string().nullable().default(null),
  icon: iconSchema.nullable().default(null),
  converted_to_type: g.boolean().optional(),
  usage_count: g.number().int().nonnegative().default(0),
  document_usage_count: g.number().int().nonnegative().default(0),
  file_usage_count: g.number().int().nonnegative().default(0),
  note_usage_count: g.number().int().nonnegative().default(0),
});
const vocabularySchema = g.object({
  groups: g.array(groupSchema),
  tags: g.array(tagSchema),
  read_only: g.boolean(),
  other_look: lookSchema.default("dot"),
});

const removalSchema = g.object({
  group: groupSchema,
  removal_id: g.uuid(),
  previous_order: g.array(g.string()),
  tags: g.array(g.object({ id: g.string(), name: g.string() })),
});

export type TicketTag = Infer<typeof tagSchema>;
export type TicketTagIcon = Infer<typeof iconSchema>;
export type TicketTagColor = Infer<typeof colorSchema>;
export type TicketTagLook = Infer<typeof lookSchema>;
export type TicketTagGroup = Infer<typeof groupSchema>;
export type TicketTagVocabulary = Infer<typeof vocabularySchema>;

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

/** Ticket pickers use types for these names, while saved filters can still read the tags. */
export function isConvertedTicketTag(
  vocabulary: TicketTagVocabulary | undefined,
  tag: string,
) {
  const name = tag.trim().toLowerCase();
  return (
    vocabulary?.tags.some(
      (item) => item.converted_to_type && item.name === name,
    ) ?? false
  );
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
  async undoRemoval(removal: Infer<typeof removalSchema>) {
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
