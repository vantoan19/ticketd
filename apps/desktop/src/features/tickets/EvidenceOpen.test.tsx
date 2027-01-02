// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { MainObjectTabsPanel } from "@/features/tabs/MainObjectTabsPanel";
import { MainObjectTabsProvider } from "@/features/tabs/MainObjectTabsProvider";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";
import { OpenEvidence } from "./evidence-test-support";

afterEach(cleanup);

const opener = vi.hoisted(() => ({ openUrl: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: opener.openUrl,
  revealItemInDir: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => {
  const item = (id: string, kind: string, name: string, value: string) => ({
    id,
    kind,
    name,
    value,
    editing_agent: null,
    created_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
  });
  return {
    invoke: vi.fn(async (command: string) =>
      command === "ticket_evidence_page"
        ? {
            total: 3,
            items: [
              item("1", "pull_request", "PR", "https://example.com/pr/1"),
              item("2", "branch", "Branch", "feature/x"),
              item("3", "commit", "Receipt", "ab12cd3456ef7890"),
            ],
          }
        : undefined,
    ),
  };
});

test("a ticket commit opens its comparison beside the ticket", async () => {
  const registry = createOwnerTabsRegistry();
  const owner = { kind: "ticket", id: "T-KQ1" } as const;
  const stage = {
    files: [
      {
        path: "receipt.txt",
        paths: ["receipt.txt"],
        from: null,
        incomplete: false,
        diffs: [],
      },
    ],
    commands: [],
    incomplete: false,
  };
  const chat = createMockChatClient();
  render(
    <MainObjectTabsProvider registry={registry}>
      <ChatClientContext
        value={{ ...chat, ticketCommitChanges: async () => stage }}
      >
        <OpenEvidence reference={owner.id} />
        <MainObjectTabsPanel
          owner={owner}
          store={registry.forOwner(owner)}
          open
          width={550}
          canvasWidth={1180}
          expanded={false}
          onWidthChange={vi.fn()}
          onToggleExpand={vi.fn()}
          onOpenPanel={vi.fn()}
        />
      </ChatClientContext>
    </MainObjectTabsProvider>,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: /^Open commit ab12cd3/ }),
  );
  expect(
    await screen.findByRole("heading", { name: "receipt.txt" }),
  ).toBeTruthy();
});

test("a URL evidence item can be opened; other values cannot", async () => {
  render(<OpenEvidence reference="T-KQ1" />);
  fireEvent.click(await screen.findByRole("button", { name: "Open PR" }));
  expect(opener.openUrl).toHaveBeenCalledWith("https://example.com/pr/1");
  expect(screen.queryByRole("button", { name: "Open Branch" })).toBeNull();
});
