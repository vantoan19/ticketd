// @vitest-environment jsdom
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { ChatClientContext, ChatError } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { TicketNavigation } from "@/features/tickets/navigation";
import {
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import { cutTitle } from "@/features/chats/model";
import { codexChat } from "@/features/chats/sub-agent-fixtures";
import { subAgentPartFixtures } from "@/features/chats/sub-agent-part-fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(cleanup);

async function open(
  chat: MockChat,
  onOpenTicket: ((reference: string) => void) | null = null,
) {
  const client = createMockChatClient({ chats: [chat] });
  render(
    <TicketNavigation.Provider value={onOpenTicket}>
      <ChatClientContext value={client}>
        <ChatProvider>
          <TestReads>
            <ChatsView
              {...(onOpenTicket && {
                beside: null,
                onBeside: (reference: string | null, how: "open" | "close") => {
                  if (how === "open" && reference) onOpenTicket(reference);
                },
              })}
            />
          </TestReads>
        </ChatProvider>
      </ChatClientContext>
    </TicketNavigation.Provider>,
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: new RegExp(`^${chat.chat.title}`),
    }),
  );
  await screen.findByRole("heading", { name: chat.chat.title });
  // The list supplies the title while the conversation is still loading.
  await waitFor(() =>
    expect(
      screen.queryByRole("status", { name: "Opening the Chat" }),
    ).toBeNull(),
  );
  return client;
}

const chatsCss = readFileSync(join(__dirname, "chats.css"), "utf8");
const chatsRoles = readFileSync(
  join(__dirname, "../../components/ui/surface-roles/chats-chats.css"),
  "utf8",
);
const fixtures = () => subAgentPartFixtures();

const summaryWithSubAgents = {
  name: (name: string, element: Element | null) => {
    const summary = /Worked for .* · 3 sub-agents/;
    return [
      name,
      element?.getAttribute("aria-description"),
      element?.textContent,
    ].some((text) => text && summary.test(text));
  },
};

test("while sub-agents run after the reply, one pill counts them in the tray", async () => {
  await open(fixtures().reply);
  const pill = screen.getByRole("button", { name: "2 sub-agents working" });
  expect(pill.getAttribute("aria-haspopup")).toBe("dialog");
  expect(pill.getAttribute("aria-expanded")).toBe("false");
  // The strip is the only live signal: no working line, and the box offers a plain message.
  expect(screen.queryByText("Working…")).toBeNull();
  expect(screen.getByPlaceholderText("Message Claude Code")).toBeTruthy();
});

