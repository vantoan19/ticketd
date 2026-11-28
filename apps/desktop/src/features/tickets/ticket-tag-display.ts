import type {
  TicketTagColor,
  TicketTagLook,
  TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import { useMemo } from "react";
import { skip, ticketTagVocabularyRead, useRead } from "@/lib/workspace-reads";

export type TicketTagDisplay = {
  name: string;
  color: TicketTagColor;
  description: string | null;
  group: string | null;
  look: TicketTagLook;
  primary: boolean;
};

export function ticketTagLabel(tag: TicketTagDisplay) {
  return tag.group ? `${tag.group}: ${tag.name}` : tag.name;
}

/** One vocabulary index per surface. The ticket record still carries names. */
export function ticketTagDisplay(vocabulary?: TicketTagVocabulary) {
  const groups = new Map(
    vocabulary?.groups.map((group, index) => [group.id, { ...group, index }]),
  );
  const definitions = new Map(
    vocabulary?.tags.map((tag, index) => [tag.name, { ...tag, index }]),
  );
  return (names: readonly string[]): TicketTagDisplay[] =>
    names
      .map((name, index) => {
        const tag = definitions.get(name);
        const group = groups.get(tag?.group_id ?? "");
        const color = tag?.color ?? "neutral";
        return {
          name,
          color,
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
}

export function useTicketTagDisplay(enabled: boolean) {
  const { value } = useRead(ticketTagVocabularyRead, enabled ? null : skip);
  return useMemo(() => ticketTagDisplay(value), [value]);
}
