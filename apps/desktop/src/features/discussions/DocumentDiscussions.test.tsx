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
import { discussions, type Discussion } from "@/lib/api/discussions";
import { forgetKept } from "./kept";
import { useDocumentDiscussions } from "./use-document-discussions";

// No change was asked for in these discussions.
vi.mock("@/lib/api/discussion-changes", () => ({
  changes: { list: () => Promise.resolve([]) },
}));
vi.mock("@/features/agents/client", () => ({
  agentsClient: { list: vi.fn(async () => []) },
}));
vi.mock("@/lib/api/agent-requests", () => ({
  agentRequests: { list: vi.fn(async () => []) },
}));
vi.mock("@/lib/api/discussions", () => ({
  discussions: {
    list: vi.fn(),
    thread: vi.fn(),
    start: vi.fn(),
    reply: vi.fn(),
    setResolved: vi.fn(),
    relocate: vi.fn(),
    seen: vi.fn(async () => {}),
    createTicket: vi.fn(),
    outcome: vi.fn(),
  },
}));

const entry = (body: string, id = body) => ({
  id,
  discussion_id: "d1",
  parent_id: null,
  body,
  editing_agent: null,
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T00:00:00.000Z",
});

const discussion = (patch: Partial<Discussion> = {}): Discussion => ({
  id: "d1",
  source: { kind: "document", id: "doc" },
  anchor: {
    quote: "retried",
    original_quote: "retried",
    prefix: "",
    suffix: "",
    position: 0,
    revision: "r",
  },
  file: null,
  anchor_state: { state: "attached", occurrence: 0 },
  resolved_at: null,
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T00:00:00.000Z",
  entry_count: 1,
  first_entry: entry("Is this safe?"),
  outcomes: [],
  ...patch,
});

const beforeWrite = vi.fn(async () => {});

const openTicket = vi.fn();

function Harness({
  readOnly = false,
  active = true,
  headings = [],
  listed = false,
}: {
  headings?: string[];
  /** Shows the list the Document keeps under its text. */
  listed?: boolean;
  readOnly?: boolean;
  active?: boolean;
}) {
  const [body, setBody] = useState<HTMLDivElement | null>(null);
  const { button, panel, index } = useDocumentDiscussions({
    documentId: "doc",
    title: "Payment retries",
    // As when the changed Document has been stored.
    reloadKey: headings.join(),
    body,
    readOnly,
    beforeWrite,
    active,
    onOpenTicket: openTicket,
  });
  return (
    <>
      {button}
      <div ref={setBody}>
        {headings.map((heading) => (
          <h2 key={heading}>{heading}</h2>
        ))}
        <p>It is retried automatically.</p>
      </div>
      {listed && index}
      {panel}
    </>
  );
}

const page = (...items: Discussion[]) => ({
  discussions: items,
  next_offset: null,
});

const open = async () => {
  fireEvent.click(await screen.findByRole("button", { name: /^Discussion/ }));
};

