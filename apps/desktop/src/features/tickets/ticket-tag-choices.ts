import { useMemo } from "react";
import { tagVocabularyForCollection } from "@/lib/api/ticket-tag-groups";
import type {
  TicketTagGroup,
  TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import { skip, ticketTagVocabularyRead, useRead } from "@/lib/workspace-reads";

type Tag = TicketTagVocabulary["tags"][number];

export type TicketTagChoice =
  | { kind: "ordinary"; name: string; removing: boolean }
  | {
      kind: "group";
      group: TicketTagGroup;
      previous: Tag | null;
      next: Tag | null;
    };

export function useTicketTagVocabulary(enabled: boolean) {
  const { value, failure, retry } = useRead(
    ticketTagVocabularyRead,
    enabled ? null : skip,
  );
  return {
    vocabulary: useMemo(
      () => tagVocabularyForCollection(value, "tickets"),
      [value],
    ),
    error: failure ? `${failure.title}. ${failure.sentence}` : "",
    retry,
  };
}

export function ordinaryTagChoice(
  name: string,
  assigned: readonly string[],
  creating = false,
  appearance?: Pick<Tag, "color" | "icon">,
) {
  const removing = assigned.includes(name);
  return {
    value: `other:${name}`,
    label: creating ? `Create “${name}”` : name,
    selected: removing,
    color: appearance?.color ?? "neutral",
    artwork: appearance?.icon ?? null,
    change: { kind: "ordinary", name, removing } satisfies TicketTagChoice,
  };
}

/** Shared ordering, selection and clear choices for saved tickets and drafts. */
export function ticketTagChoices(
  assigned: readonly string[],
  suggestions: readonly string[],
  vocabulary: TicketTagVocabulary | undefined,
  hideConverted = false,
) {
  const options = [];
  const grouped = new Set<string>();
  for (const group of vocabulary?.groups ?? []) {
    const tags =
      vocabulary?.tags.filter((tag) => tag.group_id === group.id) ?? [];
    // A retained draft can have several members after the vocabulary changes.
    // Creation applies staged tags in order, so the last member is its value.
    const previous = assigned.reduce<Tag | null>(
      (selection, name) => tags.find((tag) => tag.name === name) ?? selection,
      null,
    );
    for (const tag of tags) {
      grouped.add(tag.name);
      if (hideConverted && tag.converted_to_type) continue;
      options.push({
        value: `tag:${tag.id}`,
        label: tag.name,
        group: group.name,
        groupId: `tag-group:${group.id}`,
        selected: tag.id === previous?.id,
        color: tag.color,
        artwork: tag.icon,
        change: {
          kind: "group",
          group,
          previous,
          next: tag,
        } satisfies TicketTagChoice,
      });
    }
    options.push({
      value: `empty:${group.id}`,
      label: `No ${group.name.toLowerCase()}`,
      group: group.name,
      groupId: `tag-group:${group.id}`,
      selected: previous === null,
      color: "neutral" as const,
      artwork: null,
      change: {
        kind: "group",
        group,
        previous,
        next: null,
      } satisfies TicketTagChoice,
    });
  }
  const hasGroups = (vocabulary?.groups.length ?? 0) > 0;
  const definitions = new Map(vocabulary?.tags.map((tag) => [tag.name, tag]));
  for (const tag of new Set([...suggestions, ...assigned])) {
    if (
      grouped.has(tag) ||
      (hideConverted && definitions.get(tag)?.converted_to_type)
    )
      continue;
    options.push({
      ...ordinaryTagChoice(tag, assigned, false, definitions.get(tag)),
      ...(hasGroups && { group: "Tags", groupId: "ordinary-tags" }),
    });
  }
  return options;
}
