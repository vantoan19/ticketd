import { expect, test } from "vitest";
import {
  agentActivity,
  chatIdentities,
  elapsed,
  type ActivityInput,
} from "@/features/agents/activity";
import type { Agent } from "@/features/agents/client";
import type { ChatSummary } from "@/features/chats/client";
import type { AgentWork } from "@/lib/api/agent-work";

const scout = {
  id: "a1",
  name: "Scout",
  runs_with: { harness: "codex", model: null },
} as Agent;

const chat = (
  id: string,
  rank: ChatSummary["status"]["rank"],
  at: string,
  more: Partial<ChatSummary> = {},
) =>
  ({
    id,
    title: id,
    updated_at: at,
    needs_you: ["approval", "question", "blocked", "failed"].includes(rank),
    status: { rank, word: rank, label: rank, detail: null, unseen: false },
    current_step: null,
    preview: null,
    ...more,
  }) as ChatSummary;

const asked = (
  chatId: string,
  state: AgentWork["request"]["state"],
  more: { resumable?: boolean } = {},
) =>
  ({
    request: {
      id: `${chatId}-${state}`,
      agent_id: "a1",
      chat_id: chatId,
      state,
      resumable: false,
      paused: false,
      ...more,
    },
    question: "Is this safe?",
    asked_at: "2026-12-20T08:00:00Z",
    title: "Retries",
  }) as AgentWork;

const of = (input: Partial<ActivityInput>) =>
  agentActivity({
    agents: [scout],
    agentChats: [
      {
        agent_id: "a1",
        name: "Scout",
        harness: "codex",
        chat_ids: ["one", "two"],
        responsible_for: [],
      },
    ],
    chats: [],
    work: [],
    unavailable: new Map(),
    ...input,
  }).get("a1")!;

test("what waits on the person comes before what is running", () => {
  const { now } = of({
    chats: [
      chat("one", "working", "2026-12-20T10:00:00Z"),
      chat("two", "question", "2026-12-20T09:00:00Z"),
    ],
  });
  expect(now).toMatchObject({ kind: "needs", item: { chatId: "two" } });
});

test("a working Agent counts the questions queued behind it", () => {
  const { now } = of({
    chats: [chat("one", "working", "2026-12-20T10:00:00Z")],
    work: [asked("one", "waiting"), asked("one", "waiting")],
  });
  expect(now).toMatchObject({ kind: "working", waiting: 2 });
});

test.each([
  ["unconfirmed", false, "Delivery unknown"],
  ["unanswered", false, "No reply"],
  ["stopped", true, "Interrupted"],
] as const)("a %s question waits on the person", (state, resumable, word) => {
  const { now } = of({
    chats: [chat("one", "idle", "2026-12-20T10:00:00Z")],
    work: [asked("one", state, { resumable })],
  });
  expect(now).toMatchObject({ kind: "needs", item: { state: word } });
});

test("a Chat shared by two Agents gives its state to the one it is on", () => {
  const theirs = asked("one", "working");
  const mine = asked("one", "answered");
  const activity = agentActivity({
    agents: [scout, { ...scout, id: "a2" }],
    agentChats: [
      {
        agent_id: "a1",
        name: "Scout",
        harness: "codex",
        chat_ids: ["one"],
        responsible_for: [],
      },
      {
        agent_id: "a2",
        name: "Payments",
        harness: "codex",
        chat_ids: ["one"],
        responsible_for: [],
      },
    ],
    chats: [chat("one", "working", "2026-12-20T10:00:00Z")],
    // Newest first: the Chat is on the other Agent's question.
    work: [{ ...theirs, request: { ...theirs.request, agent_id: "a2" } }, mine],
    unavailable: new Map(),
  });
  expect(activity.get("a2")!.now.kind).toBe("working");
  expect(activity.get("a1")!.now.kind).toBe("available");
  expect(activity.get("a1")!.items).toMatchObject([
    { state: "Replied", shared: true },
  ]);
});

test("an Agent with nothing going on says when it was last used", () => {
  const { now } = of({
    chats: [chat("one", "done", "2026-12-20T10:00:00Z")],
  });
  expect(now).toEqual({
    kind: "available",
    lastUsed: "2026-12-20T10:00:00Z",
  });
});

test("a Chat app that cannot start work makes its free Agents unavailable", () => {
  const { now } = of({ unavailable: new Map([["codex", "Sign in"]]) });
  expect(now).toEqual({ kind: "unavailable", why: "Sign in" });
});

test("elapsed time is read in two units at most", () => {
  const since = "2026-12-20T10:00:00Z";
  const after = (seconds: number) =>
    elapsed(since, Date.parse(since) + seconds * 1000);
  expect([after(31), after(2285), after(3840)]).toEqual([
    "31s",
    "38m 5s",
    "1h 4m",
  ]);
});

test("a shared Chat shows nobody, and a handed-over one who has it now", () => {
  const entry = (agent_id: string, responsible_for: string[]) => ({
    agent_id,
    name: agent_id,
    harness: "codex",
    chat_ids: ["shared", "handed"],
    responsible_for,
  });
  expect(
    chatIdentities([entry("reviewer", ["handed"]), entry("builder", [])]),
  ).toEqual(
    new Map([
      ["shared", null],
      ["handed", "reviewer"],
    ]),
  );
});