test("the pill opens a list of what runs, showing each row's second line, and Esc closes it", async () => {
  const base = fixtures().reply;
  await open({
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent) =>
        agent.id === "sa-bypass"
          ? { ...agent, current_step: "Reading src/api/limit.ts" }
          : { ...agent, current_step: undefined },
      ),
    },
  });
  const pill = screen.getByRole("button", { name: "2 sub-agents working" });
  fireEvent.click(pill);
  const list = await screen.findByRole("dialog", {
    name: "Running sub-agents",
  });
  expect(pill.getAttribute("aria-expanded")).toBe("true");
  expect(
    within(list)
      .getAllByRole("button", { name: /^(?!Stop|\d+ finished)/ })
      .map((one) => one.textContent),
  ).toEqual([
    expect.stringMatching(
      /^Find limiter bypassesReading src\/api\/limit\.ts2m \d+s$/,
    ),
    expect.stringMatching(/^Check limiter test coverageStarting…2m \d+s$/),
  ]);
  fireEvent.keyDown(list, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("when one of two working sub-agents needs approval, the pill shows an amber dot and the popover puts it first with Needs your approval", async () => {
  await open(fixtures().approval);
  const pill = screen.getByRole("button", {
    name: "1 sub-agent needs you · 1 working",
  });
  expect(
    pill.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).not.toBeNull();
  fireEvent.click(pill);
  const list = await screen.findByRole("dialog", {
    name: "Running sub-agents",
  });
  const items = within(list).getAllByRole("button", {
    name: /^(?!Stop|\d+ finished)/,
  });
  expect(items[0]?.textContent).toMatch(
    /^Check limiter test coverageNeeds your approval/,
  );
  expect(
    items[0]?.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).not.toBeNull();
  expect(items[1]?.textContent).toMatch(
    /^Find limiter bypassesStarting…2m \d+s$/,
  );
  expect(
    within(list).getByRole("button", {
      name: "Stop Check limiter test coverage",
    }),
  ).toBeTruthy();
});

test("one running sub-agent: the pill names it and opens its view", async () => {
  await open(fixtures().one);
  const pill = screen.getByRole("button", {
    name: /^Find limiter bypasses, working, 2m \d+s$/,
  });
  expect(pill.getAttribute("aria-haspopup")).toBeNull();
  fireEvent.click(pill);
  expect(
    await screen.findByRole("heading", { name: "Find limiter bypasses" }),
  ).toBeTruthy();
});

test("in the list, arrows move between rows, Enter opens one, Tab reaches Stop", async () => {
  await open(fixtures().reply);
  fireEvent.click(screen.getByRole("button", { name: "2 sub-agents working" }));
  const list = await screen.findByRole("dialog", {
    name: "Running sub-agents",
  });
  const items = within(list).getAllByRole("button", {
    name: /^(?!Stop|\d+ finished)/,
  });
  items[0]?.focus();
  fireEvent.keyDown(items[0] as HTMLElement, { key: "ArrowDown" });
  expect(document.activeElement).toBe(items[1]);
  fireEvent.keyDown(items[1] as HTMLElement, { key: "ArrowUp" });
  expect(document.activeElement).toBe(items[0]);
  expect(
    within(list).getByRole("button", { name: "Stop Find limiter bypasses" }),
  ).toBeTruthy();
  fireEvent.click(items[1] as HTMLElement);
  expect(
    await screen.findByRole("heading", { name: "Check limiter test coverage" }),
  ).toBeTruthy();
});

test("the compact list keeps a nested Sub-agent next to its parent", async () => {
  await open(fixtures().codexNested);
  fireEvent.click(screen.getByRole("button", { name: "3 sub-agents working" }));
  const group = within(screen.getByRole("group", { name: "Working" }));
  const rows = group.getAllByRole("button", { name: /^(?!Stop)/ });
  const child = group.getByRole("button", { name: /^Run the payment tests/ });
  expect(rows[1]).toBe(child);
  fireEvent.click(child);
  expect(
    await screen.findByRole("heading", { name: "Run the payment tests" }),
  ).toBeTruthy();
});

test("the plan pill and the strip share one line", async () => {
  await open(fixtures().plan);
  const plan = screen.getByRole("button", { name: /2 of 4 done/ });
  const strip = screen.getByRole("button", { name: "2 sub-agents working" });
  expect(plan.parentElement).toBe(strip.parentElement);
});

test("Stop in a list row stops that sub-agent alone, with no confirmation", async () => {
  const client = await open(fixtures().reply);
  const stop = vi.spyOn(client, "stopSubAgent");
  fireEvent.click(screen.getByRole("button", { name: "2 sub-agents working" }));
  const list = await screen.findByRole("dialog", {
    name: "Running sub-agents",
  });
  fireEvent.click(
    within(list).getByRole("button", { name: "Stop Find limiter bypasses" }),
  );
  expect(stop).toHaveBeenCalledWith("c-limiter", "sa-bypass");
  // The stopped sub-agent folds into the finished turn line; unfolding reveals it,
  // and the strip now names the one that is left running.
  const foldBtn = await screen.findByRole("button", summaryWithSubAgents);
  if (foldBtn.getAttribute("aria-expanded") !== "true") {
    fireEvent.click(foldBtn);
  }
  expect(
    (
      await screen.findByRole("button", {
        name: /^Sub-agent Find limiter bypasses, stopped/,
      })
    ).closest(".chat-subagent-row")?.textContent,
  ).toMatch(/Find limiter bypasses.* · Stopped/);
  expect(
    screen.getByRole("button", {
      name: /^Check limiter test coverage, working, 2m/,
    }),
  ).toBeTruthy();
});

test("no strip without a running sub-agent, and none in a Chat without any", async () => {
  await open(fixtures().stoppedAll);
  expect(screen.queryByText(/sub-agents? running/)).toBeNull();
});

test("Stop all says what it stops: the sub-agents alone, or the turn and the sub-agents", async () => {
  await open(fixtures().reply);
  expect(
    screen.getByRole("button", { name: "Stop 2 sub-agents" }),
  ).toBeTruthy();
  cleanup();
  await open(fixtures().inTurn);
  expect(
    screen.getByRole("button", { name: "Stop the turn and 2 sub-agents" }),
  ).toBeTruthy();
});

test("Stop all with no turn stops every sub-agent and leaves a row below the reply", async () => {
  await open(fixtures().reply);
  fireEvent.click(screen.getByRole("button", { name: "Stop 2 sub-agents" }));
  expect(await screen.findByText("You stopped 2 sub-agents.")).toBeTruthy();
  // Stopped sub-agents fold into the finished turn summary line; unfolding shows them.
  const foldBtn = screen.getByRole("button", summaryWithSubAgents);
  if (foldBtn.getAttribute("aria-expanded") !== "true") {
    fireEvent.click(foldBtn);
  }
  expect(
    screen
      .getAllByRole("button", { name: /^Sub-agent .*, stopped/ })
      .map((one) => one.closest(".chat-subagent-row")?.textContent),
  ).toEqual([
    expect.stringMatching(/^Find limiter bypasses.* · Stopped$/),
    expect.stringMatching(/^Check limiter test coverage.* · Stopped$/),
  ]);
  // Nothing runs: no strip, no Stop, and the box offers a plain message.
  expect(screen.queryByText(/sub-agents? running/)).toBeNull();
  expect(screen.queryByRole("button", { name: /^Stop/ })).toBeNull();
});

test("an approval from a sub-agent names it, and the name opens its view", async () => {
  await open(fixtures().approval);
  const card = await screen.findByRole("group", {
    name: /^Check limiter test coverage wants to run npm test -- rate-limit/,
  });
  const name = within(card).getByRole("button", {
    name: "Check limiter test coverage",
  });
  expect(card.textContent).toContain("wants to run");
  // The sub-agent asks, so the harness is not named in its place.
  expect(card.textContent).not.toContain("Claude Code wants");
  fireEvent.click(name);
  expect(
    await screen.findByRole("heading", { name: "Check limiter test coverage" }),
  ).toBeTruthy();
});

test("a sub-agent approval title matching its name is shown once and remains a link", async () => {
  const approval = fixtures().approval;
  await open({
    ...approval,
    items: (approval.items ?? []).map((item) =>
      item.kind === "request"
        ? { ...item, title: "Check limiter test coverage" }
        : item,
    ),
  });
  const card = await screen.findByRole("group", {
    name: "Check limiter test coverage npm test -- rate-limit",
  });
  expect(within(card).getByRole("heading").textContent).toBe(
    "Check limiter test coverage",
  );
  fireEvent.click(
    within(card).getByRole("button", { name: "Check limiter test coverage" }),
  );
  expect(
    await screen.findByRole("heading", {
      level: 2,
      name: "Check limiter test coverage",
    }),
  ).toBeTruthy();
});

test("an owned approval renders the unified waiting card above the sub-agent foot", async () => {
  const approval = fixtures().approval;
  const client = await open({
    ...approval,
    items:
      approval.items?.map((item) =>
        item.kind === "request" ? { ...item, command: item.subject } : item,
      ) ?? [],
  });
  fireEvent.click(
    screen.getByRole("button", { name: /^Sub-agent Check limiter test/ }),
  );
  const card = await screen.findByRole("group", {
    name: /^Check limiter test coverage wants to run/,
  });
  expect(
    within(card).queryByRole("button", { name: /^Check limiter/ }),
  ).toBeNull();
  const footer = screen.getByRole("region", {
    name: "Sub-agent status and actions",
  });
  const foot = footer.querySelector<HTMLElement>(".chat-subagent-foot")!;
  expect(foot).not.toBeNull();
  expect(card.contains(foot)).toBe(false);
  expect(
    Boolean(
      card.compareDocumentPosition(foot) & Node.DOCUMENT_POSITION_FOLLOWING,
    ),
  ).toBe(true);
  expect(
    card.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).not.toBeNull();
  expect(
    [...card.querySelectorAll(".chat-request-age")].some((el) =>
      /^Asked /.test(el.textContent?.trim() ?? ""),
    ),
  ).toBe(true);
  expect(within(foot).getByText("Needs approval")).toBeTruthy();
  expect(
    footer.querySelector('[role="status"][aria-live="polite"]')?.textContent,
  ).toBe("Needs approval");
  expect(within(card).getAllByText("npm test -- rate-limit")).toHaveLength(1);
  expect(
    within(card).getByRole("button", { name: "Copy command" }),
  ).toBeTruthy();
  expect(
    within(foot).getByRole("button", {
      name: "Stop Check limiter test coverage",
    }),
  ).toBeTruthy();
  expect(within(card).getByRole("button", { name: /Allow once/ })).toBeTruthy();
  const answer = vi.spyOn(client, "answer");
  const heading = within(card).getByRole("heading", { name: /wants to run/ });
  heading.focus();
  fireEvent.keyDown(heading, { key: "1" });
  await waitFor(() =>
    expect(answer).toHaveBeenCalledWith("c-limiter", "req-tests", {
      option_id: "allow",
    }),
  );
  expect(document.activeElement).toBe(screen.getByLabelText("Conversation"));
});

test.each(["Stop", "Steer"])(
  "an arriving approval keeps focus on the child’s %s control",
  async (verb) => {
    const fixture = codexWithDirectInput();
    const ownedApproval = fixtures().approval.items?.find(
      (item) => item.kind === "request",
    );
    if (!ownedApproval) throw new Error("Expected an approval fixture");
    const client = await open(fixture);
    fireEvent.click(
      screen.getByRole("button", {
        name: /^Sub-agent Update the refund calls/,
      }),
    );
    const field = await screen.findByRole("textbox", {
      name: "Message Update the refund calls",
    });
    fireEvent.change(field, { target: { value: "Check partial refunds" } });
    const footer = within(
      screen.getByRole("region", { name: "Sub-agent status and actions" }),
    );
    const label = `${verb} Update the refund calls`;
    footer.getByRole("button", { name: label }).focus();
    act(() =>
      client.push(fixture.chat.id, { ...ownedApproval, owner: "sa-refunds" }),
    );
    await footer.findByRole("group", {
      name: /Update the refund calls wants to run/,
    });
    const foot = within(
      footer
        .getByRole("button", { name: label })
        .closest<HTMLElement>(".chat-subagent-foot")!,
    );
    expect(document.activeElement).toBe(
      foot.getByRole("button", { name: label }),
    );
  },
);

test("clicking a sub-agent's name in a waiting question title opens that sub-agent", async () => {
  const base = fixtures().approval;
  await open({
    ...base,
    items: (base.items ?? []).map((item) =>
      item.kind === "request"
        ? {
            ...item,
            request: "question",
            title: "Which approach should we take?",
            subject: undefined,
            command: undefined,
            options: [
              { id: "a", label: "Option A" },
              { id: "b", label: "Option B" },
            ],
          }
        : item,
    ),
  });
  const card = await screen.findByRole("group", {
    name: /Check limiter test coverage.*Which approach/,
  });
  fireEvent.click(
    within(card).getByRole("button", { name: "Check limiter test coverage" }),
  );
  expect(
    await screen.findByRole("heading", {
      level: 2,
      name: "Check limiter test coverage",
    }),
  ).toBeTruthy();
});

test("in another sub-agent's view a line says who needs you, and Review goes there", async () => {
  await open(fixtures().approval);
  fireEvent.click(
    screen.getByRole("button", { name: /^Sub-agent Find limiter bypasses/ }),
  );
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  const line = screen
    .getByRole("button", { name: "Review" })
    .closest("section") as HTMLElement;
  expect(line.textContent).toContain("Check limiter test coverage needs you");
  expect(screen.queryByRole("group", { name: /wants to run/ })).toBeNull();
  fireEvent.click(within(line).getByRole("button", { name: "Review" }));
  expect(
    await screen.findByRole("heading", { name: "Check limiter test coverage" }),
  ).toBeTruthy();
  const request = await screen.findByRole("group", { name: /wants to run/ });
  expect(document.activeElement).toBe(
    within(request).getByRole("heading", { name: /wants to run/ }),
  );
});

test("a long sub-agent title is cut at about 40 characters in a request", () => {
  expect(
    cutTitle("Review the retry backoff in the webhook sender and queue"),
  ).toBe("Review the retry backoff in the webhook…");
  expect(cutTitle("Find limiter bypasses")).toBe("Find limiter bypasses");
});

test("Stop changes the selected sub-agent's status and returns focus to its conversation", async () => {
  const client = await open(fixtures().reply);
  const stop = vi.spyOn(client, "stopSubAgent");
  fireEvent.click(
    screen.getByRole("button", { name: /^Sub-agent Find limiter bypasses/ }),
  );
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  const status = screen.getByRole("status");
  expect(status.getAttribute("aria-live")).toBe("polite");
  expect(status.textContent).toBe("Working");
  const button = screen.getByRole("button", {
    name: "Stop Find limiter bypasses",
  });
  button.focus();
  fireEvent.click(button);
  expect(stop).toHaveBeenCalledWith("c-limiter", "sa-bypass");
  expect(await screen.findByText("You stopped it.")).toBeTruthy();
  expect(screen.getByRole("status")).toBe(status);
  expect(status.textContent).toBe("Stopped");
  expect(
    screen.queryByRole("button", { name: "Stop Find limiter bypasses" }),
  ).toBeNull();
  expect(document.activeElement).toBe(screen.getByLabelText("Conversation"));
});

test("a turn the harness started says so in place of a message, and the title opens the sub-agent", async () => {
  await open(fixtures().done);
  const line = screen
    .getByText("Started by Claude Code: sub-agent finished")
    .closest("p") as HTMLElement;
  expect(line.textContent).toMatch(
    /Started by Claude Code: sub-agent finished\s*·\s*Check limiter test coverage$/,
  );
  // It stands where the person's message would: before the turn it started.
  expect(screen.queryByText(/^You:/)).toBeTruthy(); // the first turn's own message
  fireEvent.click(
    within(line).getByRole("button", { name: "Check limiter test coverage" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Check limiter test coverage" }),
  ).toBeTruthy();
});

test("a turn the harness started with no sub-agent finished only says who started it", async () => {
  await open(fixtures().startedAlone);
  const line = screen.getByText("Started by Claude Code").closest("p");
  expect(line?.textContent).toBe("Started by Claude Code");
  expect(screen.queryByText(/sub-agent finished/)).toBeNull();
});

test("a turn ticketd started names ticketd, not the harness", async () => {
  await open(fixtures().wake);
  expect(
    screen.getByText("Started by ticketd: sub-agent finished"),
  ).toBeTruthy();
  expect(screen.queryByText(/Started by Codex/)).toBeNull();
});

test("a turn ticketd just started shows why before any of its work", async () => {
  await open(fixtures().wakeStarting);
  expect(
    screen.getByText("Started by ticketd: sub-agent finished"),
  ).toBeTruthy();
});

/** The fixture's woken turn as a Continue, after a turn that ended with `marker`. */
function continuedAfter(marker: {
  reason: "failed" | "stopped";
  usage_limit?: true;
}) {
  const base = fixtures().wakeStarting;
  const items = base.items ?? [];
  const woken = items.findIndex((item) => item.kind === "turn" && item.origin);
  return {
    ...base,
    items: [
      ...items.slice(0, woken),
      {
        id: "ending",
        at: items[woken]!.at,
        kind: "marker" as const,
        ...marker,
        turn_id: "t1",
      },
      ...items
        .slice(woken)
        .map((item) =>
          item.kind === "turn" && item.origin
            ? { ...item, origin: { by: "ticketd_continue" as const } }
            : item,
        ),
    ],
  };
}

test("a turn ticketd continued after a usage limit reset says so instead of looking like user words", async () => {
  await open(continuedAfter({ reason: "failed", usage_limit: true }));
  expect(
    screen.getByText("Continued by ticketd after your usage limit reset"),
  ).toBeTruthy();
  expect(screen.queryByText(/Started by ticketd/)).toBeNull();
});

test("a Continue after Stop says nothing about a usage limit", async () => {
  await open(continuedAfter({ reason: "stopped" }));
  expect(screen.getByText("Continued by ticketd")).toBeTruthy();
  expect(screen.queryByText(/usage limit/)).toBeNull();
});

test("a turn the person started has no such line", async () => {
  await open(subAgentPartFixtures().reply);
  expect(screen.queryByText(/^Started by/)).toBeNull();
});

test("after a restart the tray says what happens next, neutrally", async () => {
  await open(fixtures().restart);
  const notice = screen
    .getByText("2 sub-agents lost contact when ticketd quit")
    .closest("section") as HTMLElement;
  expect(notice.textContent).toContain(
    "Your next message tells Claude Code, which can resume them.",
  );
  // Unified waiting card first line: amber dot on the notice, no buttons.
  expect(
    notice.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).not.toBeNull();
  expect(within(notice).queryByRole("button")).toBeNull();
  // Contact-lost sub-agents fold into the finished turn summary line; unfolding shows them.
  const foldBtn = screen.getByRole("button", summaryWithSubAgents);
  if (foldBtn.getAttribute("aria-expanded") !== "true") {
    fireEvent.click(foldBtn);
  }
  expect(
    screen.getAllByRole("button", { name: /^Sub-agent .*contact lost/ }),
  ).toHaveLength(2);
});

test("the restart notice says Codex without resuming, and one sub-agent in the singular", async () => {
  const base = fixtures().restart;
  await open({
    ...base,
    chat: {
      ...base.chat,
      harness: { id: "codex", name: "Codex" },
      restart_notice: {
        sub_agents: ["sa-bypass"],
        background_tasks: [],
        resume: false,
      },
    },
  });
  const notice = screen
    .getByText("1 sub-agent lost contact when ticketd quit")
    .closest("section") as HTMLElement;
  expect(notice.textContent).toContain("Your next message tells Codex.");
  expect(notice.textContent).not.toContain("resume");
});

test("the message sent with the note shows a caption that opens to the exact note", async () => {
  await open(fixtures().restartSent);
  expect(screen.queryByText(/lost contact when ticketd quit/)).toBeNull();
  const caption = screen.getByRole("button", {
    name: "With a note on 2 lost sub-agents",
  });
  expect(caption.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByText(/^From ticketd:/)).toBeNull();
  fireEvent.click(caption);
  expect(caption.getAttribute("aria-expanded")).toBe("true");
  expect(
    screen.getByText(
      "From ticketd: these sub-agents were running when ticketd quit and are not running now: Find limiter bypasses, Check limiter test coverage. You can resume them.",
    ),
  ).toBeTruthy();
  fireEvent.click(caption);
  expect(screen.queryByText(/^From ticketd:/)).toBeNull();
});

test("the Chat's one polite status says the work goes on, and a request is announced by its title", async () => {
  await open(fixtures().reply);
  const status = () =>
    [...document.querySelectorAll('.chat-dock .sr-only[aria-live="polite"]')]
      .map((one) => one.textContent)
      .filter(Boolean)
      .join("|");
  expect(status()).toBe("2 sub-agents working");
  cleanup();
  await open(fixtures().approval);
  await screen.findByRole("group", { name: /wants to run/ });
  expect(status()).toBe(
    "Check limiter test coverage wants to run npm test -- rate-limit",
  );
});

test("Esc in a sub-agent's view goes back and stops nothing", async () => {
  const client = await open(fixtures().reply);
  const stop = vi.spyOn(client, "stop");
  const stopOne = vi.spyOn(client, "stopSubAgent");
  const open1 = screen.getByRole("button", {
    name: /^Sub-agent Find limiter bypasses/,
  });
  fireEvent.click(open1);
  const heading = await screen.findByRole("heading", {
    name: "Find limiter bypasses",
  });
  fireEvent.keyDown(heading, { key: "Escape" });
  await screen.findByRole("heading", { name: "Review the rate limiter" });
  expect(stop).not.toHaveBeenCalled();
  expect(stopOne).not.toHaveBeenCalled();
});

test("a turn that holds sub-agent rows is never skipped by content-visibility", async () => {
  // WebKit keeps such a turn skipped after Back focuses its row and focus then
  // leaves: the rows go blank and dead (T-UB282, WK-1). Other turns keep the rule.
  await open(fixtures().reply);
  const holding = document
    .querySelector(".chat-subagent")
    ?.closest(".chat-turnpart");
  expect(holding?.hasAttribute("data-subagents")).toBe(true);
  const others = [...document.querySelectorAll(".chat-turnpart")].filter(
    (part) => part !== holding,
  );
  for (const part of others)
    expect(part.hasAttribute("data-subagents")).toBe(false);
  expect(chatsCss).toMatch(
    /\.chat-turnpart\[data-subagents\] \{\s*content-visibility: visible/,
  );
});

const settle = () => new Promise((resolve) => setTimeout(resolve, 800));

test("while the main agent only waits on running sub-agents, there is no working line", async () => {
  // The host says it is "Working"; the spinning rows and the strip are the live signal.
  const base = fixtures().inTurn;
  await open({
    ...base,
    chat: {
      ...base.chat,
      doing: {
        label: "Working",
        since: new Date(Date.now() - 60_000).toISOString(),
      },
    },
  });
  await settle();
  expect(
    screen.getByRole("button", { name: "Stop the turn and 2 sub-agents" }),
  ).toBeTruthy();
  expect(document.querySelector(".chat-working")).toBeNull();
});

test("while the main agent works beside running background sub-agents, Working for… is the last line", async () => {
  const base = fixtures().inTurn;
  await open({
    ...base,
    chat: {
      ...base.chat,
      doing: {
        label: "Working",
        since: new Date(Date.now() - 124_000).toISOString(),
      },
      sub_agents: base.chat.sub_agents.map((agent) =>
        agent.status === "running" ? { ...agent, background: true } : agent,
      ),
    },
  });
  await settle();
  const workingLine = document.querySelector(".chat-working");
  expect(workingLine?.textContent).toMatch(/^Working for 2m \d+s$/);
  expect(workingLine).toBe(
    document.querySelector(".chat-col")?.lastElementChild,
  );
});

test("the working line still shows while the main agent writes, sub-agents or not", async () => {
  const base = fixtures().inTurn;
  const turn = base.items?.find(
    (item) => item.kind === "turn" && item.outcome === "active",
  );
  await open({
    ...base,
    items: [
      ...(base.items ?? []),
      {
        id: "r-live",
        at: new Date().toISOString(),
        turn_id: turn?.kind === "turn" ? turn.turn_id : "t1",
        kind: "response",
        state: "streaming",
        text: "Looking at the",
      },
    ],
  });
  expect(
    (await screen.findByText("Writing")).closest(".chat-working"),
  ).not.toBeNull();
});

test("Esc stops a running turn, but with only sub-agents running it does nothing", async () => {
  // Stopping minutes of background work takes the Stop button, never a stray key.
  const client = await open(fixtures().reply);
  const stop = vi.spyOn(client, "stop");
  const stopButton = screen.getByRole("button", { name: "Stop 2 sub-agents" });
  expect(stopButton.getAttribute("aria-keyshortcuts")).toBeNull();
  fireEvent.keyDown(document.querySelector(".chat-scroll") as Element, {
    key: "Escape",
  });
  fireEvent.keyDown(document.querySelector(".chat-scroll") as Element, {
    key: "Escape",
  });
  expect(stop).not.toHaveBeenCalled();
  cleanup();
  const turnClient = await open(fixtures().inTurn);
  const stopTurn = vi.spyOn(turnClient, "stop");
  expect(
    screen
      .getByRole("button", { name: "Stop the turn and 2 sub-agents" })
      .getAttribute("aria-keyshortcuts"),
  ).toBe("Escape");
  fireEvent.keyDown(document.querySelector(".chat-scroll") as Element, {
    key: "Escape",
  });
  expect(stopTurn).toHaveBeenCalledTimes(1);
});

async function openList(chat: MockChat) {
  const client = await open(chat);
  const count = chat.chat.sub_agents.filter(
    (agent) => agent.status === "running",
  ).length;
  fireEvent.click(
    screen.getByRole("button", { name: `${count} sub-agents working` }),
  );
  const list = await screen.findByRole("dialog", {
    name: "Running sub-agents",
  });
  const rows = within(list).getAllByRole("button", {
    name: /^(?!Stop|\d+ finished)/,
  });
  return { client, rows };
}

test("a row that ends under focus hands focus to the next row in the open list", async () => {
  const chat = fixtures().codexNested;
  const { client, rows } = await openList(chat);
  (rows[1] as HTMLElement).focus();
  await act(() => client.stopSubAgent(chat.chat.id, "sa-pay-tests"));
  await waitFor(() => {
    const left = within(
      screen.getByRole("dialog", { name: "Running sub-agents" }),
    ).getAllByRole("button", { name: /^(?!Stop|\d+ finished)/ });
    expect(left).toHaveLength(2);
    expect(document.activeElement).toBe(left[1]);
  });
});

test("when the list closes itself with one left, focus lands on the pill", async () => {
  const chat = fixtures().reply;
  const { client, rows } = await openList(chat);
  (rows[1] as HTMLElement).focus();
  await act(() => client.stopSubAgent(chat.chat.id, "sa-tests"));
  const pill = await screen.findByRole("button", {
    name: /^Find limiter bypasses, working/,
  });
  expect(document.activeElement).toBe(pill);
});

test("when the strip leaves, focus goes to the message box", async () => {
  const chat = fixtures().reply;
  const { client, rows } = await openList(chat);
  (rows[0] as HTMLElement).focus();
  await act(async () => {
    await client.stopSubAgent(chat.chat.id, "sa-bypass");
    await client.stopSubAgent(chat.chat.id, "sa-tests");
  });
  await waitFor(() =>
    expect(screen.queryByText(/sub-agents? running/)).toBeNull(),
  );
  expect(document.activeElement).toBe(
    screen.getByPlaceholderText("Message Claude Code"),
  );
});

test("a pill that leaves under focus hands focus to the message box", async () => {
  const chat = fixtures().one;
  const client = await open(chat);
  const pill = within(
    screen.getByRole("region", { name: chat.chat.title }),
  ).getByRole("button", {
    name: /^Check limiter test coverage|^Find limiter bypasses/,
  });
  pill.focus();
  const running = chat.chat.sub_agents.find((a) => a.status === "running");
  await act(() => client.stopSubAgent(chat.chat.id, running?.id ?? ""));
  await waitFor(() => expect(pill.isConnected).toBe(false));
  expect(document.activeElement).toBe(
    screen.getByPlaceholderText("Message Claude Code"),
  );
});

test("arrows work from Stop, Escape returns focus to the strip, and keyboard Stop stays on its own row", async () => {
  const user = userEvent.setup();
  const client = await open(fixtures().reply);
  const stop = vi.spyOn(client, "stopSubAgent");
  const opener = screen.getByRole("button", { name: "2 sub-agents working" });
  await user.click(opener);
  const rows = within(
    screen.getByRole("dialog", { name: "Running sub-agents" }),
  );
  const stopBypasses = rows.getByRole("button", {
    name: "Stop Find limiter bypasses",
  });
  stopBypasses.focus();
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(
    rows.getByRole("button", { name: /^Check limiter test coverage/ }),
  );
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(opener));
  expect(stop).not.toHaveBeenCalled();
  await user.keyboard("{Enter}");
  const reopened = within(
    await screen.findByRole("dialog", { name: "Running sub-agents" }),
  );
  reopened.getByRole("button", { name: "Stop Find limiter bypasses" }).focus();
  await user.keyboard("{Enter}");
  expect(stop).toHaveBeenCalledExactlyOnceWith("c-limiter", "sa-bypass");
  expect(
    screen.queryByRole("heading", { name: "Find limiter bypasses" }),
  ).toBeNull();
});

test("clocks use tabular figures", () => {
  for (const selector of [
    /\.chat-subagent \.chat-step-suffix \{[^}]*font-variant-numeric: tabular-nums/,
    /\.chat-subagent-foot \{[^}]*font-variant-numeric: tabular-nums/,
    /\.chat-subagent-pill \.chat-plan-pill-now \{[^}]*font-variant-numeric: tabular-nums/,
  ])
    expect(chatsRoles).toMatch(selector);
});

test("sub-agent page uses a recessed brief and drops the foot second sentence at 480px", () => {
  expect(chatsRoles).toMatch(
    /\.chat-subagent-page \.chat-ai,\s*\.chat-subagent-page \.chat-ai \.markdown-document\s*\{[^}]*font-size:\s*var\(--text-ui\)[^}]*line-height:\s*var\(--text-ui-line\)/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-subagent-kind\s*\{[^}]*border:\s*1px solid var\(--border\)[^}]*background:\s*var\(--surface\)/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-subagent-brief\s*\{[^}]*background:\s*var\(--recessed\)/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-subagent-card\s*\{[^}]*border:\s*1px solid var\(--border\)[^}]*background:\s*var\(--surface\)/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-tray > \.chat-subagent-foot\s*\{[^}]*border:\s*1px solid var\(--border\)[^}]*background:\s*var\(--surface\)/,
  );
  expect(chatsCss).toMatch(
    /:where\(\.chat-pane\[data-width~="max-480"\]\)\s*\.chat-subagent-foot-hint\s*\{[^}]*display:\s*none/,
  );
});

