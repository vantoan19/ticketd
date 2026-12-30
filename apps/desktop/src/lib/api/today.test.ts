import { expect, test, vi } from "vitest";
import { invoke } from "./bridge-failure";
import { todayClient } from "./today";

vi.mock("./bridge-failure", () => ({ invoke: vi.fn() }));

test("reads a dated Today row and writes an Undo with its own retry receipt", async () => {
  const day = "2026-12-29";
  const todo = {
    id: "todo",
    target: { type: "text", words: "Call the printer" },
    note: "Ask for Ava",
    bucket: { date: day },
    rank: 1024,
    origin: {
      id: "origin",
      created_at: "2026-12-29T08:00:00Z",
      actor: "Codex",
      device_label: null,
      checkout_label: null,
      channel: "command_line",
      source_label: null,
    },
    delegation: null,
    updated_at: "2026-12-29T08:00:00Z",
    revision: "rev",
    deleted_at: null,
  };
  const row = {
    todo,
    tick: null,
    source: {
      title: "Call the printer",
      reference: null,
      trashed: false,
      missing: false,
      status: null,
    },
  };
  const list = { day, next_read_ms: 20_000, rows: [row] };
  vi.mocked(invoke).mockResolvedValueOnce(list);
  await expect(todayClient.list()).resolves.toEqual(list);
  vi.mocked(invoke).mockResolvedValueOnce({
    ...list,
    rows: [{ ...row, todo: { ...todo, rank: "1024" } }],
  });
  await expect(todayClient.list()).rejects.toThrow();

  const undo = { operation: "undo", request_id: "remove-receipt" } as const;
  const change = {
    ...row,
    previous_todo: { ...todo, deleted_at: "2026-12-29T08:20:00Z" },
    previous_tick: null,
  };
  vi.mocked(invoke).mockResolvedValueOnce(change);
  await expect(todayClient.write(undo, "undo-receipt")).resolves.toEqual(
    change,
  );
  expect(invoke).toHaveBeenLastCalledWith("today_write", {
    action: undo,
    requestId: "undo-receipt",
  });
});
