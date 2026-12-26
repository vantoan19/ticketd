// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { agentsClient, type Agent } from "@/features/agents/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import {
  ChatFeatureContext,
  ChatSummaryListContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";
import { agentRequests, type AgentRequest } from "@/lib/api/agent-requests";
import { discussions, type Discussion } from "@/lib/api/discussions";
import { forgetKept } from "./kept";
import { returnToDiscussion } from "./return-to";
import { useDocumentDiscussions } from "./use-document-discussions";

vi.mock("@/lib/api/discussions", () => ({
  discussions: {
    seen: vi.fn(async () => {}),
    list: vi.fn(),
    thread: vi.fn(),
    start: vi.fn(),
    reply: vi.fn(),
    setResolved: vi.fn(),
    relocate: vi.fn(),
  },
}));
vi.mock("@/lib/api/agent-requests", () => ({
  agentRequests: {
    list: vi.fn(),
    preview: vi.fn(),
    send: vi.fn(),
    stop: vi.fn(),
    chatSource: vi.fn(),
  },
}));
vi.mock("@/lib/api/discussion-changes", () => ({
  changes: { list: () => Promise.resolve([]), record: vi.fn() },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: () => Promise.resolve("/work/checkout"),
}));
vi.mock("@/features/agents/client", () => ({
  agentsClient: { list: vi.fn() },
}));

const agent = (id: string, name: string, handle: string): Agent => ({
  id,
  name,
  handle,
  handle_ambiguous: false,
  avatar: "",
  description: "",
  instructions: "",
  preferences: "",
  runs_with: { harness: "codex", model: null },
  advisers: [],
});

const entry = (body: string, author: string | null = null) => ({
  id: body,
  discussion_id: "d1",
  parent_id: null,
  body,
  editing_agent: author,
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T00:00:00.000Z",
});

const discussion: Discussion = {
  id: "d1",
  source: { kind: "document", id: "doc" },
  anchor: null,
  file: null,
  anchor_state: { state: "whole" },
  resolved_at: null,
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T00:00:00.000Z",
  entry_count: 1,
  first_entry: entry("Is this safe?"),
  outcomes: [],
};

const request = (patch: Partial<AgentRequest> = {}): AgentRequest => ({
  id: "r1",
  discussion_id: "d1",
  agent_id: "a1",
  agent_name: "Payment Reviewer",
  chat_id: "chat-1",
  question_entry_id: "Is this safe?",
  answer_entry_id: null,
  message_id: "m1",
  resumable: false,
  paused: false,
  state: "working",
  ...patch,
});

const requestChat = vi.fn();
const beforeWrite = vi.fn(async () => {});

function Harness() {
  const [body, setBody] = useState<HTMLDivElement | null>(null);
  const { button, panel } = useDocumentDiscussions({
    documentId: "doc",
    title: "Payment retries",
    reloadKey: "1",
    body,
    readOnly: false,
    beforeWrite,
  });
  return (
    <>
      {button}
      <div ref={setBody}>
        <p>Retry automatically.</p>
      </div>
      {panel}
    </>
  );
}

function Wrapped() {
  return (
    <ChatFeatureContext.Provider
      value={{
        overview: NO_CHAT_OVERVIEW,
        revision: 0,
        openRequest: null,
        chatRequest: null,
        requestChat,
      }}
    >
      <Harness />
    </ChatFeatureContext.Provider>
  );
}

const page = (...items: Discussion[]) => ({
  discussions: items,
  next_offset: null,
});

// The recipient list measures itself.
Element.prototype.scrollIntoView = () => {};
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const openPanel = async () => {
  fireEvent.click(await screen.findByRole("button", { name: /^Discussion/ }));
};

const type = (name: string, value: string) =>
  fireEvent.change(screen.getByRole("textbox", { name }), {
    target: { value },
  });