test("a sub-agent row previews the current step and its page retires the telemetry bar for the foot", async () => {
  const fixture = fixtures().reply;
  await open({
    ...fixture,
    chat: {
      ...fixture.chat,
      sub_agents: fixture.chat.sub_agents.map((agent) =>
        agent.id === "sa-bypass"
          ? {
              ...agent,
              current_step: "Reading src/api/limit.ts",
              steps_count: 3,
              files_changed: 2,
              usage: { total_tokens: 12480 },
            }
          : agent.status === "completed"
            ? { ...agent, steps_count: 2, files_changed: 1 }
            : agent,
      ),
    },
  });
  const row = screen.getByRole("button", {
    name: /^Sub-agent Find limiter bypasses/,
  });
  expect(within(row).getByText("Reading src/api/limit.ts")).toBeTruthy();
  expect(within(row).getByText("Claude Haiku 5.5")).toBeTruthy();
  // Finished sub-agent folds inside the finished turn line; unfolding reveals it.
  const foldBtn = screen.getByRole("button", summaryWithSubAgents);
  if (foldBtn.getAttribute("aria-expanded") !== "true") {
    expect(
      screen.queryByRole("button", {
        name: /^Sub-agent Proofread the API docs/,
      }),
    ).toBeNull();
    fireEvent.click(foldBtn);
  }
  const finished = screen.getByRole("button", {
    name: /^Sub-agent Proofread the API docs/,
  });
  expect(within(finished).getByText("2 steps · 1 file changed")).toBeTruthy();
  fireEvent.click(
    screen.getByRole("button", { name: /^Sub-agent Find limiter bypasses/ }),
  );
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  expect(screen.queryByRole("list", { name: "Sub-agent details" })).toBeNull();
  expect(screen.queryByText("L1")).toBeNull();
  const footer = within(
    screen.getByRole("region", { name: "Sub-agent status and actions" }),
  );
  expect(footer.getByText(/Working for 2m \d+s\./)).toBeTruthy();
  expect(
    footer.getByText("To change its work, message the main agent."),
  ).toBeTruthy();
  expect(footer.getByRole("status").textContent).toBe("Working");
});

