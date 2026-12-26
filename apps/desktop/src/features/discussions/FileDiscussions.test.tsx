// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { agentsClient, type Agent } from "@/features/agents/client";
import { adviceClient, type Advice } from "@/lib/api/advice";
import { agentRequests } from "@/lib/api/agent-requests";
import { discussions, type Discussion } from "@/lib/api/discussions";
import { TicketNavigation } from "@/features/tickets/navigation";
import { DiscussionCrumb } from "./DiscussionCrumb";
import { forgetKept } from "./kept";
import { useFileDiscussions } from "./use-file-discussions";

vi.mock("@/lib/api/discussions", () => ({
  discussions: {
    seen: vi.fn(async () => {}),
    listFile: vi.fn(),
    startFile: vi.fn(),
    relocateFile: vi.fn(),
    thread: vi.fn(),
    reply: vi.fn(),
    setResolved: vi.fn(),
  },
}));

vi.mock("@/lib/api/agent-requests", () => ({
  agentRequests: {
    list: vi.fn(),
    preview: vi.fn(),
    send: vi.fn(),
    stop: vi.fn(),
  },
}));
vi.mock("@/lib/api/advice", () => ({
  adviceClient: { asked: vi.fn(async () => []) },
}));
vi.mock("@/features/agents/client", () => ({
  agentsClient: { list: vi.fn() },
}));
vi.mock("@/features/attachments/AttachmentPreview", () => ({
  AttachmentPreview: ({ target }: { target: { id: string } }) => (
    <div role="dialog" aria-label={`File ${target.id}`} />
  ),
}));

const agent: Agent = {
  id: "a1",
  name: "Designer",
  handle: "designer",
  handle_ambiguous: false,
  avatar: "",
  description: "",
  instructions: "",
  preferences: "",
  runs_with: { harness: "codex", model: null },
  advisers: [],
};

const region = {
  kind: "image_region" as const,
  x: 1000,
  y: 2000,
  width: 500,
  height: 250,
};
const reviewed = {
  revision_id: "r1",
  payload_id: "p1",
  filename: "screen.png",
  locator: region,
};

function discussion(patch: Partial<Discussion> = {}): Discussion {
  return {
    id: "d1",
    source: { kind: "attachment", id: "f1" },
    anchor: null,
    file: { pinned: reviewed, original: reviewed, reviewed_available: true },
    anchor_state: { state: "attached", occurrence: 0 },
    resolved_at: null,
    created_at: "2026-12-22T10:00:00.000Z",
    updated_at: "2026-12-22T10:00:00.000Z",
    entry_count: 1,
    first_entry: {
      id: "e1",
      discussion_id: "d1",
      parent_id: null,
      body: "This button",
      editing_agent: null,
      created_at: "2026-12-22T10:00:00.000Z",
      updated_at: "2026-12-22T10:00:00.000Z",
    },
    outcomes: [],
    ...patch,
  };
}

/** Gives the picture under the picker a size, which jsdom does not. */
function onPicture(picker: HTMLElement) {
  vi.spyOn(picker.parentElement!, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 200, 100),
  );
  return picker;
}

const onViewRevision = vi.fn();
const onLeave = vi.fn();

function Harness({
  revisionId,
  shownLocator = "f1/bytes/screen.png",
}: {
  revisionId?: string;
  shownLocator?: string;
}) {
  const { button, panel, overlay } = useFileDiscussions({
    fileId: "f1",
    revisionId,
    shownLocator,
    picture: true,
    onViewRevision,
    onLeave,
  });
  return (
    <>
      {button}
      <div>{overlay}</div>
      {panel}
    </>
  );
}

function listed(...items: Discussion[]) {
  vi.mocked(discussions.listFile).mockResolvedValue({
    discussions: items,
    next_offset: null,
  });
}

// The recipient list measures itself.
Element.prototype.scrollIntoView = () => {};
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

async function openPanel(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole("button", { name: /^Discussion/ }));
}

