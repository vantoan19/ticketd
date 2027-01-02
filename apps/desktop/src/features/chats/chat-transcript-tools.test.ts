import { expect, test } from "vitest";
import type { TranscriptItem } from "./client";
import {
  findChatMatches,
  isContextInjectionStep,
  moveMatch,
  turnOutline,
  visibleStepCount,
} from "./chat-transcript-tools";
import { turns } from "./model";
import { stretchWords } from "./stretch";

const at = "2026-12-02T12:00:00Z";
const chat = { activity: "idle", problem: null } as const;
const user = (
  id: string,
  turn_id: string,
  text: string,
  steer = false,
): TranscriptItem => ({
  id,
  turn_id,
  at,
  kind: "user",
  text,
  steer,
  delivery: "delivered",
});
const response = (
  id: string,
  turn_id: string,
  text: string,
): TranscriptItem => ({
  id,
  turn_id,
  at,
  kind: "response",
  state: "complete",
  text,
});

test("finds literal occurrences in loaded messages, progress and folded Step labels", () => {
  const items: TranscriptItem[] = [
    user("prompt", "turn1", "Check a.txt"),
    response("progress", "turn1", "Checking **a.txt** and a.txt"),
    {
      id: "steps",
      turn_id: "turn1",
      at,
      kind: "steps",
      steps: [
        {
          kind: "read",
          target: "a.txt",
          targets: [{ text: "a.txt" }],
          state: "done",
        },
      ],
    },
    response("done", "turn1", "Checked [a.txt](https://example.com/x.txt)"),
  ];
  const parts = turns(items, chat);
  expect(findChatMatches(parts, "A.TXT", [], "Codex")).toEqual([
    { anchor: "prompt", occurrence: 0 },
    { anchor: "progress", occurrence: 0, turn: "progress" },
    { anchor: "progress", occurrence: 1, turn: "progress" },
    { anchor: "steps:0", occurrence: 0, turn: "progress", stretch: "steps:0" },
    { anchor: "done", occurrence: 0 },
  ]);
  expect(findChatMatches(parts, "x.txt", [], "Codex")).toEqual([]);
  expect(moveMatch(0, -1, 5)).toBe(4);
  expect(moveMatch(4, 1, 5)).toBe(0);
});

test("outlines turns with attached delegations and keeps a steer in its original turn", () => {
  const items: TranscriptItem[] = [
    user("prompt", "turn1", "Check the frontend"),
    response("progress", "turn1", "Starting"),
    {
      id: "delegation",
      turn_id: "turn1",
      at,
      kind: "sub_agent",
      sub_agent: "agent1",
      status: "running",
      run: 1,
      started_at: at,
    },
    user("steer", "turn1", "Check tests too", true),
    response("answer", "turn1", "Done"),
    user("next", "turn2", "Review tests"),
    response("next-answer", "turn2", "Reviewed"),
  ];
  const parts = turns(items, chat);
  expect(turnOutline(parts, items, [])).toEqual([
    {
      id: "turn1",
      anchor: "prompt",
      label: "Check the frontend",
      agents: [{ anchor: "delegation", id: "agent1", label: "Sub-agent" }],
    },
    { id: "turn2", anchor: "next", label: "Review tests", agents: [] },
  ]);
});

