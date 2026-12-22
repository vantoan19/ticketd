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
  anchor_state: { state: "attached", occurrence: 0 },
  resolved_at: null,
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T00:00:00.000Z",
  entry_count: 1,
  first_entry: entry("Is this safe?"),
  ...patch,
});

const beforeWrite = vi.fn(async () => {});

function Harness({ readOnly = false }: { readOnly?: boolean }) {
  const [body, setBody] = useState<HTMLDivElement | null>(null);
  const { button, panel } = useDocumentDiscussions({
    documentId: "doc",
    reloadKey: "1",
    body,
    readOnly,
    beforeWrite,
  });
  return (
    <>
      {button}
      <div ref={setBody}>
        <p>It is retried automatically.</p>
      </div>
      {panel}
    </>
  );
}

const page = (...items: Discussion[]) => ({
  discussions: items,
  next_offset: null,
});

const open = async () => {
  fireEvent.click(await screen.findByRole("button", { name: /^Comments/ }));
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
        "doc",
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
    expect(screen.getByText("retried", { selector: "q" })).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox", { name: "New comment" }), {
      target: { value: "Always?" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Comment" }));
    await waitFor(() =>
      expect(discussions.start).toHaveBeenCalledWith(
        "doc",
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

  it("shows a changed source with the first words and moves it to a selection", async () => {
    vi.mocked(discussions.list).mockResolvedValue(
      page(discussion({ anchor_state: { state: "missing" } })),
    );
    vi.mocked(discussions.relocate).mockResolvedValue(discussion());
    render(<Harness />);
    await open();
    expect(await screen.findByText("Source changed")).toBeTruthy();
    expect(
      screen.getByText("retried", { selector: "blockquote" }),
    ).toBeTruthy();
    const move = screen.getByRole<HTMLButtonElement>("button", {
      name: "Move to selection",
    });
    expect(move.disabled).toBe(true);
    selectText("automatically");
    fireEvent.click(move);
    await waitFor(() =>
      expect(discussions.relocate).toHaveBeenCalledWith(
        "d1",
        expect.objectContaining({ quote: "automatically" }),
        expect.any(String),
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
    render(<Harness />);
    await open();
    fireEvent.click(await screen.findByRole("button", { name: "Reply" }));
    expect(await screen.findByText("Yes")).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox", { name: "Your reply" }), {
      target: { value: "Sure" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send reply" }));
    await waitFor(() =>
      expect(discussions.reply).toHaveBeenCalledWith(
        "d1",
        "Is this safe?",
        "Sure",
        expect.any(String),
      ),
    );
    fireEvent.click(screen.getByRole("button", { name: "Resolve" }));
    await waitFor(() =>
      expect(discussions.setResolved).toHaveBeenCalledWith(
        "d1",
        true,
        expect.any(String),
      ),
    );
    fireEvent.click(screen.getByRole("button", { name: "Show resolved" }));
    expect(await screen.findByRole("button", { name: "Reopen" })).toBeTruthy();
  });

  it("reads but does not write a Document in Trash", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion()));
    render(<Harness readOnly />);
    await open();
    expect(await screen.findByText("Is this safe?")).toBeTruthy();
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.queryByRole("button", { name: "Resolve" })).toBeNull();
  });
});

describe("one attention state with the discussion's Chat", () => {
  it("reads the answers only once the comments are on screen", async () => {
    vi.mocked(discussions.list).mockResolvedValue(page(discussion()));
    render(<Harness />);
    await screen.findByRole("button", { name: "Comments (1)" });
    expect(discussions.seen).not.toHaveBeenCalled();

    await open();

    await waitFor(() => expect(discussions.seen).toHaveBeenCalledWith(["d1"]));
  });
});
