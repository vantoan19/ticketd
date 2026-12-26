// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { agentsClient } from "@/features/agents/client";
import { agentRequests } from "@/lib/api/agent-requests";
import { discussions, type Discussion } from "@/lib/api/discussions";
import { forgetKept } from "./kept";
import { returned, returnToDiscussion } from "./return-to";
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
vi.mock("@/features/agents/client", () => ({
  agentsClient: { list: vi.fn() },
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
    outcomes: [],
    ...patch,
  };
}

let duration = 200;

function Harness({ revisionId }: { revisionId?: string }) {
  const { button, panel, media } = useFileDiscussions({
    fileId: "f1",
    revisionId,
    shownLocator: "f1/bytes/call.mp3",
    picture: false,
    places: "media",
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
          media?.onPlayer(node);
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
  duration = 200;
  vi.resetAllMocks();
  forgetKept();
  returned();
  vi.mocked(agentsClient.list).mockResolvedValue([
    {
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
    },
  ]);
  vi.mocked(agentRequests.list).mockResolvedValue([]);
  vi.mocked(agentRequests.preview).mockResolvedValue([]);
  vi.mocked(discussions.thread).mockResolvedValue({
    discussion: discussion(),
    entries: [],
    next_offset: null,
  });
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

    expect(await screen.findByText("File replaced")).toBeDefined();
    expect(screen.getByText("“1:23–1:35 · call.mp3”")).toBeDefined();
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

  test("asks an Agent about the picked moment", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await openPanel(user);
    player().currentTime = 83;
    await user.click(screen.getByRole("button", { name: "Use current time" }));
    await user.click(await screen.findByRole("button", { name: /^Recipient/ }));
    await user.click(await screen.findByRole("option", { name: /Designer/ }));
    await user.type(screen.getByLabelText("New comment"), "Why?");
    await user.click(screen.getByRole("button", { name: "Send to Designer" }));

    expect(agentRequests.send).toHaveBeenCalledWith(
      expect.objectContaining({
        file: {
          attachmentId: "f1",
          revisionId: null,
          locator: { kind: "time", start_ms: 83_000, end_ms: null },
          expectedLocator: "f1/bytes/call.mp3",
        },
      }),
      expect.objectContaining({ agentId: "a1" }),
    );
  });

  test("coming back from the Chat stops the player at the time", async () => {
    listed(discussion());
    returnToDiscussion({ sourceId: "f1", discussionId: "d1" });
    render(<Harness />);

    await waitFor(() => expect(player().currentTime).toBe(83));
    expect(
      screen.getByRole("complementary", { name: "Discussion" }),
    ).toBeDefined();
  });

  test("coming back to replaced media does not move the player", async () => {
    listed(discussion({ anchor_state: { state: "changed" } }));
    returnToDiscussion({ sourceId: "f1", discussionId: "d1" });
    render(<Harness />);

    expect(await screen.findByText("File replaced")).toBeDefined();
    expect(player().currentTime).toBe(0);
  });
});