function codexWithDirectInput() {
  const fixture = codexChat();
  return {
    ...fixture,
    chat: {
      ...fixture.chat,
      sub_agents: fixture.chat.sub_agents.map((agent) => ({
        ...agent,
        capabilities: {
          ...agent.capabilities,
          direct_message: agent.id !== "sa-pay-tests",
        },
      })),
    },
  };
}

test("a confirmed Codex sub-agent receives a steer and shows the host's user message", async () => {
  const fixture = codexWithDirectInput();
  const client = await open(fixture);
  const mainSend = vi.spyOn(client, "send");
  const direct = vi
    .spyOn(client, "sendSubAgent")
    .mockImplementation(async (id, owner, text) => {
      client.push(id, {
        id: "direct-message",
        kind: "user",
        at: new Date().toISOString(),
        owner,
        turn_id: "sa-refunds:run-1",
        text,
        delivery: "delivered",
        steer: true,
      });
    });
  fireEvent.click(
    screen.getByRole("button", { name: /^Sub-agent Update the refund calls/ }),
  );
  const field = (await screen.findByRole("textbox", {
    name: "Message Update the refund calls",
  })) as HTMLTextAreaElement;
  fireEvent.change(field, { target: { value: "Check partial refunds" } });
  fireEvent.click(
    screen.getByRole("button", { name: "Steer Update the refund calls" }),
  );
  expect(direct).toHaveBeenCalledWith(
    fixture.chat.id,
    "sa-refunds",
    "Check partial refunds",
  );
  expect(mainSend).not.toHaveBeenCalled();
  expect(
    await within(screen.getByLabelText("Conversation")).findByText(
      "Check partial refunds",
    ),
  ).toBeTruthy();
  await waitFor(() => expect(field.value).toBe(""));
  field.focus();
  const footer = within(
    screen.getByRole("region", { name: "Sub-agent status and actions" }),
  );
  const status = footer.getByRole("status");
  expect(status.textContent).toBe("Working");
  expect(footer.queryByText(/message the main agent/)).toBeNull();
  act(() =>
    client.patch(fixture.chat.id, {
      sub_agents: fixture.chat.sub_agents.map((agent) =>
        agent.id === "sa-refunds"
          ? {
              ...agent,
              status: "completed",
              ended_at: new Date().toISOString(),
            }
          : agent,
      ),
    }),
  );
  expect(footer.getByRole("status")).toBe(status);
  expect(status.textContent).toBe("Completed");
  expect(document.activeElement).toBe(field);
  const send = screen.getByRole<HTMLButtonElement>("button", {
    name: "Send Update the refund calls",
  });
  expect(send.type).toBe("submit");
  expect(send.form).toBe(field.form);
  expect(send.disabled).toBe(true);
  expect(
    screen.queryByRole("button", { name: "Steer Update the refund calls" }),
  ).toBeNull();
  field.focus();
  fireEvent.keyDown(field, { key: "Escape" });
  expect(
    within(screen.getByLabelText("Conversation")).queryByText(
      "Check partial refunds",
    ),
  ).toBeNull();
});

