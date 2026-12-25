// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { Profiler, useContext, useState, type ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatClientContext, type ChatSummary } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { createMockChatClient } from "@/features/chats/mock-client";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { TestReads } from "@/lib/workspace-reads/testing";
import { createComponentDrawCounter } from "@/test/component-draws";
import { LatestUpdate } from "./LatestUpdate";
import { TicketAgentSession } from "./TicketAgent";
import { useTicket } from "./open-ticket";
import { OpenTicketFor } from "./open-ticket/parts/activity-testing";
import { ticketFor } from "./open-ticket/parts/ticket-fixture";
import { AgentContext } from "./ticket-agent-context";
import { useTicketReviewDecision } from "./use-ticket-review-decision";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
});

const report = {
  activity_id: "a-1",
  brief: { text: "Drafted a fix", truncated: false },
  reported_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
  editing_agent: "Agent",
  supporting_document_id: null,
};
const ticket = ticketFor("T-KQ1");

function Session({ children }: { children?: ReactNode }) {
  const record = useTicket(ticket.reference);
  return (
    <TicketAgentSession
      selected={ticket.reference}
      record={record}
      preview={ticket}
    >
      {(loading) => (
        <>
          <output>{loading ? "loading" : "ready"}</output>
          {children}
        </>
      )}
    </TicketAgentSession>
  );
}

function AgentReadiness() {
  return (
    <output>
      {useContext(AgentContext)?.ready
        ? "Agent context ready"
        : "Agent context unavailable"}
    </output>
  );
}

test("the agent context waits for the latest update, then is ready", async () => {
  bridge.invoke.mockResolvedValue(report);
  render(
    <TestReads primed={{ ticket }}>
      <Session />
    </TestReads>,
  );
  expect(screen.getByText("loading")).toBeTruthy();
  expect(await screen.findByText("ready")).toBeTruthy();
});

test("the agent context and the Latest update property share one read", async () => {
  bridge.invoke.mockResolvedValue(report);
  render(
    <OpenTicketFor reference={ticket.reference}>
      <Session>
        <LatestUpdate active />
      </Session>
    </OpenTicketFor>,
  );
  await screen.findByText("ready");
  await screen.findByText("Drafted a fix");
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "latest_update"),
  ).toHaveLength(1);
});

test("the agent context is ready even when the Ticket's record cannot be read", async () => {
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "show_ticket")
      throw { code: "failed", message: "disk hiccup" };
    return null;
  });
  render(
    <TestReads>
      <Session>
        <AgentReadiness />
      </Session>
    </TestReads>,
  );
  expect(await screen.findByText("Agent context ready")).toBeTruthy();
  expect(bridge.invoke).toHaveBeenCalledWith("show_ticket", {
    reference: ticket.reference,
  });
});

test("a failed read of the latest update still lets the page open", async () => {
  bridge.invoke.mockRejectedValue(new Error("Database unavailable"));
  render(
    <TestReads primed={{ ticket }}>
      <Session />
    </TestReads>,
  );
  expect(await screen.findByText("ready")).toBeTruthy();
});

test("what an agent does reaches the page through its context, without drawing the page again", async () => {
  bridge.invoke.mockResolvedValue(report);
  const at = new Date().toISOString();
  const working = (step: string): ChatSummary => ({
    id: "c",
    title: "Fix the cache",
    harness_id: "codex",
    harness_name: "Codex",
    retention: "active",
    tickets: [{ reference: ticket.reference, status: ticket.status }],
    activity: "working",
    needs_you: false,
    created_at: at,
    updated_at: at,
    status: { rank: "working", word: step, unseen: false },
    muted: false,
  });
  let linked = [working("Reading")];
  const client = { ...createMockChatClient(), linkedTo: async () => linked };
  function Following({ children }: { children: ReactNode }) {
    const [revision, setRevision] = useState(0);
    return (
      <ChatFeatureContext
        value={{
          overview: NO_CHAT_OVERVIEW,
          revision,
          openRequest: null,
          chatRequest: null,
          requestChat: () => {},
        }}
      >
        <button type="button" onClick={() => setRevision(revision + 1)}>
          Next step
        </button>
        {children}
      </ChatFeatureContext>
    );
  }
  function Agent() {
    const state = useContext(AgentContext)?.state;
    return <output>{JSON.stringify(state)}</output>;
  }
  const Page = vi.fn(() => null);
  function Open() {
    const record = useTicket(ticket.reference);
    return (
      <TicketAgentSession
        selected={ticket.reference}
        record={record}
        preview={ticket}
      >
        {(loading) => (
          <>
            <output>{loading ? "loading" : "ready"}</output>
            <Agent />
            <Page />
          </>
        )}
      </TicketAgentSession>
    );
  }
  render(
    <ChatClientContext value={client}>
      <Following>
        <TestReads primed={{ ticket }}>
          <Open />
        </TestReads>
      </Following>
    </ChatClientContext>,
  );
  await screen.findByText("ready");
  await screen.findByText(/Reading/);
  const draws = Page.mock.calls.length;

  linked = [working("Testing")];
  fireEvent.click(screen.getByRole("button", { name: "Next step" }));
  await screen.findByText(/Testing/);
  expect(Page).toHaveBeenCalledTimes(draws);
});

