import { use } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useStatusLine } from "@/components/ui/use-status-line";
import { describeFailure } from "@/lib/api/describe-failure";
import { todayClient, type TodayRecordTarget } from "@/lib/api/today";
import { useNow } from "@/lib/use-now";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { useRead, useWrote } from "@/lib/workspace-reads";

import { useInboxAttention } from "@/features/tickets/use-inbox-attention";
import { workingRows } from "./today-working-model";
import {
  TodayMenusContext,
  TodayWorkNavigation,
  todayRead,
} from "./today-context";

export function TodayMenuItem({
  kind,
  id,
  references,
}: {
  kind: TodayRecordTarget["kind"];
  id?: string;
  references?: string[];
}) {
  return use(TodayMenusContext) ? (
    <TodayMenuAction
      kind={kind}
      {...(id && { id })}
      {...(references && { references })}
    />
  ) : null;
}

function TodayMenuAction({
  kind,
  id,
  references,
}: {
  kind: TodayRecordTarget["kind"];
  id?: string;
  references?: string[];
}) {
  const { Item, Shortcut } = useMenuParts();
  const { value } = useRead(todayRead, null);
  const attention = useInboxAttention();
  const now = useNow();
  const openWork = use(TodayWorkNavigation);
  const work =
    kind === "ticket" && id && value && openWork
      ? workingRows(value, attention, [], now).find(({ tickets }) =>
          tickets.has(id),
        )
      : undefined;
  const wrote = useWrote();
  const status = useStatusLine();
  const blocked = editingBlockedReason(useWorkspaceState());
  const reason = work ? null : blocked;
  const find = (key: string) =>
    value?.rows.find(
      ({ todo, source }) =>
        !todo.deleted_at &&
        todo.target.type === "record" &&
        todo.target.kind === kind &&
        (todo.target.id === key || source.reference === key),
    );
  const existing = id ? find(id) : undefined;
  const keys = references?.filter((key) => !find(key)) ?? (id ? [id] : []);
  const targets = keys.map((key): TodayRecordTarget => ({
    type: "record",
    kind,
    id: key,
  }));

  async function apply() {
    if (work && id && openWork) {
      openWork(id);
      return;
    }
    if (reason) return;
    const requestId = crypto.randomUUID();
    const undoId = crypto.randomUUID();
    const day = value?.day ? { date: value.day } : undefined;
    try {
      if (existing) {
        await todayClient.write(
          { operation: "remove", row: existing.todo.id },
          requestId,
        );
      } else if (references) {
        const bucket = day ?? { date: (await todayClient.list()).day };
        await todayClient.addMany(targets, bucket, requestId);
      } else if (targets[0]) {
        await todayClient.write(
          { operation: "add", target: targets[0], ...(day && { day }) },
          requestId,
        );
      }
      await wrote();
      status.show({
        message: existing
          ? "Off your list"
          : targets.length > 1
            ? `${targets.length} to-dos added`
            : "Added to your to-dos",
        undo: async () => {
          if (references) await todayClient.undoMany(requestId, undoId);
          else
            await todayClient.write({
              operation: "undo",
              request_id: requestId,
            });
          await wrote();
        },
        keyboardUndo: true,
      });
    } catch (error) {
      const failure = describeFailure(error, "update Today");
      status.show({
        message: `${failure.title}. ${failure.sentence}`,
        tone: "error",
      });
    }
  }

  return (
    <Item
      disabled={!!reason || (!existing && !keys.length)}
      reason={reason}
      onSelect={() => void apply()}
    >
      <DesktopIcon name="Calendar" size="inherit" />
      {existing && !work ? "Take off Today" : "Add to Today"}
      {kind === "ticket" && !references && !existing && <Shortcut>D</Shortcut>}
    </Item>
  );
}
