import { describe, expect, test } from "vitest";
import type { ChatSummary, Rank } from "@/features/chats/client";
import type { Attention } from "@/features/tickets/use-inbox-attention";
import type { Entry } from "@/lib/api/inbox";
import type { TodayList } from "@/lib/api/today";
import { attentionRows, attentionTickets } from "./today-attention-model";
import { projectInboxAttention } from "@/features/tickets/inboxModel";

const day = "2026-12-29";
const now = Date.parse(`${day}T10:00:00Z`);
const earlier = "2026-12-28T10:00:00Z";

function chat(
  id: string,
  rank: Rank,
  reference: string,
  timestamp = earlier,
): ChatSummary {
  return {
    id,
    title: id,
    harness_name: "Codex",
    tickets: [{ reference, status: "In review" }],
    retention: "active",
    activity: "waiting",
    needs_you: true,
    muted: true,
    created_at: earlier,
    updated_at: timestamp,
    status: { rank, unseen: false, word: rank },
  };
}

function review(
  id: number,
  reference: string,
  deferred_until: string | null = null,
): Entry {
  return {
    id,
    reference,
    title: reference,
    kind: "status",
    from_value: "In progress",
    to_value: "In review",
    timestamp: earlier,
    read: true,
    editing_agent: "Codex",
    review_cycle: {
      id: String(id),
      plan_id: "plan",
      plan_name: "Plan",
      started_at: null,
      deferred_until,
    },
  };
}

function attention(
  entries: Entry[],
  waitingChats: ChatSummary[],
  chats = waitingChats,
): Attention {
  return {
    entries,
    waitingChats,
    chats,
    needsCount: 0,
    loading: false,
    error: null,
    reload() {},
    statuses: new Map(),
    reminders: new Map(),
    latestStatusChanges: new Map(),
  };
}

describe("Today attention precedence", () => {
  test("retains both muted Chats on one ticket and removes overlapping work, including reviews in a Plan", () => {
    const first = chat("first", "question", "T-AB1");
    const second = chat("second", "approval", "T-AB1", `${day}T02:00:00Z`);
    const working = chat("working", "working", "T-AB2");
    const problem = chat("problem", "failed", "T-AB3");
    const rows = attentionRows(
      attention(
        [
          review(1, "T-AB1"),
          review(2, "T-AB2"),
          review(3, "T-AB3"),
          review(4, "T-AB4"),
        ],
        [second, first, problem],
        [second, first, working, problem],
      ),
      day,
      now,
      () => false,
    );
    expect(rows.map(({ key }) => key)).toEqual([
      "chat:first",
      "chat:second",
      "plan:plan",
    ]);
    expect([...attentionTickets(rows[2]!)]).toEqual(["T-AB3", "T-AB4"]);
    expect(rows[2]).toMatchObject({ problem });
  });

  test("shows a deferred cycle on its return date and excludes old reviews and setup issues", () => {
    const setup = {
      ...chat("setup", "blocked", "T-AB5"),
      problem: "probe_failed" as const,
    };
    const expired = {
      ...review(3, "T-AB3"),
      timestamp: "2026-12-20T00:00:00Z",
    };
    const model = attention(
      [review(1, "T-AB1", "2026-12-30"), review(2, "T-AB2", day), expired],
      [setup],
    );
    const rows = attentionRows(model, day, now, () => false);
    expect(rows).toHaveLength(1);
    expect([...attentionTickets(rows[0]!)]).toEqual(["T-AB2"]);
  });

  test("takes usage-limit attention from the shared Inbox projection", () => {
    const limited = {
      ...chat("limited", "idle", "T-AB1"),
      problem: "usage_limit" as const,
    };
    const opensLater = { ...limited, limit_resets_at: now / 1_000 + 60 };
    expect(
      attentionRows(attention([], [], [opensLater]), day, now, () => false),
    ).toEqual([]);
    const ready = {
      ...limited,
      status: { ...limited.status, rank: "blocked" as const },
    };
    expect(
      attentionRows(attention([], [ready]), day, now, () => false)[0],
    ).toMatchObject({ key: "chat:limited" });
  });
});
test("both attention surfaces preserve two questions and hide the displaced review and run", () => {
  const question = chat("question", "question", "T-AB1");
  const permission = chat("permission", "approval", "T-AB1");
  const run = {
    ...review(1, "T-AB1"),
    id: -1,
    kind: "automation_run",
    run_needs_you: true,
  };
  delete run.review_cycle;
  const answer = {
    ...chat("answer", "idle", "T-AB2"),
    tickets: [{ reference: "T-AB2", status: "In progress" as const }],
    today_todo_id: "row-id",
    today_answer: {
      turn: "reply",
      ended_at: earlier,
      background_failed: false,
    },
  };
  const model = attention(
    [review(1, "T-AB1"), run],
    [question, permission],
    [question, permission, answer],
  );
  const inbox = projectInboxAttention(model, now);
  expect(inbox.entries).toEqual([]);
  expect(inbox.waitingChats.map(({ id }) => id)).toEqual([
    "question",
    "permission",
    "answer",
  ]);
  expect(inbox.needsCount).toBe(3);
  expect(
    attentionRows(model, day, now, () => false).map(({ key }) => key),
  ).toEqual(["chat:question", "chat:permission", "chat:answer"]);
});

