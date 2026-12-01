// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatProvider } from "./ChatProvider";
import { ChatClientContext, type ChatOverview } from "./client";
import { createMockChatClient } from "./mock-client";
import { ticketAgentFixtures } from "./ticket-agent-fixtures";
import { NO_CHAT_OVERVIEW, useChatFeature } from "./use-chats";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(cleanup);

test("late agent labels cannot cross a Workspace replacement", async () => {
  const listeners: Array<(overview: ChatOverview) => void> = [];
  const client = {
    ...createMockChatClient(),
    overview: async () => ({ ...NO_CHAT_OVERVIEW, ticket_agents: null }),
    subscribeOverview(listener: (overview: ChatOverview) => void) {
      listeners.push(listener);
      return () => {};
    },
  };
  const agents = ticketAgentFixtures().two;
  const previous: ChatOverview = {
    ...NO_CHAT_OVERVIEW,
    ticket_agents: [["earlier-ticket", agents]],
  };
  function WorkspaceSwitch() {
    const { overview, replaceWorkspace } = useChatFeature();
    return (
      <button
        type="button"
        onClick={() => {
          replaceWorkspace?.();
          listeners[0]?.(previous);
        }}
      >
        {overview.ticket_agents?.[0]?.[0] ?? "No agent labels"}
      </button>
    );
  }

  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <WorkspaceSwitch />
      </ChatProvider>
    </ChatClientContext>,
  );
  act(() => listeners[0]?.(previous));
  fireEvent.click(screen.getByRole("button", { name: "earlier-ticket" }));
  await screen.findByRole("button", { name: "No agent labels" });

  act(() => {
    listeners[1]?.({
      ...NO_CHAT_OVERVIEW,
      ticket_agents: [["new-ticket", agents]],
    });
    listeners[1]?.({ ...NO_CHAT_OVERVIEW, ticket_agents: null });
  });
  expect(screen.getByRole("button", { name: "new-ticket" })).toBeTruthy();
});