const choose = async (name: string) => {
  fireEvent.click(await screen.findByRole("button", { name: /^Recipient/ }));
  fireEvent.click(
    await screen.findByRole("option", { name: new RegExp(name) }),
  );
  // The list hands the focus back a tick after it closes, which would close anything
  // opened before then.
  await waitFor(() =>
    expect(document.activeElement).toBeInstanceOf(HTMLTextAreaElement),
  );
};

/** The words stay a comment: nothing is asked. */
const keepAsComment = async () => {
  await choose("Comment only");
  fireEvent.click(screen.getByRole("button", { name: "Comment" }));
};

beforeEach(() => {
  forgetKept();
  vi.mocked(discussions.list).mockResolvedValue(page());
  vi.mocked(discussions.thread).mockResolvedValue({
    discussion,
    entries: [entry("Is this safe?")],
    next_offset: null,
  });
  vi.mocked(agentsClient.list).mockResolvedValue([
    agent("a1", "Payment Reviewer", "payment-reviewer"),
    agent("a2", "Release Helper", "release-helper"),
  ]);
  vi.mocked(agentRequests.list).mockResolvedValue([]);
  vi.mocked(agentRequests.send).mockResolvedValue(request());
  vi.mocked(agentRequests.stop).mockResolvedValue(
    request({ state: "stopped" }),
  );
  vi.mocked(agentRequests.preview).mockResolvedValue([
    {
      id: "agent:a1:defaults",
      version: "1",
      kind: "agent_defaults",
      body: "You are Payment Reviewer.",
    },
    {
      id: "discussion:new:passage",
      version: "1",
      kind: "task_context",
      body: "Document Spec.",
    },
  ]);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("asking a saved Agent from a discussion", () => {
  it("sends nothing until Send, even for a pasted handle", async () => {
    vi.mocked(discussions.start).mockResolvedValue(discussion);
    render(<Wrapped />);
    await openPanel();
    await screen.findByRole("button", { name: "Ask an Agent" });
    type("New comment", "@payment-reviewer run it");
    expect(agentRequests.send).not.toHaveBeenCalled();
    await keepAsComment();
    await waitFor(() => expect(discussions.start).toHaveBeenCalled());
    expect(agentRequests.send).not.toHaveBeenCalled();
  });

  it("asks the Agent whose complete handle begins the words", async () => {
    render(<Wrapped />);
    await openPanel();
    await screen.findByRole("button", { name: "Ask an Agent" });
    type("New comment", "@release-helper is this safe?");
    fireEvent.click(
      screen.getByRole("button", { name: "Send to Release Helper" }),
    );
    await waitFor(() =>
      expect(agentRequests.send).toHaveBeenCalledWith(
        expect.anything(),
        expect.objectContaining({
          agentId: "a2",
          question: "@release-helper is this safe?",
        }),
      ),
    );
    expect(discussions.start).not.toHaveBeenCalled();
  });

  it("keeps words typed while the ones before them are being sent", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion));
    let save: (saved: ReturnType<typeof entry>) => void = () => {};
    vi.mocked(discussions.reply).mockReturnValue(
      new Promise((resolve) => (save = resolve)),
    );
    render(<Wrapped />);
    await openPanel();
    await screen.findByRole("textbox", { name: "Your reply" });
    type("Your reply", "Noted");
    fireEvent.click(screen.getByRole("button", { name: "Comment" }));
    await waitFor(() => expect(discussions.reply).toHaveBeenCalled());

    type("Your reply", "And refunds?");
    await act(async () => save(entry("Noted")));

    expect(
      screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Your reply" })
        .value,
    ).toBe("And refunds?");
  });

  it("starts the next new comment with nobody chosen", async () => {
    render(<Wrapped />);
    await openPanel();
    await screen.findByRole("button", { name: "Ask an Agent" });
    await choose("Release Helper");
    type("New comment", "Is this safe?");
    fireEvent.click(
      screen.getByRole("button", { name: "Send to Release Helper" }),
    );
    await waitFor(() => expect(agentRequests.send).toHaveBeenCalled());

    type("New comment", "A note to myself");
    expect(await screen.findByRole("button", { name: "Comment" })).toBeTruthy();
  });

  it("keeps an unknown @word an ordinary comment", async () => {
    vi.mocked(discussions.start).mockResolvedValue(discussion);
    render(<Wrapped />);
    await openPanel();
    await screen.findByRole("button", { name: "Ask an Agent" });
    type("New comment", "@sam can you look?");
    fireEvent.click(screen.getByRole("button", { name: "Comment" }));
    await waitFor(() => expect(discussions.start).toHaveBeenCalled());
  });

  it.each([
    ["was deleted", () => Promise.resolve([])],
    ["cannot be loaded", () => Promise.reject(new Error("unreadable"))],
  ])(
    "keeps a follow-up and says why when its Agent %s",
    async (_case, list) => {
      vi.mocked(agentsClient.list).mockImplementation(list);
      vi.mocked(discussions.list).mockResolvedValue(page(discussion));
      vi.mocked(agentRequests.list).mockResolvedValue([
        request({ state: "answered" }),
      ]);
      vi.mocked(discussions.reply).mockResolvedValue(entry("Noted"));
      render(<Wrapped />);
      await openPanel();
      await screen.findByRole("textbox", { name: "Your reply" });
      type("Your reply", "And refunds?");
      await screen.findByText(/can’t be sent to an Agent/);
      const box = screen.getByRole("textbox", { name: "Your reply" });
      fireEvent.keyDown(box, { key: "Enter", metaKey: true });
      expect(discussions.reply).not.toHaveBeenCalled();
      expect((box as HTMLTextAreaElement).value).toBe("And refunds?");
      await keepAsComment();
      await waitFor(() => expect(discussions.reply).toHaveBeenCalled());
      expect(agentRequests.send).not.toHaveBeenCalled();
    },
  );

  it('opens the list at a typed "@", which is not part of the words', async () => {
    render(<Wrapped />);
    await openPanel();
    await screen.findByRole("button", { name: "Ask an Agent" });
    const box = screen.getByRole<HTMLTextAreaElement>("textbox", {
      name: "New comment",
    });
    fireEvent.input(box, {
      target: { value: "Can it charge twice? @" },
      data: "@",
      inputType: "insertText",
    });
    fireEvent.click(
      await screen.findByRole("option", { name: /Payment Reviewer/ }),
    );
    expect(box.value).toBe("Can it charge twice? ");
    expect(agentRequests.send).not.toHaveBeenCalled();
    fireEvent.click(
      screen.getByRole("button", { name: "Send to Payment Reviewer" }),
    );
    await waitFor(() =>
      expect(agentRequests.send).toHaveBeenCalledWith(
        {
          discussionId: null,
          documentId: "doc",
          selection: null,
        },
        {
          requestId: expect.any(String) as string,
          agentId: "a1",
          question: "Can it charge twice?",
          excluded: [],
        },
      ),
    );
  });

  it("shows instructions apart from quotes and leaves one out of this message", async () => {
    render(<Wrapped />);
    await openPanel();
    await choose("Payment Reviewer");
    type("New comment", "Check this");
    fireEvent.click(screen.getByRole("button", { name: "Context" }));
    const quoted = await screen.findByRole("region", {
      name: "Quoted from the Document",
    });
    screen.getByRole("checkbox", {
      name: "Include instructions from Payment Reviewer",
    });
    fireEvent.click(quoted.querySelector("input")!);
    fireEvent.click(
      screen.getByRole("button", { name: "Send to Payment Reviewer" }),
    );
    await waitFor(() =>
      expect(agentRequests.send).toHaveBeenCalledWith(
        expect.anything(),
        expect.objectContaining({ excluded: ["discussion:new:passage"] }),
      ),
    );
  });

  it("shows pickup, stops it, and opens the one Chat without sending again", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion));
    vi.mocked(agentRequests.list).mockResolvedValue([request()]);
    render(<Wrapped />);
    await openPanel();
    expect(await screen.findByText("Payment Reviewer is working")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Open Chat" }));
    fireEvent.click(screen.getByRole("button", { name: "Open Chat" }));
    expect(requestChat).toHaveBeenCalledTimes(2);
    expect(requestChat).toHaveBeenLastCalledWith({
      kind: "open",
      chatId: "chat-1",
      retention: "active",
    });
    expect(agentRequests.send).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(agentRequests.stop).toHaveBeenCalledWith("r1"));
  });

  it("says an answer was interrupted when it can be resumed", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion));
    vi.mocked(agentRequests.list).mockResolvedValue([
      request({ state: "unanswered", resumable: true }),
    ]);
    render(<Wrapped />);
    await openPanel();
    expect(
      await screen.findByText("Payment Reviewer · Interrupted"),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Resume" })).toBeTruthy();
  });

  it("says when a paused queue holds the question", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion));
    vi.mocked(agentRequests.list).mockResolvedValue([
      request({ state: "waiting", paused: true }),
    ]);
    render(<Wrapped />);
    await openPanel();
    expect(
      await screen.findByText("Payment Reviewer · Queue paused"),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Review in Chat" }));
    expect(requestChat).toHaveBeenCalledWith({
      kind: "open",
      chatId: "chat-1",
      retention: "active",
    });
  });

  it("says when the Agent waits on the person, and leads to its Chat", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion));
    vi.mocked(agentRequests.list).mockResolvedValue([request()]);
    const [chat] = await createMockChatClient({
      chats: [{ chat: chatState({ id: "chat-1", title: "Payment retries" }) }],
    }).listChats("active");
    const active = [
      {
        ...chat!,
        needs_you: true,
        status: { ...chat!.status, word: "Approval needed" },
      },
    ];
    render(
      <ChatSummaryListContext
        value={{
          summaries: { active, archived: [] },
          error: null,
          retry: () => {},
        }}
      >
        <Wrapped />
      </ChatSummaryListContext>,
    );
    await openPanel();
    expect(
      await screen.findByText("Payment Reviewer · Approval needed"),
    ).toBeTruthy();
    expect(screen.queryByText("Payment Reviewer is working")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Review in Chat" }));
    expect(requestChat).toHaveBeenLastCalledWith({
      kind: "open",
      chatId: "chat-1",
      retention: "active",
    });
  });

  it("follows up with the same Agent, or keeps the words as a comment", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion));
    vi.mocked(agentRequests.list).mockResolvedValue([
      request({ state: "answered" }),
    ]);
    vi.mocked(discussions.reply).mockResolvedValue(entry("Noted"));
    render(<Wrapped />);
    await openPanel();
    await screen.findByRole("button", { name: "Send to Payment Reviewer" });
    type("Your reply", "And refunds?");
    fireEvent.click(
      screen.getByRole("button", { name: "Send to Payment Reviewer" }),
    );
    await waitFor(() =>
      expect(agentRequests.send).toHaveBeenCalledWith(
        {
          discussionId: "d1",
          documentId: "doc",
          selection: null,
        },
        expect.objectContaining({ agentId: "a1", question: "And refunds?" }),
      ),
    );
    type("Your reply", "Noted");
    await keepAsComment();
    await waitFor(() => expect(discussions.reply).toHaveBeenCalled());
    expect(agentRequests.send).toHaveBeenCalledTimes(1);
  });

  it("returns from the Chat to the panel with the unsent words", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion));
    const first = render(<Wrapped />);
    await openPanel();
    await screen.findByRole("textbox", { name: "Your reply" });
    type("Your reply", "Half written");
    first.unmount();
    act(() => returnToDiscussion({ sourceId: "doc", discussionId: "d1" }));
    render(<Wrapped />);
    const box = await screen.findByRole("textbox", { name: "Your reply" });
    expect((box as HTMLTextAreaElement).value).toBe("Half written");
  });

  it("asks for a change to the Document or to a chosen folder only when picked", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion));
    vi.mocked(agentRequests.list).mockResolvedValue([
      request({ state: "answered" }),
    ]);
    render(<Wrapped />);
    await openPanel();
    await screen.findByRole("button", { name: "Send to Payment Reviewer" });
    const pick = async (now: string, next: string) => {
      fireEvent.pointerDown(screen.getByRole("button", { name: now }), {
        button: 0,
        ctrlKey: false,
      });
      fireEvent.click(await screen.findByRole("menuitemradio", { name: next }));
    };
    const send = (words: string) => {
      type("Your reply", words);
      fireEvent.click(
        screen.getByRole("button", { name: "Send to Payment Reviewer" }),
      );
    };

    await pick("Reply only", "Change this Document");
    send("Cap retries.");
    await waitFor(() =>
      expect(agentRequests.send).toHaveBeenLastCalledWith(
        expect.anything(),
        expect.objectContaining({
          change: { kind: "document", id: "doc" },
        }),
      ),
    );
    // The choice is for one message.
    await screen.findByRole("button", { name: "Reply only" });

    await pick("Reply only", "Change code in a folder…");
    await screen.findByRole("button", { name: "Change checkout" });
    send("Now in code.");
    await waitFor(() =>
      expect(agentRequests.send).toHaveBeenLastCalledWith(
        expect.anything(),
        expect.objectContaining({
          change: { kind: "folder", path: "/work/checkout" },
        }),
      ),
    );
  });

  it("keeps a skipped item and the change target with the draft until it is sent", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion));
    vi.mocked(agentRequests.list).mockResolvedValue([
      request({ state: "answered" }),
    ]);
    render(<Wrapped />);
    await openPanel();
    await screen.findByRole("button", { name: "Send to Payment Reviewer" });
    type("Your reply", "Cap retries.");
    fireEvent.pointerDown(screen.getByRole("button", { name: "Reply only" }), {
      button: 0,
      ctrlKey: false,
    });
    fireEvent.click(
      await screen.findByRole("menuitemradio", {
        name: "Change this Document",
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Context" }));
    const quoted = await screen.findByRole("region", {
      name: "Quoted from the Document",
    });
    fireEvent.click(quoted.querySelector("input")!);
    fireEvent.click(screen.getByRole("button", { name: "Close discussion" }));
    await openPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: "Send to Payment Reviewer" }),
    );
    await waitFor(() =>
      expect(agentRequests.send).toHaveBeenCalledWith(
        expect.anything(),
        expect.objectContaining({
          excluded: ["discussion:new:passage"],
          change: { kind: "document", id: "doc" },
        }),
      ),
    );
    // Both were for that one message.
    await screen.findByRole("button", { name: "Reply only" });
  });

  it("previews the change being asked for, which cannot be left out", async () => {
    vi.mocked(agentRequests.preview).mockResolvedValue([
      {
        id: "discussion:d1:change",
        version: "1",
        kind: "task_context",
        body: "The person asks for a change.",
      },
    ]);
    vi.mocked(discussions.list).mockResolvedValue(page(discussion));
    vi.mocked(agentRequests.list).mockResolvedValue([
      request({ state: "answered" }),
    ]);
    render(<Wrapped />);
    await openPanel();
    await screen.findByRole("button", { name: "Send to Payment Reviewer" });
    fireEvent.pointerDown(screen.getByRole("button", { name: "Reply only" }), {
      button: 0,
      ctrlKey: false,
    });
    fireEvent.click(
      await screen.findByRole("menuitemradio", {
        name: "Change this Document",
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Context" }));
    const asked = await screen.findByRole("region", { name: "Change request" });
    expect(asked.querySelector("input")).toBeNull();
    expect(agentRequests.preview).toHaveBeenLastCalledWith(
      expect.anything(),
      "a1",
      "",
      [],
      { kind: "document", id: "doc" },
    );
  });
});