test("indexes visible turn failure/stop markers, lone markers, warnings, receipts, and record changes (T-UB710)", () => {
  const items: TranscriptItem[] = [
    user("p1", "t1", "Run checks"),
    {
      id: "s1",
      turn_id: "t1",
      at,
      kind: "steps",
      steps: [
        {
          kind: "read",
          target: "a.txt",
          targets: [{ text: "a.txt" }],
          state: "done",
        },
      ],
    },
    {
      id: "fail-marker",
      turn_id: "t1",
      at,
      kind: "marker",
      reason: "failed",
      message: "You hit your spend cap.",
    },
    user("p2", "t2", "Try again"),
    {
      id: "warn-1",
      turn_id: "t2",
      at,
      kind: "marker",
      reason: "warning",
      message: "MCP bridge timed out",
    },
    {
      id: "req-1",
      turn_id: "t2",
      at,
      kind: "request",
      state: "answered",
      request: "question",
      title: "Mode",
      options: [],
      free_text: true,
      answer: "Fail open",
    },
    {
      id: "rec-1",
      turn_id: "t2",
      at,
      kind: "records",
      changes: [
        {
          kind: "status",
          reference: "T-AB123",
          title: "Record change",
          from: "Todo",
          to: "ready",
        },
      ],
    },
    {
      id: "stop-marker",
      turn_id: "t2",
      at,
      kind: "marker",
      reason: "stopped",
      message: "Paused for review.",
    },
    {
      id: "dup-fail-final",
      turn_id: "t3",
      at,
      kind: "response",
      state: "complete",
      text: "Quota exceeded.",
    },
    {
      id: "dup-fail-marker",
      turn_id: "t3",
      at,
      kind: "marker",
      reason: "failed",
      message: "Quota exceeded.",
    },
    {
      id: "sess-sep-1",
      at,
      kind: "session",
      history: "none",
      count: 0,
    },
    {
      id: "lone-fail",
      at,
      kind: "marker",
      reason: "failed",
      message: "Session crashed unexpectedly.",
    },
    {
      id: "sess-sep-2",
      at,
      kind: "session",
      history: "none",
      count: 0,
    },
    {
      id: "lone-warn",
      at,
      kind: "marker",
      reason: "warning",
      message: "Clock skew detected.",
    },
  ];
  const parts = turns(items, chat);

  expect(findChatMatches(parts, "spend cap", [], "Codex")).toEqual([
    { anchor: "fail-marker", occurrence: 0 },
  ]);
  expect(findChatMatches(parts, "This turn failed", [], "Codex")).toEqual([
    { anchor: "fail-marker", occurrence: 0 },
    { anchor: "dup-fail-marker", occurrence: 0 },
    { anchor: "lone-fail", occurrence: 0 },
  ]);
  expect(findChatMatches(parts, "Paused for review", [], "Codex")).toEqual([
    { anchor: "stop-marker", occurrence: 0 },
  ]);
  expect(findChatMatches(parts, "Quota exceeded", [], "Codex")).toEqual([
    { anchor: "dup-fail-final", occurrence: 0 },
  ]);
  expect(findChatMatches(parts, "Session crashed", [], "Codex")).toEqual([
    { anchor: "lone-fail", occurrence: 0 },
  ]);
  expect(findChatMatches(parts, "MCP bridge", [], "Codex")).toMatchObject([
    { anchor: "warn-1", occurrence: 0, turn: "warn-1" },
  ]);
  expect(findChatMatches(parts, "Clock skew", [], "Codex")).toEqual([
    {
      anchor: "lone-warn",
      occurrence: 0,
      turn: "lone-warn",
      stretch: "lone-warn",
    },
  ]);
  expect(findChatMatches(parts, "Fail open", [], "Codex")).toMatchObject([
    { anchor: "receipt:req-1", occurrence: 0 },
  ]);
  expect(findChatMatches(parts, "T-AB123", [], "Codex")).toEqual([
    { anchor: "receipt-ticket:warn-1:T-AB123", occurrence: 0 },
  ]);
});

