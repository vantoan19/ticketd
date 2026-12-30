// @vitest-environment jsdom
import { TestReads } from "@/lib/workspace-reads/testing";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { ChatClientContext } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { StatusLineRegion } from "@/components/ui/status-line";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import * as rowMotion from "@/components/ui/row-motion";
import { motionTestbed } from "@/test/motion-testbed";
import { applyTokens, instantTokens } from "@/test/motion-tokens";

// A Chat row moves as every list row does (DESIGN.md section 12): the shared
// row motion, read as the row renders so a held key and reduced motion reach it.

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/components/ui/row-motion", async (original) => {
  const real = await original<typeof import("@/components/ui/row-motion")>();
  return { ...real, glide: vi.fn(real.glide) };
});
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

motionTestbed();

async function showList() {
  const client = createMockChatClient({
    chats: [
      { chat: chatState({ id: "c1", title: "Limiter" }) },
      { chat: chatState({ id: "c2", title: "Retries" }) },
    ],
    records: [],
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <StatusLineRegion>
          <TestReads>
            <ChatsView />
          </TestReads>
        </StatusLineRegion>
      </ChatProvider>
    </ChatClientContext>,
  );
  const retries = await screen.findByRole("button", { name: /^Retries/ });
  return { client, retries };
}

test("every Chat row is marked for a page arrival", async () => {
  await showList();
  const rows = [...document.querySelectorAll(".chat-row-item")];
  expect(rows).toHaveLength(2);
  expect(rows.map((row) => row.getAttribute("data-arrive"))).toEqual([
    "row",
    "row",
  ]);
});

test("a row reads its glide as it renders, so a held key reaches it", async () => {
  const { retries } = await showList();
  const glide = vi.mocked(rowMotion.glide);
  const last = () => glide.mock.results.at(-1)?.value.transition.layout;
  expect(last().duration).toBeGreaterThan(0);
  // Keys held: the guard zeroes the springs. The next render must see it.
  const restore = applyTokens(instantTokens);
  glide.mockClear();
  fireEvent.click(retries);
  expect(glide).toHaveBeenCalled();
  expect(last().duration).toBe(0);
  restore();
});

test("the rows share one layout dependency and remeasure when a group heading changes", async () => {
  const glide = vi.mocked(rowMotion.glide);
  const orders = () => glide.mock.calls.map(([order]) => order);
  glide.mockClear();
  const { client } = await showList();
  const [before] = orders();
  expect(before).toBeTruthy();
  expect([...new Set(orders())]).toEqual([expect.any(String)]);

  glide.mockClear();
  // Pinning the first row keeps both rows in the same order but adds a heading.
  await act(async () => client.patch("c1", { pinned: true }));
  const list = screen.getByRole("list", { name: "Chats" });
  expect(
    [...list.children].map(
      (item) =>
        item.querySelector(".chat-list-group-label")?.textContent ??
        item.querySelector(".chat-row-title")?.firstChild?.textContent ??
        item.textContent,
    ),
  ).toEqual(["Pinned", "Limiter", "Settled", "Retries"]);
  const changed = orders().filter((order) => order !== before);
  expect(changed.length).toBeGreaterThanOrEqual(2);
  expect([...new Set(changed)]).toEqual([expect.any(String)]);
  expect(changed[0]).toBeTruthy();
});

test("the header count is one child, so a changed number crossfades", async () => {
  await showList();
  const count = document.querySelector('[data-slot="count"]');
  expect(count?.querySelector('[data-slot="crossfade"]')?.textContent).toBe(
    "2",
  );
  // Read aloud with its noun, outside what crossfades.
  expect(count?.parentElement?.textContent).toContain("2 chats");
});

test("a Chat that waits comes first, running Chats keep creation order, and settled ones go by last change", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "older", title: "Older", activity: "working" }),
        created_at: "2026-11-10T08:00:00Z",
        updated_at: "2026-11-10T10:00:00Z",
      },
      {
        chat: chatState({ id: "newer", title: "Newer", activity: "working" }),
        created_at: "2026-11-10T09:00:00Z",
        updated_at: "2026-11-10T09:30:00Z",
      },
      {
        chat: chatState({ id: "newest", title: "Newest" }),
        created_at: "2026-11-10T09:15:00Z",
        updated_at: "2026-11-10T09:20:00Z",
      },
    ],
  });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <StatusLineRegion>
          <TestReads>
            <ChatsView />
          </TestReads>
        </StatusLineRegion>
      </ChatProvider>
    </ChatClientContext>,
  );

  const placement = () =>
    [...screen.getByRole("list", { name: "Chats" }).children].map(
      (item) =>
        item.querySelector(".chat-list-group-label")?.textContent ??
        item.querySelector(".chat-row-title")?.firstChild?.textContent ??
        item.textContent,
    );
  const older = await screen.findByRole("button", { name: /^Older/ });
  expect(placement()).toEqual([
    "Working",
    "Newer",
    "Older",
    "Settled",
    "Newest",
  ]);

  await act(async () => {
    client.push("older", {
      id: "req-1",
      at: "2026-11-10T10:00:00Z",
      kind: "request",
      request: "approval",
      title: "Codex wants to run",
      subject: "npm test",
      options: [
        { id: "once", label: "Allow once", approval_scope: "allow_once" },
      ],
      free_text: false,
      state: "pending",
    });
    client.patch("older", { activity: "waiting" });
    client.patch("newest", { unseen: true });
  });
  expect(older.textContent).toContain("Approval needed");
  expect(placement()).toEqual([
    "Needs you",
    "Older",
    "Working",
    "Newer",
    "Settled",
    "Newest",
  ]);

  await act(async () => client.patch("newer", { activity: "idle" }));
  expect(placement()).toEqual([
    "Needs you",
    "Older",
    "Settled",
    "Newer",
    "Newest",
  ]);

  await act(async () => client.patch("newer", { activity: "working" }));
  expect(placement()).toEqual([
    "Needs you",
    "Older",
    "Working",
    "Newer",
    "Settled",
    "Newest",
  ]);
});
