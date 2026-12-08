// @vitest-environment jsdom

import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { MentionTarget } from "@/features/tickets/Backlinks";
import type { FollowedMention } from "@/features/tickets/useTicketWorkspace";
import { ChatTicketPane } from "./ChatTicketPane";

type DetailsProps = {
  selected: string;
  embedded?: boolean;
  mention: FollowedMention | null;
  setSelected: (value: string | null, mention?: MentionTarget) => void;
  onMentionReady: (reference: string) => void;
  onClearMention: () => void;
};
let details: DetailsProps;
vi.mock("@/features/tickets/TicketDetails", () => ({
  TicketDetails: (props: DetailsProps) => {
    details = props;
    return null;
  },
}));

afterEach(cleanup);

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
