// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import type { MentionTarget } from "@/features/tickets/Backlinks";
import type { FollowedMention } from "@/features/tickets/useTicketWorkspace";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ChatClientContext } from "./client";
import { ChatProvider } from "./ChatProvider";
import { ChatTicketPane } from "./ChatTicketPane";
import { ChatsView } from "./ChatsView";
import { chatState, createMockChatClient } from "./mock-client";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => []) }));
Element.prototype.scrollIntoView ??= () => {};
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

type DetailsProps = {
  selected: string;
  embedded?: boolean;
  docked?: boolean;
  mention: FollowedMention | null;
  setSelected: (value: string | null, mention?: MentionTarget) => void;
  onMentionReady: (reference: string) => void;
  onClearMention: () => void;
};
let details: DetailsProps;
vi.mock("@/features/tickets/TicketDetails", () => ({
  TicketDetails: (props: DetailsProps) => {
    details = props;
    return (
      <h2 id="detail-heading" tabIndex={-1}>
        {props.selected}
      </h2>
    );
  },
}));

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.unstubAllGlobals();
});

const target: MentionTarget = {
  reference: "T-KQ2",
  mentioned: "T-KQ1",
  noteId: null,
  passage: "see T-KQ1",
  start: 4,
  end: 9,
};

function pane(reference: string, onSelect = vi.fn()) {
  const element = (reference: string) => (
    <ChatTicketPane
      reference={reference}
      chatTitle="Discuss the ticket"
      projects={[]}
      plans={[]}
      onSelect={onSelect}
      onExpand={vi.fn()}
      onClose={vi.fn()}
    />
  );
  const view = render(element(reference));
  return { ...view, show: (next: string) => view.rerender(element(next)) };
}

test("a followed mention stays on its ticket until it is ready, then ends or is replaced by an ordinary selection", () => {
  const onSelect = vi.fn();
  const { show } = pane("T-KQ1", onSelect);
  expect(details.mention).toBeNull();

  // Following a mention in the beside pane opens its source ticket and keeps the target.
  act(() => details.setSelected("T-KQ2", target));
  expect(onSelect).toHaveBeenLastCalledWith("T-KQ2");
  show("T-KQ2");
  expect(details.mention).toMatchObject({ reference: "T-KQ2", ready: false });

  act(() => details.onMentionReady("T-KQ2"));
  expect(details.mention).toMatchObject({ reference: "T-KQ2", ready: true });

  act(() => details.onClearMention());
  expect(details.mention).toBeNull();

  // An ordinary selection of the same ticket ends a mention being followed.
  act(() => details.setSelected("T-KQ2", target));
  show("T-KQ2");
  act(() => details.setSelected("T-KQ2"));
  expect(details.mention).toBeNull();

  // So does a different ticket opening beside the Chat.
  act(() => details.setSelected("T-KQ3", { ...target, reference: "T-KQ3" }));
  show("T-KQ3");
  show("T-KQ4");
  show("T-KQ3");
  expect(details.mention).toBeNull();
});

