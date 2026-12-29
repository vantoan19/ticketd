// @vitest-environment jsdom
import { beforeEach, expect, test, vi } from "vitest";
import { client } from "@/lib/api/client";
import {
  historyClient,
  historyEntrySchema,
  type Entry,
} from "@/lib/api/history";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

beforeEach(() => {
  vi.clearAllMocks();
});

test("lists valid history entries with optional origin and credited_to defaults", async () => {
  bridge.invoke.mockResolvedValueOnce([
    {
      kind: "status",
      from_value: "In progress",
      to_value: "In review",
      timestamp: "2026-12-01T09:00:00Z",
      editing_agent: "codex",
      credited_to: {
        chat_id: "chat-1",
        sub_agent: "sa-1",
        title: "Reviewer",
      },
      origin: {
        id: "orig-1",
        created_at: "2026-12-01T09:00:00Z",
        actor: "codex",
        device_label: "Laptop",
        checkout_label: "ticketd",
        channel: "desktop",
        source_label: null,
      },
    },
    {
      kind: "status",
      from_value: "Todo",
      to_value: "In progress",
      timestamp: "2026-12-01T08:00:00Z",
      editing_agent: null,
      credited_to: null,
      origin: null,
    },
  ]);

  const result: Entry[] = await historyClient.list("T-KQ1");

  expect(bridge.invoke).toHaveBeenCalledWith("ticket_history", {
    reference: "T-KQ1",
  });
  expect(result).toEqual([
    {
      kind: "status",
      from_value: "In progress",
      to_value: "In review",
      timestamp: "2026-12-01T09:00:00Z",
      editing_agent: "codex",
      credited_to: {
        chat_id: "chat-1",
        retention: "active",
        sub_agent: "sa-1",
        title: "Reviewer",
      },
      origin: {
        id: "orig-1",
        created_at: "2026-12-01T09:00:00Z",
        actor: "codex",
        device_label: "Laptop",
        checkout_label: "ticketd",
        channel: "desktop",
        source_label: null,
      },
    },
    {
      kind: "status",
      from_value: "Todo",
      to_value: "In progress",
      timestamp: "2026-12-01T08:00:00Z",
      editing_agent: null,
      origin: null,
    },
  ]);
});

test("ignores malformed credited_to without failing valid history entries", async () => {
  bridge.invoke.mockResolvedValueOnce([
    {
      kind: "status",
      from_value: "Todo",
      to_value: "In review",
      timestamp: "2026-12-01T09:00:00Z",
      editing_agent: "codex",
      credited_to: { chat_id: 123 },
    },
  ]);

  const result = await historyClient.list("T-KQ2");
  expect(result).toHaveLength(1);
  expect(result[0]?.credited_to).toBeUndefined();
});

test("rejects non-array payloads and invalid entries with the expected errors", async () => {
  bridge.invoke.mockResolvedValueOnce({ entries: [] });
  await expect(historyClient.list("T-KQ3")).rejects.toThrow(
    "Invalid history returned by workspace",
  );

  bridge.invoke.mockResolvedValueOnce([null]);
  await expect(historyClient.list("T-KQ3")).rejects.toThrow(
    "Invalid history entry",
  );

  bridge.invoke.mockResolvedValueOnce([
    {
      kind: "status",
      from_value: "Todo",
      to_value: "In review",
      timestamp: "2026-12-01T09:00:00Z",
      editing_agent: 42,
    },
  ]);
  await expect(historyClient.list("T-KQ3")).rejects.toThrow(
    "Invalid history entry",
  );

  bridge.invoke.mockResolvedValueOnce([
    {
      kind: "status",
      from_value: "Todo",
      to_value: "In review",
      timestamp: "2026-12-01T09:00:00Z",
      editing_agent: "codex",
      origin: { id: 123 },
    },
  ]);
  await expect(historyClient.list("T-KQ3")).rejects.toThrow(
    "Invalid history entry",
  );
});

test("keeps exactOptionalPropertyTypes compatibility with historyEntrySchema", () => {
  const explicitUndefined: Entry = {
    kind: "status",
    from_value: "Todo",
    to_value: "In review",
    timestamp: "2026-12-01T09:00:00Z",
    editing_agent: null,
    credited_to: undefined,
    origin: undefined,
  };
  expect(historyEntrySchema.parse(explicitUndefined)).toEqual({
    kind: "status",
    from_value: "Todo",
    to_value: "In review",
    timestamp: "2026-12-01T09:00:00Z",
    editing_agent: null,
  });
});

test("a ticket's Activity keeps the names its history has", async () => {
  const change = {
    kind: "status",
    from_value: "In progress",
    to_value: "In progress",
    timestamp: "2026-12-28T09:00:00Z",
    editing_agent: null,
  };
  const history = [
    {
      ...change,
      from_project_status: { id: "drafting", name: "Drafting", color: "teal" },
      to_project_status: { id: "scheduled", name: "Scheduled", color: "blue" },
    },
    { ...change, kind: "assigned_agent", from_agent: "Folio", to_agent: "Ada" },
    { ...change, kind: "field:f1", field: { id: "f1", name: "Channel" } },
  ];
  const feed = history.map((event, id) => ({ type: "automatic", id, event }));
  bridge.invoke.mockResolvedValueOnce(history).mockResolvedValueOnce(feed);

  expect(await historyClient.list("T-KQ1")).toEqual(history);
  expect(await client.activityFeed("T-KQ1", 0)).toEqual(feed);
});
