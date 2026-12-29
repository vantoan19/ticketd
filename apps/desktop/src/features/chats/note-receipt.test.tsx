// @vitest-environment jsdom
import { cleanup, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  DocumentNavigation,
  WhiteboardNavigation,
} from "@/features/documents/navigation";
import { renderWithReads } from "@/test/render-with-reads";
import { RESTORED_NOTES } from "./board-chat";
import type { RecordChange } from "./client";
import { ReceiptRow } from "./ReceiptRow";

let body: string;
let calls: [string, Record<string, unknown>][];
const note = () => ({
  id: "n1",
  board_id: "spring",
  body,
  x: 0,
  y: 0,
  width: 240,
  color: null,
  created_at: "2026-01-01T00:00:00Z",
  author: "codex",
  chat_id: "c1",
});

beforeEach(() => {
  body = "Shorter";
  calls = [];
  mockIPC((command, args) => {
    calls.push([command, (args ?? {}) as Record<string, unknown>]);
    if (command === "show_note") return note();
    if (command === "change_notes") return [];
    return null;
  });
});
afterEach(() => {
  cleanup();
  clearMocks();
});

const changes: RecordChange[] = [
  {
    kind: "notes_added",
    board_id: "spring",
    note_ids: ["a", "b", "c"],
    beside: false,
  },
  {
    kind: "notes_rewritten",
    board_id: "spring",
    notes: [
      {
        id: "n1",
        before: "Long words",
        after: "Shorter",
        mark: { author: null, chat_id: null },
      },
    ],
  },
];
const open = vi.fn();
const show = () =>
  renderWithReads(
    <StatusLineRegion>
      <WhiteboardNavigation value={open}>
        <ReceiptRow changes={changes} onMore={() => {}} />
      </WhiteboardNavigation>
    </StatusLineRegion>,
  );
const written = () => calls.filter(([command]) => command === "change_notes");

it("opens the exact created Document from its row and leaves a deleted result readable", async () => {
  const openDocument = vi.fn();
  renderWithReads(
    <DocumentNavigation value={openDocument}>
      <ReceiptRow
        changes={[
          ...changes,
          { kind: "document", document_id: "d9", title: "Retry report" },
          {
            kind: "document",
            document_id: "d10",
            title: "Old draft",
            gone: "deleted",
          },
        ]}
        onMore={() => {}}
      />
    </DocumentNavigation>,
  );
  await userEvent.click(
    screen.getByRole("button", { name: "Retry report Created" }),
  );
  expect(openDocument).toHaveBeenCalledWith("d9");
  expect(screen.getByText("Old draft (deleted)")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Old draft/ })).toBeNull();
});

it("goes to the added notes on their board", async () => {
  show();
  await userEvent.click(screen.getByRole("button", { name: "3 notes" }));
  expect(open).toHaveBeenCalledWith({ note: ["a", "b", "c"] });
});

it("puts the earlier text and its writer back, as a step to undo", async () => {
  const step = vi.fn();
  window.addEventListener(
    RESTORED_NOTES,
    (event) => {
      step((event as CustomEvent).detail);
      event.preventDefault();
    },
    { once: true },
  );
  show();
  await userEvent.click(screen.getByRole("button", { name: "Restore 1 note" }));
  await waitFor(() => expect(step).toHaveBeenCalled());
  expect(written()[0]![1]).toMatchObject({
    changes: [
      {
        id: "n1",
        body: "Long words",
        was: "Shorter",
        mark: { author: null, chat_id: null },
      },
    ],
  });
  expect(step.mock.calls[0]![0]).toMatchObject({
    boardId: "spring",
    message: "Restored the note",
    step: {
      before: [{ body: "Shorter", mark: { author: "codex", chat_id: "c1" } }],
    },
  });
});

it("offers Restore for a rewrite folded under N more", () => {
  renderWithReads(
    <ReceiptRow
      changes={[changes[0]!, changes[0]!, changes[1]!]}
      onMore={() => {}}
    />,
  );
  expect(screen.getByRole("button", { name: "1 more" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Restore 1 note" })).toBeTruthy();
});

it("says what each Restore puts back when it is not plain from the row", async () => {
  mockIPC((command) =>
    command === "list_boards"
      ? [
          { id: "spring", name: "Spring", created_at: "" },
          { id: "autumn", name: "Autumn", created_at: "" },
        ]
      : null,
  );
  const rewrote = changes[1] as Extract<
    RecordChange,
    { kind: "notes_rewritten" }
  >;
  renderWithReads(
    <ReceiptRow
      changes={[rewrote, { ...rewrote, board_id: "autumn" }]}
      onMore={() => {}}
    />,
  );
  await screen.findByRole("button", { name: "Restore 1 note on Spring" });
  screen.getByRole("button", { name: "Restore 1 note on Autumn" });
});

it("keeps a plain Restore for the one rewrite that leads the row", () => {
  renderWithReads(<ReceiptRow changes={[changes[1]!]} onMore={() => {}} />);
  screen.getByRole("button", { name: "Restore" });
});

it("says when the Undo of a Restore fails", async () => {
  let writes = 0;
  mockIPC((command) => {
    if (command === "show_note") return note();
    if (command === "change_notes")
      return writes++
        ? Promise.reject({ code: "disk_full", message: "full" })
        : [];
    return null;
  });
  show();
  await userEvent.click(screen.getByRole("button", { name: "Restore 1 note" }));
  await userEvent.click(await screen.findByRole("button", { name: "Undo" }));
  expect((await screen.findByText(/undo that/)).textContent).toBeTruthy();
});

it("leaves newer text and says so", async () => {
  mockIPC((command, args) => {
    calls.push([command, (args ?? {}) as Record<string, unknown>]);
    if (command === "show_note") return note();
    if (command === "change_notes")
      return Promise.reject({ code: "conflict", message: "changed" });
    return null;
  });
  show();
  await userEvent.click(screen.getByRole("button", { name: "Restore 1 note" }));
  expect(
    await screen.findByText(
      "The note changed since the rewrite and was left as it is",
    ),
  ).toBeTruthy();
});
