// @vitest-environment jsdom
import { beforeEach, expect, test, vi } from "vitest";
import { inboxClient } from "@/lib/api/inbox";
import { notificationClient } from "@/lib/api/notifications";
import { resetNotificationPermission } from "@/lib/notification-permission";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("@/lib/api/notifications", () => ({
  notificationClient: { permission: vi.fn(), ask: vi.fn() },
}));

beforeEach(() => {
  vi.clearAllMocks();
  resetNotificationPermission();
  bridge.invoke.mockResolvedValue(null);
  vi.mocked(notificationClient.permission).mockResolvedValue({
    state: "not_asked",
    reported: true,
    settings: true,
  });
  vi.mocked(notificationClient.ask).mockResolvedValue({
    state: "allowed",
    reported: true,
    settings: true,
  });
});

test("setting a reminder is the moment ticketd asks to notify", async () => {
  await inboxClient.snooze("T-1", "2026-12-01T09:00:00Z");
  await vi.waitFor(() =>
    expect(notificationClient.ask).toHaveBeenCalledTimes(1),
  );
});

test("clearing a reminder asks nothing", async () => {
  await inboxClient.snooze("T-1", null);
  await Promise.resolve();
  expect(notificationClient.permission).not.toHaveBeenCalled();
  expect(notificationClient.ask).not.toHaveBeenCalled();
});

test("attention validates entries, reviews with optional provenance/credit, and reminders", async () => {
  const payload = {
    entries: [
      {
        id: 11,
        reference: "T-KQ1",
        title: "Review PR",
        kind: "status",
        from_value: "In progress",
        to_value: "In review",
        timestamp: "2026-12-01T09:00:00Z",
        read: false,
        editing_agent: "codex",
      },
      {
        id: 10,
        reference: "T-KQ2",
        title: "Deleted note",
        kind: "activity",
        from_value: "act-1",
        to_value: "Old brief",
        timestamp: "2026-12-01T08:00:00Z",
        read: true,
        deleted: true,
        editing_agent: undefined,
      },
    ],
    reviews: [
      {
        reference: "T-KQ1",
        status: "In review",
        latest_status_change: {
          kind: "status",
          from_value: "In progress",
          to_value: "In review",
          timestamp: "2026-12-01T09:00:00Z",
          editing_agent: "codex",
          origin: {
            id: "orig-1",
            created_at: "2026-12-01T09:00:00Z",
            actor: "codex",
            device_label: "Laptop",
            checkout_label: "ticketd",
            channel: "desktop",
            source_label: null,
          },
          credited_to: {
            chat_id: "chat-1",
            sub_agent: "sa-1",
            title: "Reviewer",
          },
        },
      },
      {
        reference: "T-KQ3",
        status: "Done",
        latest_status_change: null,
      },
    ],
    reminders: [{ reference: "T-KQ4", due_at: "2026-12-01T10:00:00Z" }],
  };
  bridge.invoke.mockResolvedValueOnce(payload);

  const result = await inboxClient.attention();

  expect(bridge.invoke).toHaveBeenCalledTimes(1);
  expect(bridge.invoke).toHaveBeenCalledWith("inbox_attention");
  expect(result.entries[1]?.editing_agent).toBeNull();
  expect(result.reviews[0]?.latest_status_change?.credited_to).toEqual({
    chat_id: "chat-1",
    retention: "active",
    sub_agent: "sa-1",
    title: "Reviewer",
  });
  expect(result.reviews[0]?.latest_status_change?.origin?.channel).toBe(
    "desktop",
  );
  expect(result.reviews[1]?.latest_status_change).toBeNull();
  expect(result.reminders).toEqual([
    { reference: "T-KQ4", due_at: "2026-12-01T10:00:00Z" },
  ]);
});

test("attention rejects malformed payloads and never falls back to inbox", async () => {
  bridge.invoke.mockResolvedValueOnce({
    entries: [],
    reviews: [
      {
        reference: "T-KQ1",
        status: "Unknown status",
        latest_status_change: null,
      },
    ],
    reminders: [],
  });
  await expect(inboxClient.attention()).rejects.toThrow();
  expect(bridge.invoke).toHaveBeenCalledTimes(1);
  expect(bridge.invoke).toHaveBeenCalledWith("inbox_attention");

  bridge.invoke.mockClear();
  bridge.invoke.mockResolvedValueOnce({
    entries: [],
    reviews: [{ reference: "T-KQ1", status: "In review" }],
    reminders: [],
  });
  await expect(inboxClient.attention()).rejects.toThrow();

  bridge.invoke.mockClear();
  bridge.invoke.mockRejectedValueOnce(new Error("unsupported command"));
  await expect(inboxClient.attention()).rejects.toThrow("unsupported command");
  expect(bridge.invoke).toHaveBeenCalledTimes(1);
  expect(bridge.invoke).not.toHaveBeenCalledWith("inbox", expect.anything());
});
