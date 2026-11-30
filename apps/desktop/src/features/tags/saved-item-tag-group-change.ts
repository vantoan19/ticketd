import { useStatusLine } from "@/components/ui/use-status-line";
import type { TicketTagChoice } from "@/features/tickets/ticket-tag-choices";

export type ChangeSavedItemTagGroup = (
  groupId: string,
  expectedTagId: string | null,
  tagId: string | null,
) => Promise<void>;

/** Applies a saved group choice and keeps its Undo guarded by the value written. */
export function useSavedItemTagGroupChange(write: ChangeSavedItemTagGroup) {
  const { show } = useStatusLine();
  return async ({
    group,
    previous,
    next,
  }: Extract<TicketTagChoice, { kind: "group" }>) => {
    const from = previous?.id ?? null;
    const to = next?.id ?? null;
    await write(group.id, from, to);
    if (from !== to) {
      show({
        message: next
          ? `Set ${group.name} to ${next.name}`
          : `Cleared ${group.name}`,
        undo: () => write(group.id, to, from),
      });
    }
  };
}