test("a refused direct draft belongs to its Codex sub-agent through a capability change", async () => {
  const fixture = codexWithDirectInput();
  const client = await open(fixture);
  vi.spyOn(client, "sendSubAgent").mockRejectedValueOnce(
    new ChatError("failed", "Codex refused the steer."),
  );
  fireEvent.click(
    screen.getByRole("button", { name: /^Sub-agent Update the refund calls/ }),
  );
  const field = (await screen.findByRole("textbox", {
    name: "Message Update the refund calls",
  })) as HTMLTextAreaElement;
  fireEvent.change(field, { target: { value: "Try refunds after a timeout" } });
  field.focus();
  fireEvent.keyDown(field, { key: "Enter" });
  expect(await screen.findByText(/Codex refused the steer/)).toBeTruthy();
  expect(field.value).toBe("Try refunds after a timeout");
  act(() =>
    client.patch(fixture.chat.id, {
      sub_agents: fixture.chat.sub_agents.map((agent) => ({
        ...agent,
        capabilities: { ...agent.capabilities, direct_message: false },
      })),
    }),
  );
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.getByText(/Codex refused the steer/)).toBeTruthy();
  expect(document.activeElement).toBe(screen.getByLabelText("Conversation"));
  act(() =>
    client.patch(fixture.chat.id, { sub_agents: fixture.chat.sub_agents }),
  );
  fireEvent.keyDown(
    screen.getByRole("heading", { name: "Update the refund calls" }),
    { key: "Escape" },
  );
  fireEvent.click(
    screen.getByRole("button", {
      name: /^Sub-agent Update the webhook handler/,
    }),
  );
  expect(
    (
      (await screen.findByRole("textbox", {
        name: "Message Update the webhook handler",
      })) as HTMLTextAreaElement
    ).value,
  ).toBe("");
  fireEvent.keyDown(
    screen.getByRole("heading", { name: "Update the webhook handler" }),
    { key: "Escape" },
  );
  fireEvent.click(
    screen.getByRole("button", { name: /^Sub-agent Update the refund calls/ }),
  );
  expect(
    (
      (await screen.findByRole("textbox", {
        name: "Message Update the refund calls",
      })) as HTMLTextAreaElement
    ).value,
  ).toBe("Try refunds after a timeout");
});

