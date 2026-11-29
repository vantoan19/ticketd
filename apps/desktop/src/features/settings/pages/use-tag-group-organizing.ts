import { useRef, useState, type DragEvent } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { toFailure } from "@/lib/api/bridge-failure";
import { describeFailure, sentence } from "@/lib/api/describe-failure";
import {
  ticketTagGroupsClient,
  type TicketTagGroup,
} from "@/lib/api/ticket-tag-groups";
import {
  ticketTagVocabularyRead,
  updateRead,
  useWrote,
} from "@/lib/workspace-reads";

const dragType = "application/x-ticketd-tag-group";

export function useTagGroupOrganizing(
  groups: TicketTagGroup[],
  disabled: boolean,
) {
  const status = useStatusLine();
  const wrote = useWrote();
  const working = useRef(false);
  const [pending, setPending] = useState(false);
  const [target, setTarget] = useState<string | null>(null);
  const drag = useRef<{ groupId: string; order: string[] } | null>(null);
  const order = groups.map(({ id }) => id);

  async function run(verb: string, operation: () => Promise<void>) {
    if (working.current) return;
    working.current = true;
    setPending(true);
    try {
      await operation();
    } catch (reason) {
      const failure = describeFailure(reason, verb, { readable: true });
      status.show({
        message: `${failure.title}. ${failure.sentence}`,
        tone: "error",
        details: failure.details,
        ...(failure.action === "retry" && {
          action: { label: "Retry", run: () => run(verb, operation) },
        }),
      });
    } finally {
      working.current = false;
      setPending(false);
    }
  }

  async function remove(group: TicketTagGroup) {
    await run(`remove ${group.name}`, async () => {
      const removal = await ticketTagGroupsClient.remove(group.id);
      await wrote({
        fills: [
          updateRead(ticketTagVocabularyRead, null, (vocabulary) => ({
            ...vocabulary,
            groups: vocabulary.groups.filter(({ id }) => id !== group.id),
            tags: vocabulary.tags.map((tag) =>
              tag.group_id === group.id ? { ...tag, group_id: null } : tag,
            ),
          })),
        ],
      });
      status.show({
        message: `Removed ${removal.group.name}. Its tags stay assigned to their items`,
        undo: async () => {
          try {
            await ticketTagGroupsClient.undoRemoval(removal);
            await wrote();
          } catch (reason) {
            const failure = toFailure(reason);
            if (failure.code !== "conflict") throw reason;
            status.show({
              message: `Couldn't restore ${removal.group.name}. ${sentence(failure.message)}`,
              tone: "error",
            });
          }
        },
      });
    });
  }

  function move(groupId: string, targetId: string, expectedOrder = order) {
    if (disabled || groupId === targetId) return;
    void run("move the group", async () => {
      await ticketTagGroupsClient.move(groupId, targetId, expectedOrder);
      await wrote();
    });
  }

  function endDrag() {
    drag.current = null;
    setTarget(null);
  }

  function dragHandle(group: TicketTagGroup) {
    return {
      draggable: true,
      onDragStart(event: DragEvent) {
        drag.current = { groupId: group.id, order };
        event.dataTransfer.effectAllowed = "move";
        event.dataTransfer.setData(dragType, group.id);
      },
      onDragEnd: endDrag,
    };
  }

  function dropTarget(group: TicketTagGroup) {
    return {
      onDragOver(event: DragEvent) {
        if (
          disabled ||
          working.current ||
          !drag.current ||
          drag.current.groupId === group.id ||
          !event.dataTransfer.types.includes(dragType)
        )
          return;
        event.preventDefault();
        event.dataTransfer.dropEffect = "move";
        setTarget(group.id);
      },
      onDragLeave(event: DragEvent) {
        if (
          event.relatedTarget instanceof Node &&
          event.currentTarget.contains(event.relatedTarget)
        )
          return;
        setTarget((previous) => (previous === group.id ? null : previous));
      },
      onDrop(event: DragEvent) {
        const source = drag.current;
        if (!source || event.dataTransfer.getData(dragType) !== source.groupId)
          return;
        event.preventDefault();
        endDrag();
        move(source.groupId, group.id, source.order);
      },
    };
  }

  return { pending, remove, move, target, dragHandle, dropTarget };
}
