// @vitest-environment jsdom
import { useState } from "react";
import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, it } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatTabStage } from "@/features/chats/ChatTabStage";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { MainObjectTabsProvider } from "@/features/tabs/MainObjectTabsProvider";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";
import { renderWithReads } from "@/test/render-with-reads";
import { SCRATCHPAD_BOARD_ID } from "./api";
import { Whiteboards } from "./Whiteboards";

window.ResizeObserver = class {
  constructor(private report: ResizeObserverCallback) {}
  observe(target: Element) {
    const contentRect = { width: 1180, height: 800 } as DOMRectReadOnly;
    this.report([{ target, contentRect } as ResizeObserverEntry], this);
  }
  unobserve() {}
  disconnect() {}
};
window.DOMMatrixReadOnly = class {
  m22 = 1;
} as unknown as typeof DOMMatrixReadOnly;
// The canvas draws only what is in sight, so it needs a size.
for (const [name, size] of [
  ["offsetWidth", 1180],
  ["offsetHeight", 800],
] as const)
  Object.defineProperty(HTMLElement.prototype, name, {
    configurable: true,
    get: () => size,
  });
Element.prototype.scrollIntoView = () => {};
Element.prototype.hasPointerCapture = () => false;

beforeEach(() => {
  mockIPC((command) => {
    if (command === "list_boards")
      return [
        {
          id: SCRATCHPAD_BOARD_ID,
          name: "Scratchpad",
          created_at: "2026-01-01T00:00:00Z",
        },
      ];
    if (command === "board_notes")
      return [
        {
          id: "n1",
          board_id: SCRATCHPAD_BOARD_ID,
          body: "Gift box\n\n[Board file](ticketd://attachment/workspace/board-file)",
          x: 84,
          y: 64,
          width: 240,
          color: null,
          created_at: "2026-01-01T00:00:00Z",
        },
      ];
    return null;
  });
});
afterEach(() => {
  cleanup();
  localStorage.clear();
  clearMocks();
});

function Page() {
  const [board, setBoard] = useState<string | null>(SCRATCHPAD_BOARD_ID);
  return (
    <Whiteboards
      board={board}
      onBoard={setBoard}
      active
      target={{ noteId: "n1", key: 1 }}
    />
  );
}

it("Start chat opens a New Chat beside the board, and Tabs hides and shows it", async () => {
  const user = userEvent.setup();
  renderWithReads(
    <TooltipProvider>
      <ChatClientContext value={createMockChatClient({})}>
        <ChatProvider>
          <MainObjectTabsProvider
            registry={createOwnerTabsRegistry()}
            extensions={{
              stageRenderers: {
                chat: ({ tab, active, store }) =>
                  tab.kind === "chat" && active ? (
                    <ChatTabStage
                      tab={tab}
                      store={store}
                      boardName="Scratchpad"
                    />
                  ) : null,
              },
            }}
          >
            <Page />
          </MainObjectTabsProvider>
        </ChatProvider>
      </ChatClientContext>
    </TooltipProvider>,
  );
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();

  const selected = () =>
    screen
      .getByText("Gift box")
      .closest("article")
      ?.getAttribute("aria-current");
  await waitFor(() => expect(selected()).toBe("true"));

  await user.click(screen.getByRole("button", { name: /Start chat/ }));
  const panel = screen.getByRole("complementary", { name: "Tabs" });
  const message = await within(panel).findByRole("textbox", {
    name: /message/i,
  });
  await user.type(message, "Ask me five questions");

  const toggle = screen.getByRole("button", { name: "Tabs" });
  await user.click(toggle);
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  await user.click(toggle);
  await waitFor(() =>
    expect(
      (screen.getByRole("textbox", { name: /message/i }) as HTMLTextAreaElement)
        .value,
    ).toBe("Ask me five questions"),
  );
  expect(selected()).toBe("true");
});

it("an attachment link and a picked file open in the board's one preview tab", async () => {
  const user = userEvent.setup();
  mockIPC((command) => {
    const file = {
      id: "board-file",
      display_name: "Board file",
      original_filename: "board.txt",
      locator: "board-file/bytes/board.txt",
      size_bytes: 18,
      kind: "local_snapshot",
      purge_state: "retained",
    };
    switch (command) {
      case "list_boards":
        return [
          {
            id: SCRATCHPAD_BOARD_ID,
            name: "Scratchpad",
            created_at: "2026-01-01T00:00:00Z",
          },
        ];
      case "board_notes":
        return [
          {
            id: "n1",
            board_id: SCRATCHPAD_BOARD_ID,
            body: "[Board file](ticketd://attachment/workspace/board-file)",
            x: 84,
            y: 64,
            width: 240,
            color: null,
            created_at: "2026-01-01T00:00:00Z",
          },
        ];
      case "attachment_workspace_id":
        return "workspace";
      case "resolve_attachment_uri":
        return file;
      case "attachment_availability":
        return [{ id: file.id, state: "downloaded", progress: null }];
      case "attachment_preview":
        return {
          attachment: file,
          status: "unsupported",
          media_type: null,
          message: null,
          can_open: true,
          text_excerpt: { text: "Board file contents", truncated: false },
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        };
      case "pick_file_preview":
        return {
          path: "C:/Downloads/chosen.txt",
          view: { kind: "text", text: "Explicitly chosen bytes" },
          recording_url: null,
        };
      default:
        return null;
    }
  });
  renderWithReads(
    <TooltipProvider>
      <ChatClientContext value={createMockChatClient({})}>
        <MainObjectTabsProvider registry={createOwnerTabsRegistry()}>
          <Page />
        </MainObjectTabsProvider>
      </ChatClientContext>
    </TooltipProvider>,
  );
  await user.click(await screen.findByRole("button", { name: "Board file" }));
  const tabs = screen.getByRole("complementary", { name: "Tabs" });
  expect(await within(tabs).findByText("Board file contents")).toBeTruthy();
  expect(screen.queryByRole("dialog", { name: "Board file" })).toBeNull();
  await user.click(within(tabs).getByRole("button", { name: "New tab" }));
  await user.click(await screen.findByRole("menuitem", { name: "File…" }));
  expect(await within(tabs).findByText("Explicitly chosen bytes")).toBeTruthy();
  expect(within(tabs).queryByRole("tab", { name: "Board file" })).toBeNull();
});