test("the strip folds finished Sub-agents and leaves linked tickets on the transcript", async () => {
  const base = fixtures().reply;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent) =>
        agent.id === "sa-bypass"
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  await open(chat);
  const opener = screen.getByRole("button", { name: "2 sub-agents working" });
  fireEvent.click(opener);
  const list = await screen.findByRole("dialog", {
    name: "Running sub-agents",
  });
  const rows = within(list);
  const working = rows.getByRole("group", { name: "Working" });
  expect(
    within(working).getByRole("button", { name: /^Find limiter bypasses/ }),
  ).toBeTruthy();
  expect(rows.queryByText("T-UB471")).toBeNull();
  expect(screen.getByRole("button", { name: /Open T-UB471/ })).toBeTruthy();
  const finished = rows.getByRole("button", { name: /^\d+ finished$/ });
  expect(finished.getAttribute("aria-expanded")).toBe("false");
  expect(
    rows.queryByRole("button", { name: /^Proofread the API docs/ }),
  ).toBeNull();
  fireEvent.click(finished);
  const ended = rows.getByRole("button", { name: /^Proofread the API docs/ });
  expect(
    within(ended.closest("li")!).queryByRole("button", { name: /^Stop/ }),
  ).toBeNull();
});

test("one running Sub-agent opens directly while its ticket stays on the transcript card", async () => {
  const base = fixtures().one;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent) =>
        agent.id === "sa-bypass"
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  await open(chat);
  const pill = screen.getByRole("button", {
    name: /^Find limiter bypasses, working, 2m \d+s$/,
  });
  expect(within(pill).queryByText("T-UB471")).toBeNull();
  expect(screen.getByRole("button", { name: /Open T-UB471/ })).toBeTruthy();
});

