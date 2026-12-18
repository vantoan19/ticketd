import { expect, test } from "vitest";
import type { ChatStatus } from "@/features/chats/client";
import {
  attentionGroup,
  waitingChats,
  needsYou,
  type Entry,
} from "./inboxModel";

const now = new Date(2026, 10, 16, 12);
const review: Entry = {
  id: 1,
  reference: "T-KQ1",
  title: "Review",
  kind: "status",
  from_value: "In progress",
  to_value: "In review",
  timestamp: now.toISOString(),
  read: true,
  editing_agent: "codex",
};
const context = {
  statuses: new Map([["T-KQ1", "In review"]]),
  reminders: new Map<string, string | null>(),
  latestStatusChanges: new Map([[review.reference, review]]),
};

test("read agent reviews need the person until the ticket leaves In review", () => {
  expect(needsYou(review, context, now)).toBe(true);
  expect(needsYou({ ...review, editing_agent: null }, context, now)).toBe(
    false,
  );
  expect(
    needsYou({ ...review, editing_agent: "local-person" }, context, now),
  ).toBe(false);
  expect(
    needsYou(
      review,
      { ...context, statuses: new Map([["T-KQ1", "Done"]]) },
      now,
    ),
  ).toBe(false);
});
test("only the current due reminder needs attention, independent of read state", () => {
  const due = new Date(2026, 10, 16, 9).toISOString();
  const entry = { ...review, kind: "reminder", to_value: due };
  expect(
    needsYou(entry, { ...context, reminders: new Map([["T-KQ1", due]]) }, now),
  ).toBe(true);
  const future = new Date(2026, 10, 17, 9).toISOString();
  expect(
    needsYou(
      { ...entry, to_value: future },
      { ...context, reminders: new Map([["T-KQ1", future]]) },
      now,
    ),
  ).toBe(false);
  expect(
    needsYou(
      entry,
      { ...context, reminders: new Map([["T-KQ1", future]]) },
      now,
    ),
  ).toBe(false);
  expect(
    needsYou(entry, { ...context, reminders: new Map([["T-KQ1", null]]) }, now),
  ).toBe(false);
});
test("only read entries before today move to Earlier", () => {
  const yesterday = new Date(2026, 10, 15, 23).toISOString();
  expect(attentionGroup({ read: true, timestamp: yesterday }, now)).toBe(
    "Earlier",
  );
  expect(attentionGroup({ read: false, timestamp: yesterday }, now)).toBe(
    "Updates",
  );
  expect(attentionGroup(review, now)).toBe("Updates");
});
test("waiting Chats are the ones the Chat overview counts, in list order", () => {
  const ranks: ChatStatus["rank"][] = [
    "approval",
    "working",
    "question",
    "done",
    "failed",
    "idle",
  ];
  expect(
    waitingChats(
      ranks.map((rank) => ({
        id: rank,
        status: { rank, unseen: false, word: rank },
      })),
    ).map((entry) => entry.id),
  ).toEqual(["approval", "question", "failed"]);
});

test("waitingChats deduplicates by Chat ID while preserving first-seen Active-then-Archived order", () => {
  const entry = (
    id: string,
    rank: ChatStatus["rank"],
    word: string,
  ): { id: string; status: ChatStatus } => ({
    id,
    status: { rank, unseen: true, word },
  });

  const active = [
    entry("chat-active-working", "working", "Working"),
    entry("chat-active-approval", "approval", "Approval needed"),
    entry("chat-archived-approval", "approval", "Approval needed"),
    entry("chat-archived-question", "question", "Question"),
  ];
  const archived = [
    entry("chat-archived-idle", "idle", "Idle"),
    entry(
      "chat-archived-approval",
      "approval",
      "Approval needed (archived copy)",
    ),
    entry("chat-archived-failed", "failed", "Failed"),
    entry("chat-archived-question", "question", "Question (archived copy)"),
  ];

  const result = waitingChats([...active, ...archived]);
  expect(result.map((chat) => [chat.id, chat.status.word])).toEqual([
    ["chat-active-approval", "Approval needed"],
    ["chat-archived-approval", "Approval needed"],
    ["chat-archived-question", "Question"],
    ["chat-archived-failed", "Failed"],
  ]);
});

test("a historical agent review does not reactivate after a later local transition to In review", () => {
  const later = {
    ...review,
    timestamp: new Date(2026, 10, 16, 13).toISOString(),
    editing_agent: null,
  };
  expect(
    needsYou(
      review,
      { ...context, latestStatusChanges: new Map([[review.reference, later]]) },
      new Date(2026, 10, 16, 14),
    ),
  ).toBe(false);
});