test("keeps a delegated answer after reading it, then lets it age out", () => {
  const completed = {
    ...chat("answer", "idle", "T-AB1"),
    today_todo_id: "delegated",
    today_answer: {
      turn: "answer-turn",
      ended_at: earlier,
      background_failed: true,
    },
    tickets: [{ reference: "T-AB1", status: "In progress" }],
  };
  const ordinary = { ...completed, id: "unassigned", today_todo_id: undefined };
  const model = attention([], [], [completed, ordinary]);
  expect(
    attentionRows(model, day, now, () => false).map(({ key }) => key),
  ).toEqual(["chat:answer"]);
  expect(attentionRows(model, day, now + 7 * 86_400_000, () => false)).toEqual(
    [],
  );
  completed.tickets[0]!.status = "Done";
  expect(attentionRows(model, day, now, () => false)).toEqual([]);
});

test("busy tickets suppress competing problems, and an overlapping reminder stays actionable without adding to the count", () => {
  const problem = chat("blocked", "blocked", "T-AB1");
  const question = chat("question", "question", "T-AB2");
  const due = {
    ...review(1, "T-AB2"),
    kind: "reminder",
    to_value: earlier,
  };
  delete due.review_cycle;
  const projection = projectInboxAttention(
    {
      ...attention([due], [problem, question]),
      busyTickets: new Set(["T-AB1"]),
      reminders: new Map([["T-AB2", earlier]]),
    },
    now,
  );
  expect(projection.waitingChats.map(({ id }) => id)).toEqual(["question"]);
  expect(projection.entries).toEqual([due]);
  expect(projection.needsCount).toBe(1);
});

test("a reopening restores an answer before its Chat summary refreshes", () => {
  const answered = {
    ...chat("answer", "idle", "T-AB1"),
    today_todo_id: "delegated",
    today_answer: {
      turn: "answer-turn",
      ended_at: earlier,
      background_failed: false,
    },
    tickets: [{ reference: "T-AB1", status: "Done" }],
  };
  const model = {
    ...attention([], [], [answered]),
    closedChatTickets: new Set(["T-AB1"]),
  };
  expect(projectInboxAttention(model, now).needsCount).toBe(0);
  expect(attentionRows(model, day, now, () => false)).toEqual([]);
  model.closedChatTickets.clear();
  expect(projectInboxAttention(model, now).needsCount).toBe(1);
  expect(
    attentionRows(model, day, now, () => false).map(({ key }) => key),
  ).toEqual(["chat:answer"]);
});

test("a review counts only after the Automation releases the ticket", () => {
  const model = {
    ...attention([review(1, "T-AB1")], []),
    busyTickets: new Set(["T-AB1"]),
  };
  expect(projectInboxAttention(model, now).needsCount).toBe(0);
  expect(attentionRows(model, day, now, () => false)).toEqual([]);
  model.busyTickets.clear();
  expect(projectInboxAttention(model, now).needsCount).toBe(1);
  expect(attentionRows(model, day, now, () => false)).toHaveLength(1);
});

test("a detached Chat follows its to-do ticket's live status in Today and Inbox", () => {
  const answered = {
    ...chat("detached", "idle", "T-AB1"),
    tickets: [],
    today_todo_id: "delegated",
    today_answer: {
      turn: "answer-turn",
      ended_at: earlier,
      background_failed: false,
    },
  };
  const model = {
    ...attention([], [], [answered]),
    closedChatTickets: new Set<string>(),
    closedTodayTodos: new Set(["delegated"]),
  };
  expect(projectInboxAttention(model, now).needsCount).toBe(0);
  expect(attentionRows(model, day, now, () => false)).toEqual([]);
  model.closedTodayTodos.clear();
  expect(projectInboxAttention(model, now).needsCount).toBe(1);
  expect(
    attentionRows(model, day, now, () => false).map(({ key }) => key),
  ).toEqual(["chat:detached"]);
});

