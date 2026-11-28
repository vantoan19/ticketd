import { useEffect, useState } from "react";
import {
  ticketTagGroupsClient,
  type TicketTagGroup,
  type TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { failureText } from "@/lib/api/describe-failure";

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
  const [vocabulary, setVocabulary] = useState<TicketTagVocabulary>();
  const [error, setError] = useState("");
  const [attempt, setAttempt] = useState(0);
  const version = useWorkspaceChange();
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    void ticketTagGroupsClient.read().then(
      (value) => {
        if (live) {
          setVocabulary(value);
          setError("");
        }
      },
      (reason: unknown) => {
        if (live) setError(failureText(reason, "load workspace tags"));
      },
    );
    return () => {
      live = false;
    };
  }, [attempt, enabled, version]);
  return {
    vocabulary,
    error,
    retry: () => setAttempt((previous) => previous + 1),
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
) {
  const options = [];
  const grouped = new Set<string>();
  for (const group of vocabulary?.groups ?? []) {
    const tags =
      vocabulary?.tags.filter((tag) => tag.group_id === group.id) ?? [];
    const previous = tags.find((tag) => assigned.includes(tag.name)) ?? null;
    for (const tag of tags) {
      grouped.add(tag.name);
      options.push({
        value: `tag:${tag.id}`,
        label: tag.name,
        group: group.name,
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
    if (grouped.has(tag)) continue;
    options.push({
      ...ordinaryTagChoice(tag, assigned, false, definitions.get(tag)),
      ...(hasGroups && { group: "Other tags" }),
    });
  }
  return options;
}
