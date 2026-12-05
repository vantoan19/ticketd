import { expect, test } from "vitest";
import type { TranscriptItem } from "./client";
import {
  findChatMatches,
  moveMatch,
  turnOutline,
} from "./chat-transcript-tools";
import { turns } from "./model";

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
