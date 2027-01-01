import { tagVocabularyForCollection } from "@/lib/api/ticket-tag-groups";
import type {
  TicketTagColor,
  TicketTagIcon,
  TicketTagLook,
  TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import { useMemo } from "react";
import { skip, ticketTagVocabularyRead, useRead } from "@/lib/workspace-reads";

export type TicketTagDisplay = {
  name: string;
  color: TicketTagColor;
  icon: TicketTagIcon | null;
  description: string | null;
  group: string | null;
  look: TicketTagLook;
  primary: boolean;
};

export function ticketTagLabel(tag: TicketTagDisplay) {
  return tag.group ? `${tag.group}: ${tag.name}` : tag.name;
}

/** One vocabulary index per surface. The ticket record still carries names. */
export function ticketTagDisplay(
  vocabulary?: TicketTagVocabulary,
  hideConverted = false,
) {
  const groups = new Map(
    vocabulary?.groups.map((group, index) => [group.id, { ...group, index }]),
  );
  const definitions = new Map(
    vocabulary?.tags.map((tag, index) => [tag.name, { ...tag, index }]),
  );
  const tagsFor = (names: readonly string[]): TicketTagDisplay[] =>
    names
      .filter(
        (name) => !hideConverted || !definitions.get(name)?.converted_to_type,
      )
      .map((name, index) => {
        const tag = definitions.get(name);
        const group = groups.get(tag?.group_id ?? "");
        const color = tag?.color ?? "neutral";
        return {
          name,
          color,
          icon: tag?.icon ?? null,
          description: tag?.description ?? null,
          group: group?.name ?? null,
          look: group?.look ?? vocabulary?.other_look ?? "dot",
          primary: group?.index === 0,
          groupOrder: group?.index ?? groups.size + Number(color === "neutral"),
          vocabularyOrder: tag?.index ?? definitions.size + index,
        };
      })
      .sort(
        (a, b) =>
          a.groupOrder - b.groupOrder || a.vocabularyOrder - b.vocabularyOrder,
      );
  const primary = vocabulary?.groups[0];
  return {
    tagsFor,
    primaryHasIcons:
      !!primary &&
      !!vocabulary?.tags.some(
        (tag) =>
          tag.group_id === primary.id &&
          tag.icon &&
          (!hideConverted || !tag.converted_to_type),
      ),
  };
}

export function useTicketTagDisplay(enabled: boolean) {
  const { value } = useRead(ticketTagVocabularyRead, enabled ? null : skip);
  return useMemo(
    () => ticketTagDisplay(tagVocabularyForCollection(value, "tickets"), true),
    [value],
  );
}