test("one agent step with a Ticket open redraws only the agent surface, not the page body, within the 1,000-component budget", async () => {
  bridge.invoke.mockResolvedValue(report);
  const at = new Date().toISOString();
  const working = (step: string): ChatSummary => ({
    id: "c",
    title: "Fix the cache",
    harness_id: "codex",
    harness_name: "Codex",
    retention: "active",
    tickets: [{ reference: ticket.reference, status: ticket.status }],
    activity: "working",
    needs_you: false,
    created_at: at,
    updated_at: at,
    status: { rank: "working", word: step, unseen: false },
    muted: false,
  });
  let linked = [working("Reading")];
  let notifyOverview: (() => void) | null = null;
  const baseClient = createMockChatClient();
  const client = {
    ...baseClient,
    linkedTo: async () => linked,
    overview: async () => ({ ...NO_CHAT_OVERVIEW, working: 1 }),
    subscribeOverview: (listener: (o: typeof NO_CHAT_OVERVIEW) => void) => {
      notifyOverview = () => listener({ ...NO_CHAT_OVERVIEW, working: 1 });
      return () => {
        notifyOverview = null;
      };
    },
  };

  const onBodyDraw = vi.fn();
  const onReviewDraw = vi.fn();
  const onAgentDraw = vi.fn();

  function ReviewBody() {
    onReviewDraw();
    useTicketReviewDecision(true, undefined);
    return <MarkdownDocument source="Ticket body paragraph." />;
  }
  function PageBody() {
    onBodyDraw();
    return <ReviewBody />;
  }
  function AgentSurface() {
    onAgentDraw();
    const state = useContext(AgentContext)?.state;
    return <output data-testid="agent-step">{JSON.stringify(state)}</output>;
  }
  function Open() {
    const record = useTicket(ticket.reference);
    return (
      <TicketAgentSession
        selected={ticket.reference}
        record={record}
        preview={ticket}
      >
        {(loading) => (
          <>
            <output>{loading ? "loading" : "ready"}</output>
            <AgentSurface />
            <PageBody />
          </>
        )}
      </TicketAgentSession>
    );
  }
  const counter = createComponentDrawCounter();
  const { container } = render(
    <Profiler id="ticket" onRender={counter.onRender}>
      <ChatClientContext value={client}>
        <ChatProvider>
          <OpenTicketFor reference={ticket.reference}>
            <Open />
          </OpenTicketFor>
        </ChatProvider>
      </ChatClientContext>
    </Profiler>,
  );
  counter.attach(container);

  await screen.findByText("ready");
  await screen.findByText(/Reading/);
  onBodyDraw.mockClear();
  onReviewDraw.mockClear();
  onAgentDraw.mockClear();
  counter.reset();

  linked = [working("Running tests")];
  act(() => {
    notifyOverview?.();
  });
  await screen.findByText(/Running tests/);

  expect(onAgentDraw.mock.calls.length).toBeGreaterThan(0);
  expect(onBodyDraw).toHaveBeenCalledTimes(0);
  expect(onReviewDraw).toHaveBeenCalledTimes(0);
  expect(counter.total()).toBeGreaterThan(0);
  expect(counter.total()).toBeLessThanOrEqual(1_000);
});