test("Escape closes the ticket even when focus is in the Chat pane, unless hidden or in an input", () => {
  const onClose = vi.fn();
  const view = render(
    <div>
      <button type="button">Chat chip</button>
      <input aria-label="Chat composer" />
      <ChatTicketPane
        reference="T-KQ1"
        chatTitle="Discuss the ticket"
        projects={[]}
        plans={[]}
        onSelect={vi.fn()}
        onExpand={vi.fn()}
        onClose={onClose}
      />
    </div>,
  );
  // Typing in an input or composer does not close the ticket.
  const input = view.getByLabelText("Chat composer");
  input.focus();
  fireEvent.keyDown(input, { key: "Escape" });
  expect(onClose).not.toHaveBeenCalled();

  // Focus on a Chat control outside .chat-beside-ticket closes the ticket.
  const chip = view.getByRole("button", { name: "Chat chip" });
  chip.focus();
  fireEvent.keyDown(chip, { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);

  // When ChatsView is hidden behind another view, Escape does nothing.
  view.rerender(
    <div hidden>
      <button type="button">Chat chip</button>
      <ChatTicketPane
        reference="T-KQ1"
        chatTitle="Discuss the ticket"
        projects={[]}
        plans={[]}
        onSelect={vi.fn()}
        onExpand={vi.fn()}
        onClose={onClose}
      />
    </div>,
  );
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("embedded mode suppresses standalone window Escape listener and marks data-embedded", () => {
  const onClose = vi.fn();
  const { container, getByRole } = render(
    <div>
      <button type="button">Chat chip</button>
      <ChatTicketPane
        reference="T-KQ1"
        chatTitle="Discuss the ticket"
        projects={[]}
        plans={[]}
        embedded
        onSelect={vi.fn()}
        onExpand={vi.fn()}
        onClose={onClose}
      />
    </div>,
  );
  expect(
    container
      .querySelector(".chat-beside-ticket")
      ?.hasAttribute("data-embedded"),
  ).toBe(true);
  expect(details.embedded).toBe(true);
  const chip = getByRole("button", { name: "Chat chip" });
  chip.focus();
  fireEvent.keyDown(chip, { key: "Escape" });
  expect(onClose).not.toHaveBeenCalled();
});

test("ChatTicketPane renders on the right beside container and forwards docked state", () => {
  const view = render(
    <ChatTicketPane
      reference="T-KQ1"
      chatTitle="Discuss the ticket"
      docked
      projects={[]}
      plans={[]}
      onSelect={vi.fn()}
      onExpand={vi.fn()}
      onClose={vi.fn()}
    />,
  );
  expect(
    view.container.firstElementChild?.classList.contains("chat-beside-ticket"),
  ).toBe(true);
  expect(details.docked).toBe(true);

  view.rerender(
    <ChatTicketPane
      reference="T-KQ1"
      chatTitle="Discuss the ticket"
      docked={false}
      projects={[]}
      plans={[]}
      onSelect={vi.fn()}
      onExpand={vi.fn()}
      onClose={vi.fn()}
    />,
  );
  expect(details.docked).toBe(false);
});

test("the Chat header toggle opens one embedded Ticket and preserves the composer across layout changes", async () => {
  const workspaceObservers = new Set<ResizeObserverCallback>();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private report: ResizeObserverCallback) {}
      observe(target: Element) {
        if (target.matches(".plan-workspace, .chat-layout"))
          workspaceObservers.add(this.report);
      }
      unobserve() {}
      disconnect() {
        workspaceObservers.delete(this.report);
      }
    },
  );
  const resizeWorkspace = (width: number) =>
    act(() => {
      for (const report of workspaceObservers)
        report(
          [{ contentRect: { width } } as ResizeObserverEntry],
          {} as ResizeObserver,
        );
    });
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c-1",
          title: "Lease guard chat",
          links: [
            {
              kind: "ticket",
              id: "t14",
              reference: "T-14",
              title: "Guard lease",
              status: "In progress",
            },
          ],
        }),
      },
    ],
  });
  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );

  fireEvent.click(
    await screen.findByRole("button", { name: /^Lease guard chat/ }),
  );
  await screen.findByRole("heading", { name: "Lease guard chat" });

  fireEvent.click(screen.getByRole("button", { name: /^Details/ }));
  const detailsCol = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const context = within(detailsCol).getByRole("button", { name: "Context" });
  if (context.getAttribute("aria-expanded") !== "true") {
    fireEvent.click(context);
  }
  const toggle = await within(detailsCol).findByRole("button", {
    name: "Open T-14 Guard lease",
  });
  expect(toggle.hasAttribute("data-chat-ticket-link")).toBe(true);

  const composer = within(
    document.querySelector<HTMLElement>(".chat-beside-chat")!,
  ).getByRole("textbox", {
    name: /^Message/,
  });
  fireEvent.change(composer, { target: { value: "Keep this draft" } });
  act(() => toggle.focus());
  fireEvent.click(toggle);

  const ticket = await screen.findByRole("heading", { name: "T-14" });
  expect(
    ticket.closest(".chat-beside-ticket")?.hasAttribute("data-embedded"),
  ).toBe(true);
  expect(
    document.querySelector(".chat-beside")?.hasAttribute("data-beside"),
  ).toBe(false);
  expect(document.querySelectorAll(".chat-beside-ticket")).toHaveLength(1);
  expect(details.selected).toBe("T-14");
  expect(details.docked).toBe(true);
  expect(document.activeElement).toBe(ticket);

  resizeWorkspace(790);
  expect(screen.getAllByRole("heading", { name: "T-14" })).toHaveLength(1);
  expect(composer).toHaveProperty("value", "Keep this draft");
  resizeWorkspace(1320);

  fireEvent.click(screen.getByRole("button", { name: "Close T-14" }));
  await waitFor(() =>
    expect(document.querySelector(".chat-beside-ticket")).toBeNull(),
  );
  const restoredCol = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const restoredToggle = within(restoredCol).getByRole("button", {
    name: "Open T-14 Guard lease",
  });
  await waitFor(() => expect(document.activeElement).toBe(restoredToggle));
  expect(composer).toHaveProperty("value", "Keep this draft");

  resizeWorkspace(480);
  const compactTicket = await screen.findByRole("button", {
    name: "Open T-14 Guard lease",
  });
  expect(compactTicket.dataset.chatTicketToggle).toBe("T-14");
  act(() => compactTicket.focus());
  fireEvent.click(compactTicket);
  await screen.findByRole("heading", { name: "T-14" });
  fireEvent.click(screen.getByRole("button", { name: "Close T-14" }));
  await waitFor(() => expect(document.activeElement).toBe(compactTicket));
  expect(composer).toHaveProperty("value", "Keep this draft");

  resizeWorkspace(1320);
  await act(() => client.removeLink("c-1", { kind: "ticket", id: "t14" }));
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Open T-14 Guard lease" }),
    ).toBeNull(),
  );
  expect(composer).toHaveProperty("value", "Keep this draft");
});