test("a reopened answer survives a stale same-day automatic tick in either refresh order", () => {
  const answered = {
    ...chat("answer", "idle", "T-AB1"),
    today_todo_id: "delegated",
    today_answer: {
      turn: "answer-turn",
      ended_at: earlier,
      background_failed: false,
    },
  };
  const todo: TodayList["rows"][number]["todo"] = {
    id: "delegated",
    target: { type: "record", kind: "ticket", id: "ticket-id" },
    note: null,
    bucket: { date: day },
    rank: 0,
    origin: {
      id: "origin",
      created_at: earlier,
      actor: null,
      device_label: null,
      checkout_label: null,
      channel: null,
      source_label: null,
    },
    delegation: null,
    updated_at: earlier,
    revision: "revision",
    deleted_at: null,
  };
  const automatic = {
    todo_id: todo.id,
    day,
    done: true,
    automatic: true,
    updated_at: earlier,
    revision: "tick",
    snapshot: todo,
  };
  const source = {
    title: "Ticket",
    reference: "T-AB1",
    trashed: false,
    missing: false,
    status: "Done" as const,
  };
  const model = {
    ...attention([], [], [answered]),
    closedChatTickets: new Set<string>(),
    closedTodayTodos: new Set([todo.id]),
    openTodayTicketTodos: new Set<string>(),
  };
  const visible = (
    tick: TodayList["rows"][number]["tick"],
    row = { todo, source },
  ) =>
    attentionRows(model, day, now, () => false, undefined, [
      { ...row, tick },
    ]).map(({ key }) => key);

  expect(visible(automatic)).toEqual([]);
  expect(visible(null)).toEqual([]);
  model.closedTodayTodos.clear();
  model.openTodayTicketTodos.add(todo.id);
  expect(visible(automatic)).toEqual(["chat:answer"]);
  expect(visible(null)).toEqual(["chat:answer"]);
  expect(visible({ ...automatic, automatic: false })).toEqual([]);
  expect(visible({ ...automatic, day: "2026-12-28" })).toEqual([]);
  expect(
    visible(automatic, { todo, source: { ...source, missing: true } }),
  ).toEqual([]);
  expect(
    visible(automatic, { todo: { ...todo, deleted_at: earlier }, source }),
  ).toEqual([]);
  model.openTodayTicketTodos.clear();
  expect(visible(automatic)).toEqual([]);
});

test("a waiting visit appears once in Inbox and Today even when its Chat is also waiting", () => {
  const chatQuestion = chat("old-question", "question", "T-AB1");
  const question = {
    id: "ticket",
    reference: "T-AB1",
    title: "Missing file name",
    visit: "pause-1",
    since: earlier,
    question: "Which version of Windows?",
  };
  const inbox = {
    ...attention([review(1, "T-AB1")], [chatQuestion]),
    needsInfo: [question],
  };
  expect(projectInboxAttention(inbox, now).needsCount).toBe(1);
  const rows = attentionRows(inbox, day, now, () => false);
  expect(rows).toEqual([
    { kind: "needs-info", key: "needs-info:pause-1", question },
  ]);
  expect([...attentionTickets(rows[0]!)]).toEqual(["T-AB1"]);
  expect(
    attentionRows(
      { ...inbox, entries: [], waitingChats: [], needsInfo: [] },
      day,
      now,
      () => false,
    ),
  ).toEqual([]);
});

test("a planning Chat counts when its handoff waits for the person, not for a question", () => {
  const planning = { ...chat("plan", "question", "T-AB1"), planning: true };
  const shown = (row: ChatSummary) => {
    const model = attention([], [row]);
    return {
      today: attentionRows(model, day, now, () => false).map(({ key }) => key),
      inbox: projectInboxAttention(model, now).waitingChats.map(({ id }) => id),
    };
  };
  expect(shown(planning)).toEqual({ today: [], inbox: [] });
  expect(shown({ ...planning, handoff_waits: true })).toEqual({
    today: ["chat:plan"],
    inbox: ["plan"],
  });
});

test("a handoff that waits at a usage limit is in the Inbox before the limit resets", () => {
  const limited = {
    ...chat("limit", "question", "T-AB1"),
    problem: "usage_limit" as const,
    limit_resets_at: Math.floor(now / 1000) + 3600,
  };
  const inbox = (row: ChatSummary) =>
    projectInboxAttention(attention([], [row]), now).waitingChats.map(
      ({ id }) => id,
    );
  expect(inbox(limited)).toEqual([]);
  expect(inbox({ ...limited, handoff_waits: true })).toEqual(["limit"]);
});
