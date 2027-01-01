// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { agentsClient, type Agent } from "@/features/agents/client";
import { forgetKept } from "@/features/discussions/kept";
import type { ArtifactView } from "@/lib/api/artifacts";
import {
  designRequests,
  type DesignRequest,
  type DesignRequests,
} from "@/lib/api/design-requests";
import { discussions, type Discussion } from "@/lib/api/discussions";
import { artifactView } from "../organize/test-fixtures";
import { useArtifactDiscussions } from "./use-artifact-discussions";

vi.mock("@/lib/api/discussions", () => ({
  discussions: {
    seen: vi.fn(async () => {}),
    list: vi.fn(),
    thread: vi.fn(),
  },
}));
vi.mock("@/lib/api/design-requests", () => ({
  designRequests: { list: vi.fn(), send: vi.fn() },
}));
vi.mock("@/features/agents/client", () => ({
  agentsClient: { list: vi.fn() },
}));
vi.mock("@/lib/api/agent-work", () => ({
  agentWork: { list: vi.fn(async () => []) },
}));

function comment(id: string, body: string): Discussion {
  const place = {
    revision_id: null,
    payload_id: "p1",
    filename: "bag.html",
    locator: { kind: "whole" as const },
    artifact: { version_id: "version-1", member: "bag.html" },
  };
  return {
    id,
    source: { kind: "artifact", id: "artifact-1" },
    anchor: null,
    file: {
      pinned: place,
      original: place,
      reviewed_available: true,
      version_number: 1,
      original_version_number: 1,
    },
    anchor_state: { state: "attached", occurrence: 0 },
    resolved_at: null,
    created_at: "2026-12-22T10:00:00.000Z",
    updated_at: "2026-12-22T10:00:00.000Z",
    entry_count: 1,
    first_entry: {
      id: `${id}-entry`,
      discussion_id: id,
      parent_id: null,
      body,
      editing_agent: null,
      created_at: "2026-12-22T10:00:00.000Z",
      updated_at: "2026-12-22T10:00:00.000Z",
    },
    outcomes: [],
  };
}

const view: ArtifactView = {
  ...artifactView,
  artifact_type: "design",
  title: "Checkout",
  version_id: "version-1",
  number: 1,
  files: [
    { name: "bag.html", filename: "bag.html", primary: true },
  ] as ArtifactView["files"],
};

const request = (
  patch: Partial<DesignRequest> = {},
  comments: DesignRequest["comments"] = [
    { discussion_id: "d1", reply_entry_id: null, general: false },
  ],
): DesignRequest => ({
  request_id: "send-1",
  chat_id: "chat-1",
  message_id: "message-1",
  version_id: "version-1",
  state: "working",
  paused: false,
  result: null,
  waiting_version: null,
  comments,
  ask: false,
  answered_by: "Codex",
  harness: "codex",
  agent_id: null,
  note: null,
  answer: null,
  changed: [],
  ...patch,
});

function stands(found: DesignRequests) {
  vi.mocked(designRequests.list).mockResolvedValue(found);
}

function Harness() {
  const [open, setOpen] = useState(false);
  const { button, panel, dialog } = useArtifactDiscussions({
    view,
    member: null,
    open,
    onOpenChange: setOpen,
    onShowPlace: () => {},
  });
  return (
    <>
      {button}
      {panel}
      {dialog}
    </>
  );
}

async function opened() {
  const user = userEvent.setup();
  render(<Harness />);
  await user.click(screen.getByRole("button", { name: "Discussion" }));
  return user;
}

beforeEach(() => {
  forgetKept();
  vi.mocked(discussions.list).mockResolvedValue({
    discussions: [
      comment("d1", "Make the total bigger"),
      comment("d2", "Say what it costs"),
      comment("d3", "Round the button"),
    ],
    next_offset: null,
  });
  vi.mocked(agentsClient.list).mockResolvedValue([
    { id: "designer", name: "Designer" } as Agent,
  ]);
  vi.mocked(designRequests.send).mockReset();
  vi.mocked(designRequests.send).mockResolvedValue({ chat_id: "chat-1" });
});
afterEach(cleanup);

describe("sending a Design's comments", () => {
  test("the chosen ones go once, to the Chat that made the version", async () => {
    stands({
      requests: [],
      held: [],
      maker: { chat_id: "chat-1", title: "Checkout" },
    });
    const user = await opened();

    await user.click(
      await screen.findByRole("checkbox", { name: "Send: Round the button" }),
    );
    await user.click(screen.getByRole("button", { name: "Send 2" }));
    expect(screen.getByRole("dialog").textContent).toContain("Checkout · v1");
    expect(designRequests.send).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Send 2 comments" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(designRequests.send).toHaveBeenCalledExactlyOnceWith({
      request_id: expect.any(String),
      artifact_id: "artifact-1",
      version_id: "version-1",
      discussion_ids: ["d1", "d2"],
      chat_id: "chat-1",
      agent_id: null,
    });
  });

  test("without that Chat a saved Agent is asked", async () => {
    stands({ requests: [], maker: null, held: [] });
    const user = await opened();

    await user.click(await screen.findByRole("button", { name: "Send 3" }));
    await screen.findByRole("combobox", { name: "Who answers" });
    await user.click(screen.getByRole("button", { name: "Send 3 comments" }));

    await waitFor(() =>
      expect(designRequests.send).toHaveBeenCalledWith(
        expect.objectContaining({ chat_id: null, agent_id: "designer" }),
      ),
    );
  });

  test("an answered comment is sent again only when the person ticks it", async () => {
    stands({
      requests: [
        request({
          state: "answered",
          result: { version_id: "version-2", number: 2 },
        }),
      ],
      maker: null,
      held: [],
    });
    const user = await opened();

    await screen.findByText("Answered in v2");
    screen.getByRole("button", { name: "Send 2" });
    await user.click(
      screen.getByRole("checkbox", { name: "Send: Make the total bigger" }),
    );
    screen.getByRole("button", { name: "Send 3" });
  });

  test("a comment in work says so and is not chosen again", async () => {
    stands({
      requests: [
        request(),
        request(
          {
            request_id: "send-2",
            state: "answered",
            result: { version_id: "version-2", number: 2 },
          },
          [{ discussion_id: "d2", reply_entry_id: "a2", general: true }],
        ),
      ],
      maker: null,
      held: [],
    });
    await opened();

    await screen.findByText("In work");
    screen.getByText("No reply of its own");
    expect(
      screen.queryByRole("checkbox", { name: "Send: Make the total bigger" }),
    ).toBeNull();
    // Nor is the answered one ticked by itself.
    screen.getByRole("button", { name: "Send 1" });
  });
});
