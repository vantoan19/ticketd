// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { agentsClient, type Agent } from "@/features/agents/client";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { agentRequests } from "@/lib/api/agent-requests";
import { discussions, type Discussion } from "@/lib/api/discussions";
import { DiscussionCrumb } from "./DiscussionCrumb";
import { forgetKept } from "./kept";
import { PlanDiscussions } from "./PlanDiscussions";
import { returned, returnToDiscussion } from "./return-to";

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
vi.mock("@/features/agents/client", () => ({
  agentsClient: { list: vi.fn() },
}));

const reviewer: Agent = {
  id: "a1",
  name: "Reviewer",
  handle: "reviewer",
  handle_ambiguous: false,
  avatar: "",
  description: "",
  instructions: "",
  preferences: "",
  runs_with: { harness: "codex", model: null },
  advisers: [],
};

const onPlan: Discussion = {
  id: "d1",
  source: { kind: "plan", id: "plan-1" },
  anchor: null,
  file: null,
  outcomes: [],
  anchor_state: { state: "whole" },
  resolved_at: null,
  created_at: "2026-01-01T00:00:00.000Z",
  updated_at: "2026-01-01T00:00:00.000Z",
  entry_count: 1,
  first_entry: null,
};

const none = { discussions: [], next_offset: null };

const show = () =>
  render(
    <PlanDiscussions
      planId="plan-1"
      spec={null}
      readOnly={false}
      onOpenSpec={() => {}}
    />,
  );

beforeEach(() => {
  vi.mocked(discussions.list).mockResolvedValue(none);
  vi.mocked(discussions.thread).mockResolvedValue({
    discussion: onPlan,
    entries: [],
    next_offset: null,
  });
  vi.mocked(agentsClient.list).mockResolvedValue([reviewer]);
  vi.mocked(agentRequests.list).mockResolvedValue([]);
  vi.mocked(agentRequests.send).mockResolvedValue({} as never);
});

afterEach(() => {
  cleanup();
  returned();
  forgetKept();
  vi.clearAllMocks();
});

describe("Agents on a Plan", () => {
  it("asks a mentioned Agent with the first words of a Plan discussion", async () => {
    show();
    fireEvent.click(await screen.findByRole("button", { name: /^Comments/ }));
    const box = screen.getByRole("textbox", { name: "New comment" });
    fireEvent.change(box, { target: { value: "@rev" } });
    fireEvent.click(
      await screen.findByRole("button", { name: "Reviewer @reviewer" }),
    );
    fireEvent.change(box, {
      target: { value: "@reviewer what is missing?" },
    });
    expect(agentRequests.send).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Send to Reviewer" }));

    await waitFor(() =>
      expect(agentRequests.send).toHaveBeenCalledWith(
        {
          discussionId: null,
          documentId: null,
          source: { kind: "plan", id: "plan-1" },
          selection: null,
        },
        {
          requestId: expect.any(String),
          agentId: "a1",
          question: "@reviewer what is missing?",
          excluded: [],
        },
      ),
    );
  });

  it("opens on the discussion the person came back to from its Chat", async () => {
    vi.mocked(discussions.list).mockResolvedValue({
      discussions: [onPlan],
      next_offset: null,
    });
    const scrolled = vi.fn();
    Element.prototype.scrollIntoView = function () {
      scrolled(this.getAttribute("data-discussion"));
    };
    returnToDiscussion({ sourceId: "plan-1", discussionId: "d1" });

    show();

    await waitFor(() => expect(scrolled).toHaveBeenCalledWith("d1"));
    screen.getByRole("textbox", { name: "New comment" });
  });

  it("leads from the Chat back to the Plan", () => {
    const openPlan = vi.fn();
    const openDocument = vi.fn();
    render(
      <DocumentNavigation.Provider value={openDocument}>
        <PlanNavigation.Provider value={openPlan}>
          <DiscussionCrumb
            openTicket={null}
            source={{
              discussion_id: "d1",
              source: { kind: "plan", id: "plan-1" },
              ticket_reference: null,
            }}
          />
        </PlanNavigation.Provider>
      </DocumentNavigation.Provider>,
    );

    fireEvent.click(screen.getByRole("button", { name: "Back to the Plan" }));

    expect(openPlan).toHaveBeenCalledWith("plan-1");
    expect(openDocument).not.toHaveBeenCalled();
  });
});
