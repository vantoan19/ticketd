import { expect, test, vi } from "vitest";
import { client } from "./client";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

test("reads a page of list rows without bodies", async () => {
  const filter = {
    query: "",
    project: null,
    unlinked: false,
    plan: null,
    status: null,
    tags: [],
    availability: null,
    family: null,
    limit: 50,
    offset: 0,
  };
  const row = {
    id: "1",
    local_number: 1,
    reference: "T-KQ1",
    title: "Work",
    status: "Todo",
    trashed: false,
    project_id: null,
    plan_id: null,
    availability: "Blocked",
    updated_at: "2026-11-04T00:00:00Z",
    tags: ["ui"],
    latest_update: {
      activity_id: "a1",
      brief: { text: "Checkpoint", truncated: false },
      reported_at: "2026-11-04T00:00:00Z",
      updated_at: "2026-11-04T00:00:00Z",
      editing_agent: null,
      supporting_document_id: null,
    },
    source: {
      provider: "github",
      provider_name: "GitHub",
      place: "owner/repo",
      place_label: "owner / repo",
      number: "#98",
      display: "owner/repo#98",
      ownership: "external",
      unavailable: false,
      status_choices: ["Todo", "In progress", "In review"],
      duplicate_target: null,
    },
    parent: { reference: "T-KQ2", title: "Parent", trashed: false },
    duplicate_of: null,
    prerequisites: { total: 2, unresolved: 1 },
    publication_pending: false,
    first_unresolved: {
      reference: "T-KQ3",
      title: "Unfinished blocker",
      status: "Todo",
      trashed: false,
      unresolved: true,
    },
  };
  bridge.invoke.mockResolvedValueOnce([row]);
  await expect(client.findTicketRows(filter)).resolves.toEqual([row]);
  expect(bridge.invoke).toHaveBeenCalledWith("find_ticket_rows", { filter });
  const typed = {
    ...row,
    ticket_type: { id: "bugs", name: "Bug", icon: "bug", color: "red" },
  };
  const page = { rows: [typed], next_offset: 50 };
  bridge.invoke.mockResolvedValueOnce(page);
  await expect(client.findTicketRowPage(filter)).resolves.toEqual(page);
  expect(bridge.invoke).toHaveBeenLastCalledWith("find_ticket_rows", {
    filter,
    withContinuation: true,
  });
  bridge.invoke.mockResolvedValueOnce([{ ...row, local_number: undefined }]);
  await expect(client.findTicketRows(filter)).rejects.toThrow(/local_number/);
  bridge.invoke.mockResolvedValueOnce([
    { ...row, source: { ...row.source, place_label: undefined } },
  ]);
  await expect(client.findTicketRows(filter)).rejects.toThrow(/place_label/);
});