test("matches ReceiptRow anchors without double-counting, finds 3rd+ record changes in fold, matches sub_agents_stopped & inSubAgent", () => {
  const items: TranscriptItem[] = [
    user("p1", "t1", "Update records"),
    {
      id: "rec-many",
      turn_id: "t1",
      at,
      kind: "records",
      changes: [
        {
          kind: "status",
          reference: "T-10",
          title: "First ticket",
          from: "Todo",
          to: "In review",
        },
        {
          kind: "document",
          document_id: "doc-1",
          title: "Reset email",
        },
        {
          kind: "document",
          document_id: "doc-2",
          title: "Launch checklist",
        },
      ],
    },
    response("r1", "t1", "Updated all three."),
    {
      id: "stop-sa",
      at,
      kind: "marker",
      reason: "sub_agents_stopped",
      count: 2,
    },
  ];
  const parts = turns(items, chat);
  expect(findChatMatches(parts, "T-10", [], "Codex")).toEqual([
    { anchor: "receipt-ticket:rec-many:T-10", occurrence: 0 },
  ]);
  // Document result rows show their titles before the Created metadata.
  expect(findChatMatches(parts, "Reset email Created", [], "Codex")).toEqual([
    { anchor: "receipt-change:rec-many:1", occurrence: 0 },
  ]);
  expect(
    findChatMatches(parts, "Created the Document Reset email", [], "Codex"),
  ).toMatchObject([{ turn: "rec-many", stretch: "rec-many:0" }]);
  expect(findChatMatches(parts, "Launch checklist", [], "Codex")).toEqual([
    { anchor: "receipt-change:rec-many:2", occurrence: 0 },
  ]);
  expect(findChatMatches(parts, "2 sub-agents", [], "Codex")).toEqual([
    { anchor: "stop-sa", occurrence: 0 },
  ]);

  const failParts = turns(
    [
      user("pf", "tf", "Run"),
      {
        id: "sa-fail",
        turn_id: "tf",
        at,
        kind: "marker",
        reason: "failed",
        message: "Process exited.",
      },
    ],
    chat,
  );
  expect(
    findChatMatches(failParts, "This sub-agent failed", [], "Codex", {
      inSubAgent: true,
    }),
  ).toEqual([{ anchor: "sa-fail", occurrence: 0 }]);
  expect(
    findChatMatches(failParts, "This turn failed", [], "Codex", {
      inSubAgent: true,
    }),
  ).toEqual([]);
});

test("excludes internal context-injection and plan steps from visible tool counts", () => {
  const items: TranscriptItem[] = [
    user("p1", "t1", "Check files"),
    {
      id: "steps-1",
      turn_id: "t1",
      at,
      kind: "steps",
      steps: [
        {
          kind: "other",
          target: "context_injection",
          description: "Injected workspace context",
          state: "done",
        },
        {
          kind: "run",
          variant: "plan",
          target: "Write plan",
          state: "done",
        },
        {
          kind: "read",
          target: "src/app.ts",
          targets: [{ text: "src/app.ts" }],
          state: "done",
        },
        {
          kind: "edit",
          target: "src/app.ts",
          targets: [{ text: "src/app.ts" }],
          added_lines: 12,
          removed_lines: 4,
          state: "done",
        },
      ],
    },
    response("r1", "t1", "Done."),
  ];
  const [turnPart] = turns(items, chat).filter((p) => p.kind === "turn");
  expect(turnPart?.kind).toBe("turn");
  if (turnPart?.kind === "turn") {
    expect(visibleStepCount(turnPart.turn.rows)).toBe(2);
    expect(
      isContextInjectionStep({
        kind: "other",
        target: "context_injection",
        description: "Injected workspace context",
        state: "done",
      }),
    ).toBe(true);
    expect(
      isContextInjectionStep({
        kind: "other",
        target: "Indexed workspace docs",
        state: "done",
      }),
    ).toBe(false);
    expect(stretchWords([turnPart.turn.rows[0]!, turnPart.turn.rows[1]!])).toBe(
      "Planned",
    );
    expect(stretchWords([turnPart.turn.rows[0]!])).toBe("Worked");
    expect(stretchWords([turnPart.turn.rows[0]!, turnPart.turn.rows[2]!])).toBe(
      "Read 1 file",
    );
  }
  expect(
    findChatMatches(turns(items, chat), "context_injection", [], "Codex", {
      density: "standard",
    }),
  ).toEqual([]);
  expect(
    findChatMatches(turns(items, chat), "context_injection", [], "Codex", {
      density: "verbose",
    }),
  ).toHaveLength(1);
  expect(
    findChatMatches(
      turns(items, chat),
      "Injected workspace context",
      [],
      "Codex",
      {
        density: "verbose",
      },
    ),
  ).toHaveLength(1);
});
