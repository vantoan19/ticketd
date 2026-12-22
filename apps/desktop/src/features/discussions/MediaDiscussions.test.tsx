// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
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

const range = { kind: "time" as const, start_ms: 83_000, end_ms: 95_000 };
const reviewed = {
  revision_id: "r1",
  payload_id: "p1",
  filename: "call.mp3",
  locator: range,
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
      body: "This part",
      editing_agent: null,
      created_at: "2026-12-22T10:00:00.000Z",
      updated_at: "2026-12-22T10:00:00.000Z",
    },
    ...patch,
  };
}

let duration = 200;

function Harness({ revisionId }: { revisionId?: string }) {
  const { button, panel, mediaRef } = useFileDiscussions({
    fileId: "f1",
    revisionId,
    shownLocator: "f1/bytes/call.mp3",
    picture: false,
    media: true,
  });
  return (
    <>
      {button}
      <audio
        aria-label="player"
        controls
        tabIndex={0}
        ref={(node) => {
          if (node) {
            Object.defineProperty(node, "duration", {
              value: duration,
              configurable: true,
            });
            Object.defineProperty(node, "readyState", {
              value: 1,
              configurable: true,
            });
            node.pause = () => undefined;
          }
          mediaRef(node);
        }}
      />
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

const player = () => screen.getByLabelText<HTMLAudioElement>("player");

async function openPanel(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole("button", { name: /^Comments/ }));
}

beforeEach(() => {
  duration = 200;
  vi.resetAllMocks();
  listed();
  vi.mocked(discussions.startFile).mockResolvedValue(discussion());
  vi.mocked(discussions.relocateFile).mockResolvedValue(discussion());
});

describe("Audio and video discussions", () => {
  afterEach(cleanup);

  test("comments on the range picked from the player", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    player().currentTime = 83;
    await user.click(screen.getByRole("button", { name: "Use current time" }));
    player().currentTime = 95;
    await user.click(screen.getByRole("button", { name: "End range here" }));
    await user.type(screen.getByLabelText("New comment"), "Why here?");
    await user.click(screen.getByRole("button", { name: "Comment" }));

    expect(discussions.startFile).toHaveBeenCalledWith(
      "f1",
      {
        revisionId: null,
        locator: range,
        expectedLocator: "f1/bytes/call.mp3",
      },
      "Why here?",
      expect.any(String),
    );
  });

  test("a pinned time returns the player to it from the keyboard", async () => {
    listed(discussion());
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    const time = await screen.findByRole("button", { name: "Play 1:23–1:35" });
    time.focus();
    await user.keyboard("{Enter}");

    await waitFor(() => expect(player().currentTime).toBe(83));
    expect(document.activeElement).toBe(player());
  });

  test("a time past the end of the file is reported and not clamped", async () => {
    duration = 40;
    listed(discussion());
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    await user.click(
      await screen.findByRole("button", { name: "Play 1:23–1:35" }),
    );

    expect(await screen.findByText("Past the end of this File")).toBeDefined();
    expect(player().currentTime).toBe(0);
  });

  test("replaced media keeps the time and offers no jump into the new bytes", async () => {
    listed(discussion({ anchor_state: { state: "changed" } }));
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);

    expect(await screen.findByText("File changed")).toBeDefined();
    expect(screen.getByText("1:23–1:35")).toBeDefined();
    expect(screen.queryByRole("button", { name: /^Play / })).toBeNull();
    player().currentTime = 10;
    await user.click(screen.getByRole("button", { name: "Use current time" }));
    await user.click(
      screen.getByRole("button", { name: "Move to picked time" }),
    );
    expect(discussions.relocateFile).toHaveBeenCalledWith(
      "d1",
      expect.objectContaining({
        locator: { kind: "time", start_ms: 10_000, end_ms: null },
      }),
      expect.any(String),
    );
  });

  test("the reviewed version of replaced media can be played at the time", async () => {
    listed(discussion({ anchor_state: { state: "changed" } }));
    const user = userEvent.setup();
    render(<Harness revisionId="r1" />);
    await openPanel(user);
    await user.click(
      await screen.findByRole("button", { name: "Play 1:23–1:35" }),
    );
    await waitFor(() => expect(player().currentTime).toBe(83));
  });
});