test("sub-agent rows show Starting…, waiting status with an amber dot, first sentence of the answer, red failure reasons, and nested waiting", async () => {
  const base = fixtures().reply;
  const starting = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent) =>
        agent.id === "sa-bypass"
          ? { ...agent, current_step: undefined, steps_count: 0 }
          : agent.status === "completed"
            ? {
                ...agent,
                steps_count: 2,
                files_changed: 1,
                result:
                  "Fixed two typos in `docs/api.md`. Everything else matches.",
              }
            : agent,
      ),
    },
  };
  await open(starting);
  const workingRow = screen.getByRole("button", {
    name: /^Sub-agent Find limiter bypasses/,
  });
  expect(within(workingRow).getByText("Starting…")).toBeTruthy();
  const doneRow = screen.getByRole("button", {
    name: /^Sub-agent Proofread the API docs/,
  });
  expect(
    within(doneRow).getByText("Fixed two typos in docs/api.md."),
  ).toBeTruthy();
  expect(within(doneRow).queryByText("2 steps · 1 file changed")).toBeNull();
  cleanup();

  // Direct approval replaces spinner with amber dot and says "Needs your approval".
  await open(fixtures().approval);
  const waitingRow = screen.getByRole("button", {
    name: /^Sub-agent Check limiter test coverage/,
  });
  const waitingContainer = waitingRow.closest(".chat-subagent-row")!;
  expect(within(waitingRow).getByText("Needs your approval")).toBeTruthy();
  expect(waitingContainer.querySelector(".lucide-loader-circle")).toBeNull();
  expect(
    waitingContainer.querySelector('[data-slot="status-dot"]'),
  ).toBeTruthy();
  cleanup();

  // Nested descendant question surfaces "Needs your answer" and preserves nested count.
  const nestedBase = codexChat();
  const nestedChild = nestedBase.chat.sub_agents.find(
    (agent) => agent.id === "sa-pay-tests",
  )!;
  await open({
    ...nestedBase,
    items: [
      ...(nestedBase.items ?? []),
      {
        id: "req-nested-q",
        at: nestedChild.started_at,
        kind: "request",
        request: "question",
        state: "pending",
        owner: nestedChild.id,
        title: "Which retry mode should the tests assert?",
        options: [{ id: "o1", label: "Exponential" }],
        free_text: false,
      },
    ],
  });
  const parentRow = screen.getByRole("button", {
    name: /^Sub-agent Update the refund calls/,
  });
  const parentContainer = parentRow.closest(".chat-subagent-row")!;
  const nestedCue = parentRow.querySelector(".chat-subagent-nested")!;
  expect(within(nestedCue as HTMLElement).getByText("1 nested")).toBeTruthy();
  expect(
    within(nestedCue as HTMLElement).getByText("Needs your answer"),
  ).toBeTruthy();
  expect(
    parentRow.querySelector(".chat-subagent-detail")?.textContent,
  ).not.toContain("Needs your answer");
  expect(parentContainer.querySelector(".lucide-loader-circle")).toBeNull();
  expect(
    parentContainer.querySelector('[data-slot="status-dot"]'),
  ).toBeTruthy();
  cleanup();

  // Failed rows show reason in red (or "Failed" when none was stored).
  const failBase = codexChat();
  const failedAgent = failBase.chat.sub_agents[0]!;
  await open({
    ...failBase,
    chat: {
      ...failBase.chat,
      sub_agents: [
        {
          ...failedAgent,
          status: "failed",
          detail: "The usage limit was reached.",
        },
        ...failBase.chat.sub_agents.slice(1),
      ],
    },
    items: (failBase.items ?? []).map((item) =>
      item.kind === "sub_agent" && item.sub_agent === failedAgent.id
        ? { ...item, status: "failed", detail: "The usage limit was reached." }
        : item,
    ),
  });
  // In codexChat() the turn is still live (a nested child runs), so the failed parent row stays visible.
  const failedRow = screen.getByRole("button", {
    name: new RegExp(`^Sub-agent ${failedAgent.title}, failed`),
  });
  const reasonEl = within(failedRow).getByText("The usage limit was reached.");
  expect(reasonEl.getAttribute("data-tone")).toBe("error");
  expect(chatsRoles).toMatch(
    /\.chat-subagent-detail\[data-tone="error"\]\s*\{[^}]*color:\s*var\(--error-foreground\)/,
  );
  cleanup();

  await open({
    ...failBase,
    chat: {
      ...failBase.chat,
      sub_agents: [
        { ...failedAgent, status: "failed", detail: null },
        ...failBase.chat.sub_agents.slice(1),
      ],
    },
    items: (failBase.items ?? []).map((item) =>
      item.kind === "sub_agent" && item.sub_agent === failedAgent.id
        ? { ...item, status: "failed" }
        : item,
    ),
  });
  const fallbackRow = screen.getByRole("button", {
    name: new RegExp(`^Sub-agent ${failedAgent.title}, failed`),
  });
  const fallbackDetail = fallbackRow.querySelector(".chat-subagent-detail");
  expect(fallbackDetail?.textContent).toBe("Failed");
  expect(fallbackDetail?.getAttribute("data-tone")).toBe("error");
});

