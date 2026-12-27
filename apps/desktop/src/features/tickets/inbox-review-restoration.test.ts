// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test } from "vitest";
import {
  hasReviewRestorations,
  pruneEmptyReviewRestorations,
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

test("hasReviewRestorations and readReviewRestorations ignore legacy [] keys without mutating storage", () => {
  localStorage.setItem("ticketd.inbox-review-undo:legacy-only", "[]");
  localStorage.setItem("ticketd.inbox-review-undo:legacy-read", "[]");

  expect(hasReviewRestorations()).toBe(false);
  expect(readReviewRestorations("legacy-read")).toEqual([]);
  expect(localStorage.getItem("ticketd.inbox-review-undo:legacy-only")).toBe(
    "[]",
  );
  expect(localStorage.getItem("ticketd.inbox-review-undo:legacy-read")).toBe(
    "[]",
  );
});

test("pruneEmptyReviewRestorations removes legacy [] keys and preserves valid and unrelated keys", () => {
  const restoration = restorationFor(entry, transition);
  localStorage.setItem("ticketd.inbox-review-undo:legacy-stale", "[]");
  localStorage.setItem("ticketd.inbox-review-undo:legacy-spaced", " [ ] ");
  localStorage.setItem("ticketd.other-key", "[]");
  writeReviewRestorations("ws-real", [restoration]);

  pruneEmptyReviewRestorations();

  expect(
    localStorage.getItem("ticketd.inbox-review-undo:legacy-stale"),
  ).toBeNull();
  expect(
    localStorage.getItem("ticketd.inbox-review-undo:legacy-spaced"),
  ).toBeNull();
  expect(localStorage.getItem("ticketd.other-key")).toBe("[]");
  expect(hasReviewRestorations()).toBe(true);
  expect(readReviewRestorations("ws-real")).toEqual([restoration]);
});
