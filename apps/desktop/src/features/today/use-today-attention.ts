import { useState } from "react";
import { useSyncEntries } from "@/features/sync-review/inbox-entries";
import { useInboxAttention } from "@/features/tickets/use-inbox-attention";
import { useNow } from "@/lib/use-now";
import {
  attentionRows,
  attentionTickets,
  tomorrowOf,
  waitingAt,
  type TodayAttentionRow,
} from "./today-attention-model";

const storageKey = (row: TodayAttentionRow) => `today:defer:${row.key}`;
const localDefer = (row: TodayAttentionRow, day: string) =>
  `${day}:${waitingAt(row)}`;

export function useTodayAttention(day: string) {
  const attention = useInboxAttention();
  const sync = useSyncEntries(0);
  const conflicts = sync.entries.filter(({ conflict }) => conflict);
  const now = useNow();
  const [local, setLocal] = useState(new Map<string, string | null>());
  const rows = attentionRows(attention, day, now, (row) => {
    const saved = local.has(row.key)
      ? local.get(row.key)
      : window.localStorage.getItem(storageKey(row));
    return saved === localDefer(row, tomorrowOf(day));
  });
  function defer(row: TodayAttentionRow) {
    const value = localDefer(row, tomorrowOf(day));
    window.localStorage.setItem(storageKey(row), value);
    setLocal((previous) => new Map(previous).set(row.key, value));
    return async () => {
      if (window.localStorage.getItem(storageKey(row)) !== value)
        throw new Error("The request changed before Undo.");
      window.localStorage.removeItem(storageKey(row));
      setLocal((previous) => new Map(previous).set(row.key, null));
    };
  }
  const occupied = new Set(rows.flatMap((row) => [...attentionTickets(row)]));
  return { attention, rows, occupied, defer, sync, conflicts };
}
