import { useLayoutEffect, useState } from "react";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { StatusLineRegion } from "@/components/ui/status-line";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { ChatClientContext } from "@/features/chats/client";
import { fixtureChatClient } from "@/features/chats/fixtures";
import "@/features/plans/plan.css";
import { ticketFor } from "@/features/tickets/open-ticket/parts/ticket-fixture";
import { installWidthQueries } from "@/lib/width-queries";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";

const tickets = [
  ticketFor("T-12", {
    title: "Rate-limit failed login attempts",
    status: "In progress",
  }),
  ticketFor("T-13", { title: "Page on-call", status: "In progress" }),
  ticketFor("T-14", {
    title: "Show the remaining wait time on the login form",
  }),
];

function ChatNavigation({ narrow }: { narrow: boolean }) {
  const [client] = useState(fixtureChatClient);
  useLayoutEffect(() => {
    mockWindows("main");
    mockIPC(
      (command, args) => {
        if (
          command === "show_ticket" &&
          args &&
          "reference" in (args as object)
        ) {
          const { reference } = args as { reference: string };
          return tickets.find((ticket) => ticket.reference === reference);
        }
        return bridgeDefault(command);
      },
      { shouldMockEvents: true },
    );
    const bridge = window as Window & {
      __TAURI_INTERNALS__?: { invoke?: unknown };
    };
    const mockInvoke = bridge.__TAURI_INTERNALS__?.invoke;
    const stopWidths = installWidthQueries(document.body);
    return () => {
      stopWidths();
      // The composer's passive cleanup still needs the bridge to unlisten.
      setTimeout(() => {
        if (bridge.__TAURI_INTERNALS__?.invoke === mockInvoke) clearMocks();
      }, 0);
    };
  }, []);
  return (
    <div
      className={
        narrow ? "mx-auto flex h-dvh max-w-md flex-col" : "flex h-dvh flex-col"
      }
    >
      <TestReads>
        <StatusLineRegion>
          <ChatClientContext value={client}>
            <ChatProvider>
              <ChatsView />
            </ChatProvider>
          </ChatClientContext>
        </StatusLineRegion>
      </TestReads>
    </div>
  );
}

const meta = {
  title: "Layout Patterns/Chat Navigation",
  component: ChatNavigation,
  tags: ["autodocs"],
  args: { narrow: false },
  parameters: {
    layout: "fullscreen",
    docs: {
      description: {
        component:
          "**Required** — Keep the list mounted across width changes, and return to the selected Chat with its draft and scroll intact. Use Tab to enter the list, Up and Down to move through rows, and Right Arrow to reach a row's actions.\n\n" +
          "**Default** — The 272 px list shows counted groups. Waiting, working and unread Chats show two lines. Read settled Chats show one, with the result and linked ticket available on hover and focus. The Filter Chats icon reveals the existing choices and clears them when closed.\n\n" +
          "**Flexible** — Collapse to a rail, or use Back to Chats in stacked view. Open a linked ticket from the Chat header and find other linked records in Details.",
      },
    },
  },
} satisfies Meta<typeof ChatNavigation>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Navigation: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-filter-chats",
    "intent-find-a-chat",
    "intent-chat-navigation",
  ],
};

export const Narrow: Story = {
  args: { narrow: true },
};
