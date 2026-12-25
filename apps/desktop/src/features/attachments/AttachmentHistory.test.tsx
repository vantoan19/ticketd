// @vitest-environment jsdom
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { attachments, type AttachmentRevision } from "@/lib/api/attachments";
import { deferred } from "@/lib/workspace-reads/test-support";
import { AttachmentHistory } from "./AttachmentHistory";

function version(
  id: string,
  savedAt: Date,
  fields: Partial<AttachmentRevision> = {},
): AttachmentRevision {
  return {
    id,
    filename: "preview.png",
    size_bytes: 256,
    first_saved_at: savedAt.toISOString(),
    saved_at: savedAt.toISOString(),
    author: "File reviewer",
    label: null,
    current: false,
    ...fields,
  };
}

function renderHistory(attempt = 0) {
  const onSelect = vi.fn();
  const onKeep = vi.fn();
  const view = render(
    <AttachmentHistory
      id="file"
      attempt={attempt}
      selected={undefined}
      onSelect={onSelect}
      onDetails={() => {}}
      keep={{ onOpen: onKeep, pending: false, expanded: false }}
    />,
  );
  return { ...view, onSelect, onKeep };
}

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

test("History reserves placeholder rows for a read longer than 300 ms", async () => {
  vi.useFakeTimers();
  const result = deferred<AttachmentRevision[]>();
  vi.spyOn(attachments, "history").mockReturnValue(result.promise);
  renderHistory();
  act(() => vi.advanceTimersByTime(299));
  expect(screen.queryByRole("status", { name: "Loading versions" })).toBeNull();
  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByRole("status", { name: "Loading versions" })).toBeTruthy();

  await act(async () => {
    result.resolve([version("original", new Date(), { current: true })]);
  });
  expect(screen.queryByRole("status", { name: "Loading versions" })).toBeNull();
  expect(screen.getByText(/Earlier versions appear here/)).toBeTruthy();
});

test("History keeps loaded versions alongside Retry when a refresh fails", async () => {
  vi.useFakeTimers();
  const current = version("original", new Date(), {
    current: true,
    label: "Baseline",
  });
  const historySpy = vi
    .spyOn(attachments, "history")
    .mockResolvedValueOnce([current]);
  const { rerender, onSelect, onKeep } = renderHistory(0);

  await act(async () => {});
  expect(screen.getByRole("button", { name: /Baseline/ })).toBeTruthy();
  expect(screen.getByText(/Earlier versions appear here/)).toBeTruthy();

  const refresh = deferred<AttachmentRevision[]>();
  historySpy.mockReturnValueOnce(refresh.promise);
  rerender(
    <AttachmentHistory
      id="file"
      attempt={1}
      selected={undefined}
      onSelect={onSelect}
      onDetails={() => {}}
      keep={{ onOpen: onKeep, pending: false, expanded: false }}
    />,
  );
  act(() => vi.advanceTimersByTime(300));
  expect(screen.queryByRole("status", { name: "Loading versions" })).toBeNull();
  expect(screen.getByRole("button", { name: /Baseline/ })).toBeTruthy();

  await act(async () => {
    refresh.reject(new Error("network offline"));
  });
  expect(screen.getByText(/Couldn’t load versions/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
  expect(screen.getByRole("button", { name: /Baseline/ })).toBeTruthy();
  expect(screen.queryByText(/Earlier versions appear here/)).toBeNull();
});

test("History identifies the target’s original upload after an older file was merged", async () => {
  const original = version("file", new Date("2026-12-10T12:00:00Z"), {
    current: true,
  });
  const sourceUploaded = new Date("2026-12-01T12:00:00Z");
  const merged = version("merged", sourceUploaded, {
    label: "Earlier source",
    merged_source: {
      id: "source",
      uploaded_at: sourceUploaded.toISOString(),
      tags: ["handoff"],
    },
  });
  vi.spyOn(attachments, "history").mockResolvedValue([original, merged]);
  renderHistory();

  const current = await screen.findByRole("button", {
    name: /Current version/,
  });
  expect(current.textContent).toContain("Original upload");
  const source = screen.getByRole("button", { name: /Earlier source/ });
  expect(source.textContent).toContain("Original tags · handoff");
});

test("a long history folds older automatic revisions and keeps named versions and expired gaps visible", async () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2026, 11, 10, 12));
  const current = version("current", new Date(), { current: true });
  const recent = version("recent", new Date(2026, 11, 9, 12));
  const older = Array.from({ length: 14 }, (_, index) =>
    version("old-" + index, new Date(2026, 11, 4, 13, 30 - index), {
      author: "Older editor",
    }),
  );
  const kept = version("kept", new Date(2026, 11, 1, 12), {
    label: "Review round 1",
  });
  const expired = version("expired", new Date(2026, 10, 29, 12), {
    expired_at: "2026-12-10T00:00:00Z",
  });
  vi.spyOn(attachments, "history").mockResolvedValue([
    current,
    recent,
    ...older,
    kept,
    expired,
  ]);
  const { onSelect, onKeep } = renderHistory();
  await act(async () => {});

  const list = screen.getByRole("navigation", { name: "Versions" });
  expect(within(list).getByText("Yesterday")).toBeTruthy();
  expect(
    within(list).getByRole("button", { name: /Review round 1/ }),
  ).toBeTruthy();
  expect(within(list).getByText("1 revision expired")).toBeTruthy();
  expect(within(list).queryByText("Older editor")).toBeNull();
  const group = within(list).getByRole("button", { name: /14 versions/ });
  expect(group.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(group);
  const rows = within(list).getAllByRole("button", { name: /Older editor/ });
  expect(rows).toHaveLength(14);
  const firstRevision = rows[0];
  if (!firstRevision) throw new Error("Expected an older revision");
  fireEvent.click(firstRevision);
  expect(onSelect).toHaveBeenCalledWith(older[0]);
  fireEvent.click(group);
  expect(within(list).queryByText("Older editor")).toBeNull();

  expect(screen.getByText(/Unmarked revisions expire 30 days/)).toBeTruthy();
  const keep = screen.getByRole("button", { name: "Keep this version…" });
  fireEvent.click(keep);
  expect(onKeep).toHaveBeenCalledWith(keep);
});
