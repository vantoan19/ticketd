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
import { useTicketDiscussions } from "./use-ticket-discussions";

vi.mock("@/lib/api/discussions", () => ({
  discussions: {
    list: vi.fn(),
    thread: vi.fn(),
    start: vi.fn(),
    reply: vi.fn(),
    setResolved: vi.fn(),
    relocate: vi.fn(),
  },
}));

const onUpdate = { kind: "ticket_update", id: "t1/u1" } as const;

const discussion = (patch: Partial<Discussion> = {}): Discussion => ({
  id: "d1",
  source: onUpdate,
  anchor: {
    quote: "Shipped the queue.",
    original_quote: "Shipped the queue.",
    prefix: "",
    suffix: "",
    position: 0,
    revision: "r",
  },
  anchor_state: { state: "missing" },
  resolved_at: null,
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T00:00:00.000Z",
  entry_count: 1,
  first_entry: null,
  ...patch,
});

function Harness() {
  const [column, setColumn] = useState<HTMLDivElement | null>(null);
  const { button, panel, comment } = useTicketDiscussions({
    ticketId: "t1",
    reloadKey: "1",
    column,
    readOnly: false,
  });
  return (
    <>
      <div ref={setColumn}>
        <div className="description-document">
          <p>Charges retry automatically.</p>
        </div>
        <ul>
          <li data-update-id="u1">
            <div className="activity-note">
              <p>Shipped the queue.</p>
            </div>
          </li>
        </ul>
      </div>
      <button type="button" onClick={() => comment("u1")}>
        Comment on update
      </button>
      {button}
      {panel}
    </>
  );
}

const open = () =>
  fireEvent.click(screen.getByRole("button", { name: /^Comments/ }));

const select = (paragraph: RegExp, text: string) => {
  const node = screen.getByText(paragraph, {
    selector: ".description-document p, .activity-note p",
  }).firstChild!;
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

const write = (words: string) => {
  fireEvent.change(screen.getByRole("textbox", { name: "New comment" }), {
    target: { value: words },
  });
  fireEvent.click(screen.getByRole("button", { name: "Comment" }));
};

const started = (source: unknown, selection: unknown) =>
  waitFor(() =>
    expect(discussions.start).toHaveBeenCalledWith(
      source,
      selection,
      "Why?",
      expect.any(String),
    ),
  );

beforeEach(() => {
  vi.mocked(discussions.list).mockResolvedValue({
    discussions: [],
    next_offset: null,
  });
  vi.mocked(discussions.start).mockResolvedValue(discussion());
});

afterEach(() => {
  cleanup();
  window.getSelection()!.removeAllRanges();
  vi.clearAllMocks();
});

describe("Ticket discussions", () => {
  it("comments on the Ticket, or on a passage of its description", async () => {
    render(<Harness />);
    open();
    write("Why?");
    await started({ kind: "ticket", id: "t1" }, null);
    vi.mocked(discussions.start).mockClear();
    select(/Charges/, "retry");
    write("Why?");
    await started(
      { kind: "ticket", id: "t1" },
      expect.objectContaining({ quote: "retry", prefix: "Charges " }),
    );
  });

  it("comments on a passage of an update", async () => {
    render(<Harness />);
    open();
    select(/Shipped/, "queue");
    write("Why?");
    await started(onUpdate, expect.objectContaining({ quote: "queue" }));
  });

  it("opens on a whole update from its menu, and can go back to the Ticket", async () => {
    render(<Harness />);
    fireEvent.click(screen.getByRole("button", { name: "Comment on update" }));
    expect(screen.getByText("On an update")).toBeTruthy();
    write("Why?");
    await started(onUpdate, null);

    fireEvent.click(screen.getByRole("button", { name: "Comment on update" }));
    fireEvent.click(
      screen.getByRole("button", { name: "Comment on the Ticket instead" }),
    );
    vi.mocked(discussions.start).mockClear();
    write("Why?");
    await started({ kind: "ticket", id: "t1" }, null);
  });

  it("moves a changed thread only within its own source", async () => {
    vi.mocked(discussions.list).mockResolvedValue({
      discussions: [discussion()],
      next_offset: null,
    });
    vi.mocked(discussions.relocate).mockResolvedValue(discussion());
    render(<Harness />);
    open();
    expect(await screen.findByText("Source changed")).toBeTruthy();
    const move = screen.getByRole<HTMLButtonElement>("button", {
      name: "Move to selection",
    });
    select(/Charges/, "retry");
    expect(move.disabled).toBe(true);
    select(/Shipped/, "queue");
    fireEvent.click(move);
    await waitFor(() =>
      expect(discussions.relocate).toHaveBeenCalledWith(
        "d1",
        expect.objectContaining({ quote: "queue" }),
        expect.any(String),
      ),
    );
    expect(
      screen.getByRole("button", { name: "Move to whole update" }),
    ).toBeTruthy();
  });
});