test("consecutive Sub-agents share a card with linked tickets and readable model metadata", async () => {
  const base = fixtures().inTurn;
  const items = base.items ?? [];
  const saIndex = items.findIndex((item) => item.kind === "sub_agent");
  const withTicket = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent) =>
        agent.id === "sa-bypass"
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB954",
                  title: "Group sub-agents",
                  status: "In progress",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  await open(withTicket);
  const groups = screen.getAllByRole("group", { name: "Sub-agents" });
  expect(groups).toHaveLength(1);
  expect(groups[0]?.classList.contains("chat-subagent-group")).toBe(true);
  expect(
    groups[0]?.querySelectorAll(".chat-subagent-row").length,
  ).toBeGreaterThanOrEqual(2);
  // Linked ticket sits after the title and before the right-side time and state.
  const bypassBtn = screen.getByRole("button", {
    name: /^Sub-agent Find limiter bypasses/,
  });
  expect(bypassBtn.querySelector("button")).toBeNull();
  const bypassRow = bypassBtn.closest(".chat-subagent-row")!;
  const modelEl = bypassRow.querySelector(".chat-subagent-model")!;
  const ticketRef = within(bypassRow as HTMLElement).getByRole("button", {
    name: "Open T-UB954 Group sub-agents, In progress",
  });
  const rightEl = bypassRow.querySelector(".chat-subagent-right")!;
  expect(
    modelEl.compareDocumentPosition(ticketRef) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    ticketRef.compareDocumentPosition(rightEl) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(rightEl.textContent).toMatch(/2m \d+s/);
  cleanup();

  // Main-agent prose between sub-agents starts a new group.
  const splitItems = [...items];
  splitItems.splice(saIndex + 1, 0, {
    id: "mid-prose",
    at: new Date().toISOString(),
    turn_id: "t1",
    kind: "response",
    state: "complete",
    text: "While that runs, checking coverage next.",
  });
  await open({ ...base, items: splitItems });
  expect(screen.getAllByRole("group", { name: "Sub-agents" })).toHaveLength(2);

  // Sub-agent cards use the Paper & Dot card surface.
  expect(chatsRoles).toMatch(
    /\.chat-subagent-group\s*\{[^}]*border:\s*1px solid var\(--border\)[^}]*background:\s*var\(--surface\)/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-subagent-group\s*>\s*\.chat-subagent-row\s*\+\s*\.chat-subagent-row\s*\{[^}]*border-top:\s*1px solid var\(--hairline\)/,
  );
  expect(chatsRoles).not.toMatch(
    /\.chat-subagent[^{]*\{[^}]*var\(--(?:well|sheet)/,
  );
});

test("UI polish contracts: branch banner corners, on-grid sub-agent cards, rail metadata weight, and direct-message icons", async () => {
  expect(chatsRoles).toMatch(
    /\.chat-branch-banner\s*\{[^}]*border-top-left-radius:\s*var\(--radius-panel\)[^}]*border-top-right-radius:\s*var\(--radius-panel\)[^}]*background:\s*transparent/,
  );
  expect(chatsCss).toMatch(
    /\.chat-subagent-brief\s*\{[^}]*padding:\s*11px 16px;/,
  );
  expect(chatsCss).toMatch(
    /\.chat-subagent-card\s*\{[^}]*padding:\s*12px 16px;/,
  );
  expect(chatsCss).toMatch(
    /\.chat-brief-text\s*\{[^}]*min-width:\s*0;[^}]*overflow-wrap:\s*anywhere;/,
  );
  expect(chatsCss).toMatch(
    /\.chat-subagent-card-body\s*\{[^}]*overflow-wrap:\s*anywhere;/,
  );
  expect(chatsRoles).toMatch(
    /\[data-chat-rail\] \.rail-kv-value\s*\{[^}]*font-weight:\s*500;/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-subagent-title\s*\{[^}]*font-weight:\s*400;/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-subagent-detail\[data-tone="attention"\]\s*\{[^}]*color:\s*var\(--icon-caution\);[^}]*font-weight:\s*500;/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-subagent-group\s*\{[^}]*border-radius:\s*var\(--radius-panel\);/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-subagent-brief\s*\{[^}]*border-radius:\s*var\(--radius-panel\)/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-subagent-card\s*\{[^}]*border-radius:\s*var\(--radius-panel\);/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-tray > \.chat-subagent-foot\s*\{[^}]*border-radius:\s*var\(--radius-panel\);/,
  );
  expect(chatsRoles).toMatch(/\.chat-continue-line/);
  expect(chatsRoles).not.toMatch(
    /:is\(\.chat-request-footer, \.chat-option\) \.ui-button-key-hint/,
  );

  // SubAgentTray direct-message submit button shows ArrowUp when finished and CornerUpRight when running.
  const base = fixtures().reply;
  const withDirect = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent) =>
        agent.id === "sa-bypass" || agent.id === "sa-docs"
          ? {
              ...agent,
              capabilities: { ...agent.capabilities, direct_message: true },
            }
          : agent,
      ),
    },
  };
  await open(withDirect);
  fireEvent.click(
    screen.getByRole("button", { name: /^Sub-agent Find limiter bypasses/ }),
  );
  const runningSubmit = await screen.findByRole("button", {
    name: "Steer Find limiter bypasses",
  });
  expect(
    runningSubmit.querySelector("svg.lucide-corner-up-right"),
  ).toBeTruthy();

  fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
  await screen.findByRole("heading", { name: base.chat.title });
  const foldBtn = screen.getByRole("button", summaryWithSubAgents);
  if (foldBtn.getAttribute("aria-expanded") !== "true") {
    fireEvent.click(foldBtn);
  }
  fireEvent.click(
    screen.getByRole("button", { name: /^Sub-agent Proofread the API docs/ }),
  );
  const idleSubmit = await screen.findByRole("button", {
    name: "Send Proofread the API docs",
  });
  expect(idleSubmit.querySelector("svg.lucide-arrow-up")).toBeTruthy();
});
