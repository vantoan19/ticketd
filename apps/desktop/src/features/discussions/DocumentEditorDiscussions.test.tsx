// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { DocumentEditor } from "@/features/documents/DocumentEditor";
import { documents } from "@/features/documents/api";
import { discussions } from "@/lib/api/discussions";
import { TickingChanges } from "@/test/ticking-changes";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
// No change was asked for in these discussions.
vi.mock("@/lib/api/discussion-changes", () => ({
  changes: { list: () => Promise.resolve([]) },
}));
vi.mock("@/lib/sync-review-api", () => ({
  syncReview: { conflicts: vi.fn(async () => []) },
}));
vi.mock("@/features/documents/api", () => ({
  documents: {
    save: vi.fn(),
    show: vi.fn(),
    version: vi.fn().mockRejectedValue(new Error("unconfigured")),
    setTrashed: vi.fn(),
    links: vi.fn().mockResolvedValue([[], []]),
    row: vi.fn().mockRejectedValue(new Error("unconfigured")),
    recent: vi.fn(),
    search: vi.fn(),
  },
}));
vi.mock("@/lib/api/discussions", () => ({
  discussions: {
    seen: vi.fn(async () => {}),
    list: vi.fn(),
    thread: vi.fn(),
    start: vi.fn(),
  },
}));

const document = {
  id: "d1",
  title: "Spec",
  body: "Retry automatically.",
  summary: null,
  created_at: "now",
  updated_at: "now",
  trashed: false,
};

beforeEach(() => {
  vi.mocked(discussions.list).mockResolvedValue({
    discussions: [],
    next_offset: null,
  });
});
afterEach(cleanup);

it("offers comments beside the saved Document, read-only while it is in Trash", async () => {
  vi.mocked(documents.setTrashed).mockImplementation(async (_id, trashed) => ({
    ...document,
    trashed,
  }));
  render(
    <TickingChanges>
      <DocumentEditor initial={document} onClose={vi.fn()} onSaved={vi.fn()} />
    </TickingChanges>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Discussion" }));
  expect(screen.getByRole("textbox", { name: "New comment" })).toBeTruthy();
  expect(discussions.list).toHaveBeenCalledWith(
    { kind: "document", id: "d1" },
    false,
  );

  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Document actions" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Move to Trash" }),
  );
  await waitFor(() =>
    expect(screen.queryByRole("textbox", { name: "New comment" })).toBeNull(),
  );
  fireEvent.click(screen.getByRole("button", { name: "Restore" }));
  expect(
    await screen.findByRole("textbox", { name: "New comment" }),
  ).toBeTruthy();
});
