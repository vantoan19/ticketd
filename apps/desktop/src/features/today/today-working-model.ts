import type { ListedRun } from "@/features/automations/client";
import type { ChatSummary } from "@/features/chats/client";
import type { TodayList, TodayRow, TodayTicketWork } from "@/lib/api/today";
import type { Attention } from "@/features/tickets/use-inbox-attention";
import { activeWork, chatTickets } from "./today-attention-model";

export type TodayWork =
  | { kind: "chat"; chat: ChatSummary }
  | { kind: "run"; run: ListedRun }
  | { kind: "elsewhere"; device?: string | undefined };

export type TodayWorkRow = TodayWork & {
  key: string;
  title: string;
  agent: string;
  /** A stable start for sorting and separate newest activity for elapsed words. */
  since: string;
  lastWord: string;
  tickets: ReadonlySet<string>;
  todo?: TodayRow | undefined;
  reminder?: string | null | undefined;
};

function matchesTicket(row: TodayRow, tickets: ReadonlySet<string>) {
  return Boolean(row.source.reference && tickets.has(row.source.reference));
}

export function workingRows(
  list: TodayList,
  attention: Attention | null,
  runs: ListedRun[],
  now: number,
): TodayWorkRow[] {
  const work: TodayWorkRow[] = [];
  const linked = (tickets: ReadonlySet<string>) =>
    list.rows.find((row) => matchesTicket(row, tickets));
  const activeRuns = runs.filter(
    ({ status }) => status === "queued" || status === "running",
  );
  for (const chat of attention?.chats ?? []) {
    if (!activeWork(chat, now)) continue;
    const tickets = chatTickets(chat);
    const todo =
      list.rows.find(
        ({ todo }) =>
          todo.id === chat.today_todo_id ||
          (todo.target.type === "record" &&
            todo.target.kind === "chat" &&
            todo.target.id === chat.id),
      ) ?? linked(tickets);
    if (!tickets.size && !chat.today_todo_id && !todo) continue;
    const first = chat.first_ticket ?? [...tickets][0];
    const firstTodo =
      first && list.rows.find(({ source }) => source.reference === first);
    work.push({
      kind: "chat",
      key: `chat:${chat.id}`,
      chat,
      tickets,
      todo,
      title:
        (firstTodo || todo)?.source.title ||
        chat.first_ticket_title ||
        chat.title,
      agent:
        chat.started_agent_name ||
        (todo?.todo.id === chat.today_todo_id
          ? todo?.todo.delegation?.agent_label
          : undefined) ||
        chat.harness_name,
      since: chat.turn_started_at ?? chat.created_at,
      lastWord: chat.updated_at,
    });
  }
  for (const run of activeRuns) {
    const tickets = new Set(run.ticket ? [run.ticket.reference] : []);
    work.push({
      kind: "run",
      key: `run:${run.id}`,
      title: run.automation_name,
      agent: "Automation",
      since: run.created_at,
      lastWord: run.created_at,
      tickets,
      todo: linked(tickets),
      run,
    });
  }
  const remote = list.rows.filter(
    ({ todo, tick, source }) =>
      list.device_id &&
      todo.delegation &&
      todo.delegation.device_id !== list.device_id &&
      !todo.delegation.answered &&
      !tick?.done &&
      !source.trashed &&
      !source.missing &&
      !["Done", "Canceled", "Duplicate", "In review"].includes(
        source.status ?? "",
      ),
  );
  const external = (list.ticket_work ?? []).filter(
    ({ last_word }) => Date.parse(last_word) + 12 * 60 * 60_000 > now,
  );
  const sameAgent = (todo: TodayRow, source: TodayTicketWork) =>
    todo.source.reference === source.reference &&
    todo.todo.delegation?.agent_label === source.agent &&
    todo.todo.delegation?.device_label === source.device;
  for (const todo of remote) {
    const delegation = todo.todo.delegation!;
    const source = external.find((source) => sameAgent(todo, source));
    work.push({
      kind: "elsewhere",
      key: `delegation:${todo.todo.id}`,
      title: todo.source.title,
      agent: delegation.agent_label,
      device: delegation.device_label,
      since: delegation.since,
      lastWord: source?.last_word ?? delegation.since,
      tickets: new Set(todo.source.reference ? [todo.source.reference] : []),
      todo,
    });
  }
  for (const source of external) {
    if (list.rows.some((todo) => sameAgent(todo, source))) continue;
    if (
      (attention?.chats ?? []).some(
        (chat) =>
          chatTickets(chat).has(source.reference) &&
          [chat.started_agent_name, chat.harness_name, chat.model].some(
            (name) =>
              name?.toLocaleLowerCase() === source.agent.toLocaleLowerCase(),
          ) &&
          (!source.device ||
            !list.device_label ||
            source.device === list.device_label),
      )
    )
      continue;
    const tickets = new Set([source.reference]);
    work.push({
      kind: "elsewhere",
      key: `external:${JSON.stringify([source.reference, source.agent, source.device])}`,
      title: source.title,
      agent: source.agent,
      device:
        source.device && source.device !== list.device_label
          ? source.device
          : undefined,
      since: source.since,
      lastWord: source.last_word,
      tickets,
      todo: linked(tickets),
    });
  }
  return work
    .map((row) => ({
      ...row,
      reminder:
        row.todo?.reminder?.due_at ??
        [...row.tickets]
          .map((reference) => attention?.reminders.get(reference))
          .find(Boolean),
    }))
    .sort((a, b) => Date.parse(b.since) - Date.parse(a.since));
}
