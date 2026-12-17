// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test } from "vitest";
import {
  hasReviewRestorations,
  readReviewRestorations,
  restorationFor,
  writeReviewRestorations,
} from "./inbox-review-restoration";

const entry = {
  id: 11,
  reference: "T-KQ1",
  title: "Review change",
  kind: "status",
  from_value: "In progress",
  to_value: "In review",
  timestamp: "2026-12-01T09:00:00Z",
  read: false,
  editing_agent: "codex",
};

const transition = {
  kind: "status",
  from_value: "Done",
  to_value: "In review",
  timestamp: "2026-12-01T10:00:00Z",
  editing_agent: "local-person",
};

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  localStorage.clear();
});

test("writing empty restorations removes the workspace key instead of storing []", () => {
  const restoration = restorationFor(entry, transition);
  writeReviewRestorations("ws-1", [restoration]);
  expect(hasReviewRestorations()).toBe(true);
  expect(readReviewRestorations("ws-1")).toEqual([restoration]);

  writeReviewRestorations("ws-1", []);
  expect(localStorage.getItem("ticketd.inbox-review-undo:ws-1")).toBeNull();
  expect(hasReviewRestorations()).toBe(false);
  expect(readReviewRestorations("ws-1")).toEqual([]);
});

test("legacy [] keys are ignored and removed by hasReviewRestorations and readReviewRestorations", () => {
  localStorage.setItem("ticketd.inbox-review-undo:legacy-only", "[]");
  expect(hasReviewRestorations()).toBe(false);
  expect(
    localStorage.getItem("ticketd.inbox-review-undo:legacy-only"),
  ).toBeNull();

  localStorage.setItem("ticketd.inbox-review-undo:legacy-read", "[]");
  expect(readReviewRestorations("legacy-read")).toEqual([]);
  expect(
    localStorage.getItem("ticketd.inbox-review-undo:legacy-read"),
  ).toBeNull();

  const restoration = restorationFor(entry, transition);
  localStorage.setItem("ticketd.inbox-review-undo:legacy-stale", "[]");
  writeReviewRestorations("ws-real", [restoration]);
  expect(hasReviewRestorations()).toBe(true);
  expect(
    localStorage.getItem("ticketd.inbox-review-undo:legacy-stale"),
  ).toBeNull();
  expect(readReviewRestorations("ws-real")).toEqual([restoration]);
});
