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
    if (command === "board_notes") return [];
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
  return <Whiteboards board={board} onBoard={setBoard} active />;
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

  await user.click(await screen.findByRole("button", { name: /Start chat/ }));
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
});
