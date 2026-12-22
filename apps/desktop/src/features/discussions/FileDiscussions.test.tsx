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
import { discussions, type Discussion } from "@/lib/api/discussions";
import { useFileDiscussions } from "./use-file-discussions";

vi.mock("@/lib/api/discussions", () => ({
  discussions: {
    listFile: vi.fn(),
    startFile: vi.fn(),
    relocateFile: vi.fn(),
    thread: vi.fn(),
    reply: vi.fn(),
    setResolved: vi.fn(),
  },
}));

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
    ...patch,
  };
}

const onViewRevision = vi.fn();

function Harness({ revisionId }: { revisionId?: string }) {
  const { button, panel, overlay } = useFileDiscussions({
    fileId: "f1",
    revisionId,
    shownLocator: "f1/bytes/screen.png",
    picture: true,
    onViewRevision,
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

async function openPanel(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole("button", { name: /^Comments/ }));
}

beforeEach(() => {
  vi.resetAllMocks();
  listed();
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

  test("a region is picked by dragging on the picture", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    await user.click(screen.getByRole("button", { name: "Pick a region" }));
    const picker = screen.getByRole("application");
    vi.spyOn(picker, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 0, 200, 100),
    );
    fireEvent.pointerDown(picker, { clientX: 20, clientY: 10 });
    fireEvent.pointerMove(picker, { clientX: 120, clientY: 60 });
    fireEvent.pointerUp(picker, { clientX: 120, clientY: 60 });
    await user.type(screen.getByLabelText("New comment"), "Here");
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

    expect(screen.getByText("File changed")).toBeTruthy();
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
});