/** "Create ticket" is under the panel's "More actions". */
const createTicket = async () => {
  fireEvent.pointerDown(
    await screen.findByRole("button", { name: "More actions" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Create ticket" }),
  );
};

const selectText = (text: string) => {
  const node = screen.getByText(/It is retried/).firstChild!;
  const start = node.textContent!.indexOf(text);
  const range = document.createRange();
  range.setStart(node, start);
  range.setEnd(node, start + text.length);
  act(() => {
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    document.dispatchEvent(new Event("selectionchange"));
  });
};

beforeEach(() => {
  vi.mocked(discussions.list).mockResolvedValue(page());
  vi.mocked(discussions.start).mockResolvedValue(discussion());
  vi.mocked(discussions.thread).mockResolvedValue({
    discussion: discussion(),
    entries: [entry("Is this safe?")],
    next_offset: null,
  });
});

afterEach(() => {
  cleanup();
  forgetKept();
  window.getSelection()!.removeAllRanges();
  vi.clearAllMocks();
});

describe("Document discussions", () => {
  it("comments on the whole Document after saving it", async () => {
    render(<Harness />);
    await open();
    fireEvent.change(screen.getByRole("textbox", { name: "New comment" }), {
      target: { value: "Who owns this?" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Comment" }));
    await waitFor(() =>
      expect(discussions.start).toHaveBeenCalledWith(
        { kind: "document", id: "doc" },
        null,
        "Who owns this?",
        expect.any(String),
      ),
    );
    expect(beforeWrite).toHaveBeenCalled();
  });

  it("comments on the selected passage", async () => {
    render(<Harness />);
    await open();
    selectText("retried");
    expect(screen.getByText("“retried”")).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox", { name: "New comment" }), {
      target: { value: "Always?" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Comment" }));
    await waitFor(() =>
      expect(discussions.start).toHaveBeenCalledWith(
        { kind: "document", id: "doc" },
        { quote: "retried", prefix: "It is ", suffix: " automatically." },
        "Always?",
        expect.any(String),
      ),
    );
  });

  it("keeps the draft and says why when a comment is refused", async () => {
    vi.mocked(discussions.start).mockRejectedValueOnce(
      new Error("the selected text is not in the saved Document"),
    );
    render(<Harness />);
    await open();
    const box = screen.getByRole<HTMLTextAreaElement>("textbox", {
      name: "New comment",
    });
    fireEvent.change(box, { target: { value: "Hm" } });
    fireEvent.click(screen.getByRole("button", { name: "Comment" }));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(box.value).toBe("Hm");
  });

  it("shows a changed passage with its first words and moves it to a selection", async () => {
    vi.mocked(discussions.list).mockResolvedValue(
      page(discussion({ anchor_state: { state: "missing" } })),
    );
    vi.mocked(discussions.relocate).mockResolvedValue(discussion());
    render(<Harness />);
    await open();
    expect(await screen.findByText("Passage changed")).toBeTruthy();
    expect(screen.getByText("“retried”")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Move discussion" }));
    const attach = await screen.findByRole<HTMLButtonElement>("button", {
      name: "Attach here",
    });
    expect(attach.disabled).toBe(true);
    selectText("automatically");
    fireEvent.click(attach);
    await waitFor(() =>
      expect(discussions.relocate).toHaveBeenCalledWith(
        "d1",
        expect.objectContaining({ quote: "automatically" }),
        expect.any(String),
      ),
    );
  });

  it("files a quote under its heading only where there is more than one", async () => {
    // Each read answers with its own list, as the bridge does.
    vi.mocked(discussions.list).mockImplementation(async () =>
      page(discussion()),
    );
    const { rerender } = render(<Harness headings={["Retries"]} />);
    await open();
    expect(await screen.findByText("Payment retries")).toBeTruthy();

    rerender(<Harness headings={["Receipts", "Retries"]} />);
    expect(
      await screen.findByText("Retries", { selector: ".discussion-muted" }),
    ).toBeTruthy();
  });

  it("keeps the passage with unsent words when the Document is left", async () => {
    const first = render(<Harness />);
    await open();
    selectText("retried");
    fireEvent.change(screen.getByRole("textbox", { name: "New comment" }), {
      target: { value: "Always?" },
    });
    first.unmount();
    window.getSelection()!.removeAllRanges();
    render(<Harness />);
    // A click in the text with the panel closed is not a change of passage.
    act(() => {
      window.getSelection()!.collapse(screen.getByText(/It is retried/), 0);
      document.dispatchEvent(new Event("selectionchange"));
    });
    await open();
    fireEvent.click(screen.getByRole("button", { name: "Comment" }));
    await waitFor(() =>
      expect(discussions.start).toHaveBeenCalledWith(
        { kind: "document", id: "doc" },
        { quote: "retried", prefix: "It is ", suffix: " automatically." },
        "Always?",
        expect.any(String),
      ),
    );
  });

  it("keeps the passage with unsent words when a discussion's own is shown", async () => {
    const elsewhere = { ...discussion().anchor!, quote: "automatically" };
    vi.mocked(discussions.list).mockResolvedValue(
      page(discussion({ anchor: elsewhere })),
    );
    render(<Harness />);
    await open();
    selectText("retried");
    // jsdom reports the selection itself a moment later, as a browser does.
    await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
    fireEvent.change(screen.getByRole("textbox", { name: "New comment" }), {
      target: { value: "Always?" },
    });
    fireEvent.click(screen.getByRole("button", { name: "All discussions" }));
    fireEvent.click(screen.getByRole("button", { name: /1 message/ }));
    fireEvent.click(
      await screen.findByRole("button", { name: "Show passage" }),
    );
    expect(window.getSelection()!.toString()).toBe("automatically");
    act(() => {
      document.dispatchEvent(new Event("selectionchange"));
    });
    fireEvent.pointerDown(
      screen.getByRole("button", { name: "More actions" }),
      {
        button: 0,
        ctrlKey: false,
      },
    );
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "All discussions" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "New comment" }));
    fireEvent.click(screen.getByRole("button", { name: "Comment" }));
    await waitFor(() =>
      expect(vi.mocked(discussions.start).mock.calls[0]?.[1]?.quote).toBe(
        "retried",
      ),
    );
  });

  it("replies, resolves and lists resolved discussions on request", async () => {
    vi.mocked(discussions.list).mockImplementation(async (_id, resolved) =>
      page(
        discussion({
          resolved_at: resolved ? "2026-01-02T00:00:00.000Z" : null,
        }),
      ),
    );
    vi.mocked(discussions.thread).mockResolvedValue({
      discussion: discussion(),
      entries: [entry("Is this safe?"), entry("Yes")],
      next_offset: null,
    });
    vi.mocked(discussions.reply).mockResolvedValue(entry("Sure"));
    vi.mocked(discussions.setResolved).mockResolvedValue(discussion());
    render(<Harness listed />);
    await open();
    expect(await screen.findByText("Yes")).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox", { name: "Your reply" }), {
      target: { value: "Sure" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Comment" }));
    await waitFor(() =>
      expect(discussions.reply).toHaveBeenCalledWith(
        "d1",
        "Is this safe?",
        "Sure",
        expect.any(String),
      ),
    );
    fireEvent.click(screen.getByRole("button", { name: "Resolve discussion" }));
    await waitFor(() =>
      expect(discussions.setResolved).toHaveBeenCalledWith(
        "d1",
        true,
        expect.any(String),
      ),
    );
    expect(await screen.findByRole("button", { name: "Reopen" })).toBeTruthy();
    expect(
      screen
        .getByRole("button", { name: "Show resolved" })
        .getAttribute("aria-pressed"),
    ).toBe("true");
  });

  it("reads but does not write a Document in Trash", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion()));
    render(<Harness readOnly />);
    await open();
    expect(await screen.findByText("Is this safe?")).toBeTruthy();
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Resolve discussion" }),
    ).toBeNull();
  });
});

describe("one attention state with the discussion's Chat", () => {
  it("reads the answers only once the comments are on screen", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion()));
    render(<Harness />);
    await screen.findByRole("button", { name: "Discussion (1)" });
    expect(discussions.seen).not.toHaveBeenCalled();

    await open();

    await waitFor(() => expect(discussions.seen).toHaveBeenCalledWith(["d1"]));
  });

  it("reads nothing while the Document is out of view, and catches up on return", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion()));
    const { rerender } = render(<Harness active={false} />);
    await open();
    await screen.findByText("Is this safe?");
    expect(discussions.seen).not.toHaveBeenCalled();

    rerender(<Harness />);

    await waitFor(() => expect(discussions.seen).toHaveBeenCalledWith(["d1"]));
  });
});