beforeEach(() => {
  vi.resetAllMocks();
  forgetKept();
  listed();
  vi.mocked(agentsClient.list).mockResolvedValue([]);
  vi.mocked(agentRequests.list).mockResolvedValue([]);
  vi.mocked(adviceClient.asked).mockResolvedValue([]);
  vi.mocked(discussions.thread).mockImplementation(async () => ({
    discussion: discussion(),
    entries: [discussion().first_entry!],
    next_offset: null,
  }));
  vi.mocked(discussions.startFile).mockResolvedValue(discussion());
  vi.mocked(discussions.relocateFile).mockResolvedValue(discussion());
});

describe("File discussions", () => {
  afterEach(cleanup);
  test("a comment without a region is on the whole File as shown", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    await user.type(screen.getByLabelText("New comment"), "Which build?");
    await user.click(screen.getByRole("button", { name: "Comment" }));

    expect(discussions.startFile).toHaveBeenCalledWith(
      "f1",
      {
        revisionId: null,
        locator: { kind: "whole" },
        expectedLocator: "f1/bytes/screen.png",
      },
      "Which build?",
      expect.any(String),
    );
  });

  test("a region is picked with the keyboard and sent with the comment", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Pick a region" }));
    await user.keyboard("{ArrowRight}{Shift>}{ArrowDown}{/Shift}{Enter}");
    expect(screen.queryByRole("application")).toBeNull();
    await user.type(screen.getByLabelText("New comment"), "Here");
    await user.click(screen.getByRole("button", { name: "Comment" }));

    expect(vi.mocked(discussions.startFile).mock.calls[0]?.[1].locator).toEqual(
      { kind: "image_region", x: 4700, y: 4500, width: 1000, height: 1200 },
    );
  });

  test("a comment typed while picking is sent whole and ends the picking", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Pick a region" }));
    await user.type(screen.getByLabelText("New comment"), "All of it");
    expect(screen.getByRole("application")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Comment" }));

    await waitFor(() => expect(screen.queryByRole("application")).toBeNull());
    expect(vi.mocked(discussions.startFile).mock.calls[0]?.[2]).toBe(
      "All of it",
    );
  });

  test("a click marks a point, and a drag from outside the picture starts at its edge", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Pick a region" }));
    const picker = onPicture(screen.getByRole("application"));
    fireEvent.pointerDown(picker, { clientX: 50, clientY: 50 });
    fireEvent.pointerUp(picker, { clientX: 52, clientY: 51 });
    expect(screen.getByTestId("draft-region").dataset["point"]).toBe("");

    await user.click(
      screen.getByRole("button", { name: "Pick another region" }),
    );
    const again = onPicture(screen.getByRole("application"));
    fireEvent.pointerDown(again, { clientX: -10, clientY: -10 });
    fireEvent.pointerUp(again, { clientX: 100, clientY: 50 });
    await user.keyboard("Here");
    await user.click(screen.getByRole("button", { name: "Comment" }));
    expect(vi.mocked(discussions.startFile).mock.calls[0]?.[1].locator).toEqual(
      { kind: "image_region", x: 0, y: 0, width: 5000, height: 5000 },
    );
  });

  test("a drag that picks is not also taken to move the page under it", async () => {
    const user = userEvent.setup();
    const pan = vi.fn();
    render(
      <div onPointerDown={pan}>
        <Harness />
      </div>,
    );
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Pick a region" }));
    pan.mockClear();
    fireEvent.pointerDown(onPicture(screen.getByRole("application")));
    expect(pan).not.toHaveBeenCalled();
  });

  test("a pick that was given up leaves no region for the next one", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    const button = screen.getByRole("button", { name: "Pick a region" });
    await user.click(button);
    await user.keyboard("{ArrowRight}");
    expect(screen.getByTestId("draft-region")).toBeTruthy();
    await user.click(button);
    expect(screen.queryByTestId("draft-region")).toBeNull();
    await user.click(button);
    expect(screen.queryByTestId("draft-region")).toBeNull();
  });

  test("a region is picked by dragging on the picture", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Pick a region" }));
    const picker = screen.getByRole("application");
    onPicture(picker);
    // Nothing is on the picture that the person did not draw.
    expect(screen.queryByTestId("draft-region")).toBeNull();
    fireEvent.pointerDown(picker, { clientX: 20, clientY: 10 });
    fireEvent.pointerMove(picker, { clientX: 120, clientY: 60 });
    fireEvent.pointerUp(picker, { clientX: 120, clientY: 60 });
    // The words come next, so they go straight to the comment.
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByLabelText("New comment")),
    );
    await user.keyboard("Here");
    await user.click(screen.getByRole("button", { name: "Comment" }));

    expect(vi.mocked(discussions.startFile).mock.calls[0]?.[1].locator).toEqual(
      { kind: "image_region", x: 1000, y: 1000, width: 5000, height: 5000 },
    );
  });

  test("a pin opens its thread and is drawn where it was placed", async () => {
    const user = userEvent.setup();
    listed(discussion());
    render(<Harness />);
    const pin = await screen.findByRole("button", { name: "Pin 1" });
    expect(pin.parentElement?.parentElement?.style.left).toBe("10%");
    expect(pin.parentElement?.parentElement?.style.top).toBe("20%");
    await user.click(pin);
    expect(screen.getByText("This button")).toBeTruthy();
  });

  test("replaced bytes show no pin until the person moves it", async () => {
    const user = userEvent.setup();
    listed(discussion({ anchor_state: { state: "changed" } }));
    render(<Harness />);
    await openPanel(user);

    expect(screen.getByText("File replaced")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Pin 1" })).toBeNull();
    expect(
      screen.getByRole("button", { name: "Move to picked region" }),
    ).toHaveProperty("disabled", true);
    await user.click(
      screen.getByRole("button", { name: "View reviewed version" }),
    );
    expect(onViewRevision).toHaveBeenCalledWith("r1");
    await user.click(
      screen.getByRole("button", { name: "Move to whole File" }),
    );
    expect(discussions.relocateFile).toHaveBeenCalledWith(
      "d1",
      {
        revisionId: null,
        locator: { kind: "whole" },
        expectedLocator: "f1/bytes/screen.png",
      },
      expect.any(String),
    );
  });

  test("the reviewed version shows its pin and offers no move", async () => {
    const user = userEvent.setup();
    listed(discussion({ anchor_state: { state: "changed" } }));
    render(<Harness revisionId="r1" />);
    await openPanel(user);

    expect(await screen.findByRole("button", { name: "Pin 1" })).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "Move to whole File" }),
    ).toBeNull();
  });

  test("deleted bytes keep the thread and the name first pinned", async () => {
    const user = userEvent.setup();
    listed(
      discussion({
        anchor_state: { state: "unavailable" },
        file: {
          pinned: reviewed,
          original: { ...reviewed, filename: "old.png" },
          reviewed_available: false,
        },
      }),
    );
    render(<Harness />);
    await openPanel(user);

    await waitFor(() =>
      expect(screen.getByText("File unavailable")).toBeTruthy(),
    );
    expect(screen.getByText("First pinned on old.png")).toBeTruthy();
    expect(screen.getByText("This button")).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "View reviewed version" }),
    ).toBeNull();
  });

  test("an Agent is asked about the picked region of the bytes on screen", async () => {
    const user = userEvent.setup();
    vi.mocked(agentsClient.list).mockResolvedValue([agent]);
    render(<Harness />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Pick a region" }));
    await user.keyboard("{Enter}{Enter}");
    await user.click(await screen.findByRole("button", { name: /^Recipient/ }));
    await user.click(await screen.findByRole("option", { name: /Designer/ }));
    await user.type(screen.getByLabelText("New comment"), "Why?");
    await user.click(screen.getByRole("button", { name: "Send to Designer" }));

    expect(agentRequests.send).toHaveBeenCalledWith(
      {
        discussionId: null,
        documentId: null,
        selection: null,
        file: {
          attachmentId: "f1",
          revisionId: null,
          locator: expect.objectContaining({ kind: "image_region" }),
          expectedLocator: "f1/bytes/screen.png",
        },
      },
      expect.objectContaining({ agentId: "a1", question: "Why?" }),
    );
    expect(discussions.startFile).not.toHaveBeenCalled();
  });

  test("a File's Chat leads back to the File at its pin", async () => {
    const user = userEvent.setup();
    listed(discussion());
    const chat = render(
      <DiscussionCrumb
        source={{
          discussion_id: "d1",
          source: { kind: "attachment", id: "f1" },
          ticket_reference: null,
        }}
        openTicket={null}
      />,
    );
    await user.click(screen.getByRole("button", { name: "Back to the File" }));
    expect(screen.getByRole("dialog", { name: "File f1" })).toBeTruthy();
    chat.unmount();
    render(<Harness />);

    expect(await screen.findByText("This button")).toBeTruthy();
    expect(agentRequests.send).not.toHaveBeenCalled();
  });

  test.each([
    ["its Chat", "Open Chat"],
    ["an adviser's Chat", "Advice from Payments"],
  ])("opening %s leaves the viewer first", async (_case, name) => {
    const user = userEvent.setup();
    listed(discussion());
    vi.mocked(agentRequests.list).mockResolvedValue([
      {
        id: "r1",
        discussion_id: "d1",
        agent_id: "a1",
        agent_name: "Designer",
        chat_id: "chat-1",
        question_entry_id: "e1",
        answer_entry_id: "e2",
        message_id: "m1",
        state: "answered",
        resumable: false,
        paused: false,
      },
    ]);
    vi.mocked(adviceClient.asked).mockResolvedValue([
      {
        id: "v1",
        discussion_request_id: "r1",
        chat_id: "chat-2",
        adviser_name: "Payments",
        state: "answered",
        stop_unconfirmed: false,
      } as Advice,
    ]);
    render(<Harness />);
    await openPanel(user);
    await user.click(await screen.findByRole("button", { name }));
    expect(onLeave).toHaveBeenCalled();
  });

  test("a ticket made from a comment opens and leaves the viewer", async () => {
    const user = userEvent.setup();
    const openTicket = vi.fn();
    listed(
      discussion({
        outcomes: [
          {
            id: "o1",
            discussion_id: "d1",
            kind: "ticket",
            revision: null,
            partial: false,
            target_id: "t1",
            quote: null,
            editing_agent: null,
            created_at: "2026-12-22T10:00:00.000Z",
            target: { reference: "T-1", title: "Enlarge it", trashed: false },
          },
        ],
      }),
    );
    render(
      <TicketNavigation.Provider value={openTicket}>
        <Harness />
      </TicketNavigation.Provider>,
    );
    await openPanel(user);
    await user.click(await screen.findByRole("button", { name: /T-1/ }));
    expect(onLeave).toHaveBeenCalled();
    expect(openTicket).toHaveBeenCalledWith("T-1");
  });

  const draftRegion = async (user: ReturnType<typeof userEvent.setup>) => {
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Pick a region" }));
    await user.keyboard("{Enter}{Enter}");
    await user.type(screen.getByLabelText("New comment"), "Here");
  };

  test("an unsent comment keeps its region when the viewer closes", async () => {
    const user = userEvent.setup();
    const first = render(<Harness />);
    await draftRegion(user);
    first.unmount();
    render(<Harness />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Comment" }));

    expect(
      vi.mocked(discussions.startFile).mock.calls[0]?.[1].locator,
    ).toMatchObject({ kind: "image_region" });
  });

  test("a region picked on a replaced File is not posted to the new one", async () => {
    const user = userEvent.setup();
    const first = render(<Harness />);
    await draftRegion(user);
    first.unmount();
    render(<Harness shownLocator="f1/bytes/newer.png" />);
    await openPanel(user);

    expect(screen.getByRole("alert").textContent).toContain(
      "picked on another version",
    );
    const send = screen.getByRole("button", { name: "Comment" });
    expect(send).toHaveProperty("disabled", true);
    await user.type(screen.getByLabelText("New comment"), "{Meta>}{Enter}");
    expect(discussions.startFile).not.toHaveBeenCalled();

    await user.click(
      screen.getByRole("button", { name: "Comment on the whole File instead" }),
    );
    await user.click(send);
    expect(vi.mocked(discussions.startFile).mock.calls[0]?.[1].locator).toEqual(
      { kind: "whole" },
    );
  });
});
