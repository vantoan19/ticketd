import { useState } from "react";
import { useSyncEntries } from "@/features/sync-review/inbox-entries";
import { useInboxAttention } from "@/features/tickets/use-inbox-attention";
import { automationsClient } from "@/features/automations/client";
import type { TodayList } from "@/lib/api/today";
import { read, useRead } from "@/lib/workspace-reads";
import { workingRows } from "./today-working-model";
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

const runsRead = read({
  key: "today-active-runs",
  call: () => automationsClient.allRuns(),
  failure: "read Automation runs",
});

export function useTodayAttention(list: TodayList) {
  const { day } = list;
  const runs = useRead(runsRead, null);
  const attention = useInboxAttention();
  const sync = useSyncEntries(0);
  const conflicts = sync.entries.filter(({ conflict }) => conflict);
  const now = useNow();
  const [local, setLocal] = useState(new Map<string, string | null>());
  const working = workingRows(list, attention, runs.value ?? [], now);
  const workingTickets = new Set(
    working.flatMap(({ tickets }) => [...tickets]),
  );
  const rows = attentionRows(
    attention,
    day,
    now,
    (row) => {
      if (
        row.kind === "chat" &&
        row.chat.today_answer &&
        list.rows.some(
          ({ todo, tick }) => todo.id === row.chat.today_todo_id && tick?.done,
        )
      )
        return true;
      const saved = local.has(row.key)
        ? local.get(row.key)
        : window.localStorage.getItem(storageKey(row));
      return saved === localDefer(row, tomorrowOf(day));
    },
    workingTickets,
  );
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
  const occupied = new Set([
    ...workingTickets,
    ...rows.flatMap((row) => [...attentionTickets(row)]),
  ]);
  const occupiedTodos = new Set([
    ...working.flatMap(({ todo }) => (todo ? [todo.todo.id] : [])),
    ...rows.flatMap((row) =>
      row.kind === "chat" && row.chat.today_todo_id
        ? [row.chat.today_todo_id]
        : [],
    ),
  ]);
  return {
    attention,
    rows,
    occupied,
    occupiedTodos,
    working,
    now,
    defer,
    sync,
    conflicts,
  };
}