const made = (id = "a1") => ({
  id,
  discussion_id: "d1",
  kind: "ticket" as const,
  revision: null,
  partial: false,
  target_id: "t1",
  quote: "retried",
  editing_agent: null,
  created_at: "2026-01-02T00:00:00.000Z",
  target: { reference: "T-1", title: "Guard retries", trashed: false },
});

describe("Creating a ticket from a discussion", () => {
  beforeEach(() => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion()));
  });

  const fill = async (title: string) => {
    render(<Harness />);
    await open();
    await createTicket();
    fireEvent.change(screen.getByRole("textbox", { name: "Ticket title" }), {
      target: { value: title },
    });
  };
  const submit = () =>
    fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  const actionIds = () =>
    vi.mocked(discussions.createTicket).mock.calls.map((call) => call[1]);

  it("starts the description from the comment and shows the linked ticket", async () => {
    vi.mocked(discussions.createTicket).mockImplementation(async () => {
      vi.mocked(discussions.list).mockResolvedValue(
        page(discussion({ outcomes: [made()] })),
      );
      return { reference: "T-1" };
    });
    await fill("Guard retries");
    submit();
    fireEvent.click(
      await screen.findByRole("button", { name: /T-1.*Guard retries/ }),
    );
    expect(openTicket).toHaveBeenCalledWith("T-1");
    expect(discussions.createTicket).toHaveBeenCalledWith(
      "d1",
      expect.any(String),
      expect.objectContaining({
        title: "Guard retries",
        body: "Is this safe?",
      }),
    );
    expect(screen.queryByRole("textbox", { name: "Ticket title" })).toBeNull();
  });

  it("looks for the ticket before reporting a lost reply", async () => {
    vi.mocked(discussions.createTicket).mockRejectedValueOnce(
      new Error("connection closed"),
    );
    vi.mocked(discussions.outcome).mockResolvedValue(made());
    await fill("Guard retries");
    submit();
    await waitFor(() =>
      expect(
        screen.queryByRole("textbox", { name: "Ticket title" }),
      ).toBeNull(),
    );
    expect(discussions.outcome).toHaveBeenCalledWith(actionIds()[0]);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(discussions.createTicket).toHaveBeenCalledTimes(1);
  });

  it("says why when nothing was saved and retries the same action", async () => {
    vi.mocked(discussions.createTicket).mockRejectedValueOnce(
      new Error("a ticket title must be one line"),
    );
    vi.mocked(discussions.outcome).mockResolvedValue(null);
    vi.mocked(discussions.createTicket).mockResolvedValue({ reference: "T-1" });
    await fill("Guard retries");
    submit();
    expect(await screen.findByRole("alert")).toBeTruthy();
    submit();
    await waitFor(() => expect(actionIds()).toHaveLength(2));
    expect(actionIds()[1]).toBe(actionIds()[0]);
  });

  it("does not offer another try while it cannot tell what was saved", async () => {
    vi.mocked(discussions.createTicket).mockRejectedValueOnce(
      new Error("connection closed"),
    );
    vi.mocked(discussions.outcome).mockRejectedValue(new Error("locked"));
    await fill("Guard retries");
    submit();
    expect(
      await screen.findByText(/may or may not have been created/),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Create ticket" })).toBeNull();
    vi.mocked(discussions.outcome).mockResolvedValue(null);
    fireEvent.click(screen.getByRole("button", { name: "Check again" }));
    expect(
      await screen.findByRole("button", { name: "Create ticket" }),
    ).toBeTruthy();
  });

  it("is not offered once the discussion is resolved", async () => {
    vi.mocked(discussions.list).mockResolvedValue(
      page(discussion({ resolved_at: "2026-09-03T09:30:00Z" })),
    );
    render(<Harness />);
    await open();
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: "More actions" }),
      { button: 0, ctrlKey: false },
    );
    await screen.findByRole("menuitem", { name: "All discussions" });
    expect(
      screen.queryByRole("menuitem", { name: "Create ticket" }),
    ).toBeNull();
  });

  it("starts from the latest reply without opening the thread first", async () => {
    vi.mocked(discussions.list).mockResolvedValue(
      page(discussion({ entry_count: 2 })),
    );
    vi.mocked(discussions.thread).mockResolvedValue({
      discussion: discussion(),
      entries: [entry("Is this safe?"), entry("Guard the retry.")],
      next_offset: null,
    });
    render(<Harness />);
    await open();
    await screen.findByText("Guard the retry.");
    await createTicket();
    const box = await screen.findByRole<HTMLTextAreaElement>("textbox", {
      name: "Ticket description",
    });
    expect(box.value).toBe("Guard the retry.");
  });
});
