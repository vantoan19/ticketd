// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import userEvent from "@testing-library/user-event";
import { AutomationsView } from "@/features/automations/AutomationsView";
import { RunView } from "@/features/automations/RunView";
import { TicketNavigation } from "@/features/tickets/navigation";
import type {
  Automation,
  AutomationAgent,
  AutomationRunDetail,
} from "@/features/automations/client";
import { ChatClientContext } from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
window.DOMMatrixReadOnly = class {
  m22 = 1;
} as unknown as typeof DOMMatrixReadOnly;

const VERIFIER: AutomationAgent = {
  id: "agent-1",
  name: "Verifier",
  harness: "codex",
  model: null,
  instructions: "",
  tools: {
    read_files: true,
    edit_files: false,
    run_commands: false,
    any_command: false,
    allowed_commands: [],
    use_web: false,
  },
  turn_limit: 40,
  time_limit_minutes: 20,
  used_by: [],
};
/** An agent step, then an If with a step on each path. */
const VERIFY: Automation = {
  id: "automation-1",
  name: "Verify on staging",
  trigger: { kind: "tag_added", tag: "ready-for-testing" },
  conditions: [],
  steps: [
    {
      id: "verify",
      kind: "run_agent",
      agent_id: "agent-1",
      execution_folder: "C:\\code\\web-app",
      on_failure: null,
    },
    {
      id: "passed",
      kind: "if",
      checks: [{ kind: "tag", tag: "verified", has: true }],
      yes: [
        {
          id: "tell-me",
          kind: "notify",
          text: "Verified {{ticket.reference}}",
          opens: "run",
        },
      ],
      no: [
        {
          id: "send-back",
          kind: "change_ticket",
          change: { action: "add_tag", tag: "needs-fix" },
        },
      ],
    },
  ],
  enabled: true,
  arrived_off: false,
  problems: [],
  has_ticket: true,
};
const run = (patch: Partial<AutomationRunDetail>): AutomationRunDetail => ({
  id: "run-1",
  automation_id: VERIFY.id,
  status: "running",
  reason: null,
  needs_you: false,
  answer: null,
  automation_deleted: false,
  ticket: { id: "t-1", reference: "T-ZB7", title: "Show the wait time" },
  created_at: new Date().toISOString(),
  started_at: new Date().toISOString(),
  ended_at: null,
  definition: {
    name: VERIFY.name,
    trigger: VERIFY.trigger,
    conditions: [],
    steps: VERIFY.steps,
  },
  steps: [],
  ...patch,
});
const reached = (
  step_id: string,
  status: "running" | "completed" | "failed",
  reason: string | null = null,
) => ({
  step_id,
  status,
  reason,
  chat_id: step_id === "verify" ? "chat-1" : null,
  chat_owned: step_id === "verify",
  started_at: new Date().toISOString(),
  ended_at: null,
});

/** The fake Workspace's runs, newest first, changed by the commands the page sends. */
let runs: AutomationRunDetail[] = [];
let projects: unknown[] = [];
let runReadFailure: string | undefined;
const connectorEffects = [
  {
    id: "call-1",
    connector: "notion",
    tool: "notion-create-pages",
    target: "“Confirm delivery”",
    link: "https://notion.example/confirm-delivery",
    confirmed: true,
  },
  {
    id: "call-2",
    connector: "linear",
    tool: "create_comment",
    target: "MOR-119",
    link: null,
    confirmed: false,
  },
];
let reviewConnectorEffects = false;
let loseConfirmation = false;
let savedConfirmation: { id: unknown; run: AutomationRunDetail } | undefined;
let nextRunRead: Promise<AutomationRunDetail> | undefined;
beforeEach(() => {
  projects = [];
  reviewConnectorEffects = false;
  loseConfirmation = false;
  savedConfirmation = undefined;
  runReadFailure = undefined;
  nextRunRead = undefined;
  vi.mocked(invoke).mockClear();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const { id, requestId } = (args ?? {}) as {
      id?: string;
      requestId?: string;
    };
    const found = runs.find((item) => item.id === id);
    switch (command) {
      case "automation_list":
        return [VERIFY];
      case "automation_run_list_all":
        return [];
      case "list_projects":
        return projects;
      case "automation_agent_list":
        return [VERIFIER];
      case "automation_agent_connectors":
        return [];
      case "automation_run_list":
        return runs;
      case "automation_run_get": {
        if (runReadFailure) throw new Error(runReadFailure);
        const delayed = nextRunRead;
        nextRunRead = undefined;
        return delayed ?? found;
      }
      case "automation_run_stop":
        runs = runs.map((item) =>
          item.id === id
            ? { ...item, status: "needs_attention", reason: "You stopped it." }
            : item,
        );
        return runs.find((item) => item.id === id);
      case "automation_run_dismiss":
        runs = runs.map((item) =>
          item.id === id
            ? { ...item, needs_you: false, answer: "dismissed" }
            : item,
        );
        return null;
      case "automation_run_again": {
        if (reviewConnectorEffects && !("reviewed" in (args ?? {}))) {
          return { connector_effects: connectorEffects };
        }
        if (savedConfirmation && savedConfirmation.id === requestId) {
          runReadFailure = undefined;
          return savedConfirmation.run;
        }
        const again = run({ id: "run-2", status: "queued", started_at: null });
        if (loseConfirmation) {
          loseConfirmation = false;
          savedConfirmation = { id: requestId, run: again };
          runs = [{ ...again, status: "completed" }, ...runs];
          runReadFailure = "synthetic saved run read failure";
          throw { code: "failed", message: "synthetic bridge diagnostic" };
        }
        runs = [again, ...runs];
        return again;
      }
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const chat = createMockChatClient({
  chats: [
    {
      chat: chatState({ id: "chat-1", title: "Verify T-ZB7" }),
      items: [
        {
          id: "u1",
          at: new Date().toISOString(),
          kind: "user",
          text: "Verify T-ZB7",
          delivery: "delivered",
        },
      ],
    },
    // The Chat of a step whose agent never started: nothing was said in it.
    {
      chat: chatState({
        id: "chat-never",
        title: "Verify T-ZB7",
        has_composer: false,
        automation_ended_without_work: true,
      }),
    },
  ],
});
const requestChat = vi.fn();
const page = (version: number) => (
  <WorkspaceChangeProvider value={version}>
    <ChatFeatureContext
      value={{
        overview: NO_CHAT_OVERVIEW,
        revision: version,
        openRequest: null,
        chatRequest: null,
        requestChat,
      }}
    >
      <ChatClientContext value={chat}>
        <AutomationsView />
      </ChatClientContext>
    </ChatFeatureContext>
  </WorkspaceChangeProvider>
);
/** Opens the Automation's newest run from its Runs list. */
const openRun = async () => {
  const view = render(page(0), { wrapper: TestReads });
  const rows = await screen.findByRole("list", { name: "Automations" });
  fireEvent.click(await within(rows).findByRole("button"));
  // The Automation's Steps/Runs control opens its history.
  fireEvent.click(await screen.findByRole("radio", { name: "Runs" }));
  const today = await screen.findByRole("list", { name: "Runs, Today" });
  fireEvent.click(within(today).getAllByRole("button")[0]!);
  const steps = await screen.findByRole("application", { name: "Steps" });
  // The canvas draws its cards a moment after it appears.
  await within(steps).findAllByRole("button");
  return view;
};
const cards = () =>
  within(screen.getByRole("application", { name: "Steps" }))
    .getAllByRole("button")
    .map((button) =>
      // What a Notify me or Change ticket card says is not this view's to decide.
      button
        .getAttribute("aria-label")
        ?.replace(/^(Notify me|Change ticket): [^,]*, /, "$1, "),
    );

test("a successful running poll clears the earlier Workspace read error", async () => {
  runs = [run({ steps: [reached("verify", "running")] })];
  const view = await openRun();

  const message = "Could not read the Workspace.";
  runReadFailure = message;
  view.rerender(page(1));
  const error = await screen.findByText(`That did not work. ${message}`);

  runReadFailure = undefined;
  await waitFor(() => expect(document.body.contains(error)).toBe(false), {
    timeout: 3_000,
  });
});

test("a run that needs attention opens on the canvas with each step's status and why it failed, and can be run again", async () => {
  runs = [
    run({
      status: "needs_attention",
      reason: "The agent reached its limit of 40 turns before finishing.",
      ended_at: new Date().toISOString(),
      steps: [
        reached(
          "verify",
          "failed",
          "The agent reached its limit of 40 turns before finishing.",
        ),
      ],
    }),
  ];
  await openRun();

  // Every step of the run's definition, in run order; nothing can be added.
  expect(cards()).toEqual([
    "When a tag is added: ready-for-testing",
    "Run agent: Verifier, step 1 of 2, Failed",
    "If: Ticket has tag verified, step 2 of 2, Not run",
    "Notify me, Yes path, step 1 of 1, Not run",
    "Change ticket, No path, step 1 of 1, Not run",
  ]);
  expect(screen.getByRole("status").textContent).toBe("Needs attention");
  // It opens on the step that failed: why, and the agent's Chat.
  const panel = screen.getByRole("complementary", { name: "Timeline" });
  expect(panel.textContent).toContain(
    "The agent reached its limit of 40 turns before finishing.",
  );
  expect(within(panel).getByRole("button", { name: "Open Chat" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Run again" }));

  // The new run opens: queued, from the first step.
  await waitFor(() =>
    expect(screen.getByRole("status").textContent).toBe("Queued"),
  );
  // The canvas draws its cards a moment after the run loads.
  await waitFor(() =>
    expect(cards()[1]).toBe("Run agent: Verifier, step 1 of 2, Waiting"),
  );
  expect(invoke).toHaveBeenCalledWith("automation_run_again", {
    id: "run-1",
    requestId: expect.any(String),
  });
});

test("a run whose agent failed opens that agent to change it", async () => {
  runs = [
    run({
      status: "needs_attention",
      ended_at: new Date().toISOString(),
      steps: [
        reached(
          "verify",
          "failed",
          "Verifier tried to create an issue in Linear. This agent can only read Linear, so nothing was sent.",
        ),
      ],
    }),
  ];
  await openRun();

  fireEvent.click(screen.getByRole("button", { name: "Edit agent" }));

  const name = await screen.findByRole<HTMLInputElement>("textbox", {
    name: "Name",
  });
  expect(name.value).toBe("Verifier");
  expect(screen.queryByRole("application", { name: "Steps" })).toBeNull();
});

test("Run again lets the person review earlier changes and cancel before confirming", async () => {
  reviewConnectorEffects = true;
  runs = [
    run({ status: "needs_attention", ended_at: new Date().toISOString() }),
  ];
  await openRun();

  const user = userEvent.setup();
  const opener = screen.getByRole("button", { name: "Run again" });
  opener.focus();
  await user.keyboard("{Enter}");
  const review = await screen.findByRole("dialog", {
    name: "Run “Verify on staging” again?",
  });
  const earlierRun = within(review).getByRole("region", {
    name: "The earlier run",
  });
  expect(
    within(earlierRun).getByText("1 change made · 1 not confirmed"),
  ).toBeTruthy();
  const [made, unconfirmed] = within(earlierRun).getAllByRole("listitem");
  expect(made?.textContent).toContain("New page “Confirm delivery”");
  expect(made?.textContent).toContain("Notion");
  expect(unconfirmed?.textContent).toContain("Comment on MOR-119");
  expect(unconfirmed?.textContent).toContain("Linear");
  expect(unconfirmed?.textContent).toContain("Not confirmed");

  const open = within(review).getByRole("button", {
    name: "Open New page “Confirm delivery”",
  });
  expect(
    within(review).queryByRole("button", { name: "Open Comment on MOR-119" }),
  ).toBeNull();
  await waitFor(() => expect(document.activeElement).toBe(open));
  vi.mocked(openUrl).mockResolvedValueOnce(undefined);
  await user.keyboard("{Enter}");
  expect(openUrl).toHaveBeenCalledWith(connectorEffects[0]?.link);
  await user.tab();
  expect(document.activeElement).toBe(
    within(review).getByRole("button", { name: "Cancel" }),
  );
  await user.keyboard("{Enter}");
  await waitFor(() => expect(document.activeElement).toBe(opener));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(runs).toHaveLength(1);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "automation_run_again"),
  ).toEqual([
    ["automation_run_again", { id: "run-1", requestId: expect.any(String) }],
  ]);

  await user.keyboard("{Enter}");
  const reopened = await screen.findByRole("dialog", {
    name: "Run “Verify on staging” again?",
  });
  const confirm = within(reopened).getByRole("button", { name: "Run again" });
  await waitFor(() => expect(confirm.hasAttribute("aria-busy")).toBe(false));
  await user.tab();
  await user.tab();
  expect(document.activeElement).toBe(confirm);
  await user.keyboard("{Enter}");
  await waitFor(() =>
    expect(runs.map(({ id }) => id)).toEqual(["run-2", "run-1"]),
  );
  expect(invoke).toHaveBeenCalledWith("automation_run_again", {
    id: "run-1",
    reviewed: connectorEffects,
    requestId: expect.any(String),
  });
});

test("a reviewed run replays its saved enqueue after the reply is lost", async () => {
  reviewConnectorEffects = true;
  loseConfirmation = true;
  runs = [
    run({ status: "needs_attention", ended_at: new Date().toISOString() }),
  ];
  await openRun();

  fireEvent.click(screen.getByRole("button", { name: "Run again" }));
  const review = await screen.findByRole("dialog", {
    name: "Run “Verify on staging” again?",
  });
  const confirm = within(review).getByRole("button", { name: "Run again" });
  await waitFor(() => expect(confirm.hasAttribute("aria-busy")).toBe(false));
  fireEvent.click(confirm);

  const details = await within(review).findByRole("button", {
    name: "Details",
  });
  expect(within(review).queryByText("synthetic bridge diagnostic")).toBeNull();
  fireEvent.click(details);
  expect(within(review).getByText("synthetic bridge diagnostic")).toBeTruthy();
  expect(runs[0]?.status).toBe("completed");

  fireEvent.click(confirm);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(runs.map(({ id }) => id)).toEqual(["run-2", "run-1"]);
});

test("a run that needs you can be dismissed from its own view", async () => {
  runs = [
    run({
      status: "needs_attention",
      reason: "Limit",
      needs_you: true,
      ended_at: new Date().toISOString(),
      steps: [reached("verify", "failed", "Limit")],
    }),
  ];
  await openRun();

  fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));

  await waitFor(() =>
    expect(screen.getByRole("status").textContent).toBe(
      "Needs attention · dismissed",
    ),
  );
  expect(invoke).toHaveBeenCalledWith("automation_run_dismiss", {
    id: "run-1",
  });
  // Answered: there is nothing left to dismiss.
  expect(screen.queryByRole("button", { name: "Dismiss" })).toBeNull();
});

test("a run whose Automation was deleted says so and offers no Run again", async () => {
  runs = [
    run({
      status: "needs_attention",
      reason: "The agent reached its limit of 40 turns before finishing.",
      answer: "dismissed",
      automation_deleted: true,
      ended_at: new Date().toISOString(),
      steps: [reached("verify", "failed", "Limit")],
    }),
  ];
  await openRun();

  expect(screen.getByRole("status").textContent).toBe(
    "Needs attention · dismissed",
  );
  expect(screen.getByText("Its Automation was deleted.")).toBeTruthy();
  // Said under the header, not beside the status where it pushes the title out.
  expect(
    screen.getByText("Its Automation was deleted.").closest(".detail-header"),
  ).toBeNull();
  expect(screen.queryByRole("button", { name: "Run again" })).toBeNull();
});

test("a run in progress follows the Workspace as it goes, and Stop ends it needing attention", async () => {
  runs = [run({ steps: [reached("verify", "running")] })];
  const view = await openRun();
  expect(screen.getByRole("status").textContent).toBe("Running");
  expect(cards().slice(1, 3)).toEqual([
    "Run agent: Verifier, step 1 of 2, Running",
    "If: Ticket has tag verified, step 2 of 2, Waiting",
  ]);

  // The runner moves on; the page hears that the Workspace changed.
  runs = [
    run({
      steps: [
        reached("verify", "completed"),
        reached("passed", "completed"),
        reached("send-back", "running"),
      ],
    }),
  ];
  view.rerender(page(1));

  await screen.findByRole("button", { name: /^Change ticket: .*, Running$/ });
  // The path it did not take is settled, though the run is still going.
  expect(cards().slice(1, 4)).toEqual([
    "Run agent: Verifier, step 1 of 2, Completed",
    "If: Ticket has tag verified, step 2 of 2, Completed",
    "Notify me, Yes path, step 1 of 1, Not run",
  ]);

  fireEvent.click(screen.getByRole("button", { name: "Stop" }));

  await screen.findByRole("button", { name: "Run again" });
  expect(screen.getByRole("status").textContent).toBe("Needs attention");
  expect(invoke).toHaveBeenCalledWith("automation_run_stop", { id: "run-1" });
});

test("a running Automation says its Chat history is saving only once the save is slow", async () => {
  runs = [
    run({
      status: "running",
      steps: [reached("verify", "running")],
      chat_save: { kind: "waiting" },
    }),
  ];
  await openRun();
  // A save that settles quickly is never said.
  expect(screen.getByRole("status").textContent).toBe("Running");
  await waitFor(
    () =>
      expect(screen.getByRole("status").textContent).toBe(
        "Saving Chat history",
      ),
    { timeout: 3_000 },
  );
  expect(screen.getByRole("button", { name: "Stop" })).toBeTruthy();

  runs = [run({ status: "running", steps: [reached("verify", "running")] })];
  await waitFor(
    () => expect(screen.queryByText("Saving Chat history")).toBeNull(),
    { timeout: 2_500 },
  );
});

test("Saving Chat history uses the 300 ms waiting delay and clears immediately with no minimum display time", async () => {
  runs = [run({ status: "running", steps: [reached("verify", "running")] })];
  await openRun();

  vi.useFakeTimers();
  let state: "hidden" | "visible" = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => state);
  const reloadVisible = async () => {
    state = "hidden";
    act(() => void document.dispatchEvent(new Event("visibilitychange")));
    state = "visible";
    await act(async () => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
  };

  runs = [
    run({
      status: "running",
      steps: [reached("verify", "running")],
      chat_save: { kind: "waiting" },
    }),
  ];
  await reloadVisible();
  expect(screen.getByRole("status").textContent).toBe("Running");

  act(() => vi.advanceTimersByTime(299));
  expect(screen.getByRole("status").textContent).toBe("Running");

  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByRole("status").textContent).toBe("Saving Chat history");

  runs = [run({ status: "running", steps: [reached("verify", "running")] })];
  await reloadVisible();
  expect(screen.getByRole("status").textContent).toBe("Running");
  expect(screen.queryByText("Saving Chat history")).toBeNull();
});

test("a delayed Workspace read cannot put a finished run back in progress", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  const working = run({ steps: [reached("verify", "running")] });
  runs = [working];
  const view = await openRun();

  const delayed = deferred<AutomationRunDetail>();
  nextRunRead = delayed.promise;
  view.rerender(page(1));
  expect(nextRunRead).toBeUndefined();

  runs = [
    run({ status: "completed", steps: [reached("verify", "completed")] }),
  ];
  await act(async () => vi.advanceTimersByTimeAsync(1_000));
  expect(screen.getByRole("status").textContent).toBe("Completed");

  await act(async () => delayed.resolve(working));
  expect(screen.getByRole("status").textContent).toBe("Completed");
  expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
});

test("run reads pause while minimized and catch up once when shown", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  runs = [
    run({
      steps: [reached("verify", "running")],
      chat_save: { kind: "waiting" },
    }),
  ];
  const view = await openRun();
  const reads = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "automation_run_get")
      .length;
  const before = reads();

  const visibility = vi
    .spyOn(document, "visibilityState", "get")
    .mockReturnValue("hidden");
  act(() => void document.dispatchEvent(new Event("visibilitychange")));
  view.rerender(page(1));
  await act(async () => vi.advanceTimersByTimeAsync(2_000));
  expect(reads()).toBe(before);
  await waitFor(
    () =>
      expect(screen.getByRole("status").textContent).toBe(
        "Saving Chat history",
      ),
    { timeout: 3_000 },
  );

  runs = [run({ steps: [reached("verify", "running")] })];
  visibility.mockReturnValue("visible");
  await act(
    async () => void document.dispatchEvent(new Event("visibilitychange")),
  );
  expect(reads()).toBe(before + 1);
  await waitFor(
    () => expect(screen.getByRole("status").textContent).toBe("Running"),
    { timeout: 2_000 },
  );

  await act(async () => vi.advanceTimersByTimeAsync(1_000));
  expect(reads()).toBe(before + 2);
});

test("a running step says once, where a screen reader hears it, that it finished or failed", async () => {
  runs = [run({ steps: [reached("verify", "running")] })];
  const view = await openRun();
  const said = () => document.querySelector("[aria-live=polite].sr-only");
  expect(said()?.textContent).toBe("");
  const steps = screen.getByRole("application", { name: "Steps" });
  const card = within(steps).getByRole("button", { name: /^Run agent/ });
  card.focus();

  runs = [
    run({
      steps: [reached("verify", "completed"), reached("passed", "running")],
    }),
  ];
  view.rerender(page(1));
  await waitFor(() =>
    expect(said()?.textContent).toBe("Run agent: Verifier finished"),
  );
  // Focus stays where the person left it.
  expect(document.activeElement).toBe(card);

  runs = [
    run({
      status: "needs_attention",
      steps: [
        reached("verify", "completed"),
        reached("passed", "failed", "The ticket is gone."),
      ],
    }),
  ];
  view.rerender(page(2));
  await waitFor(() =>
    expect(said()?.textContent).toBe("If: Ticket has tag verified failed"),
  );
});

test("a run whose failed step had a failure path is Completed, with the step Failed, its reason, and the path it took", async () => {
  const handled = (path: Automation["steps"]) =>
    run({
      status: "completed",
      ended_at: new Date().toISOString(),
      definition: {
        name: VERIFY.name,
        trigger: VERIFY.trigger,
        conditions: [],
        steps: [{ ...VERIFY.steps[0]!, on_failure: path }, VERIFY.steps[1]!],
      },
      steps: [
        reached("verify", "failed", "The agent reached its limit of 1 turns."),
        ...path.map((step) => reached(step.id, "completed")),
      ],
    });
  const WENT_ON = "The failure path ran and the automation completed.";
  runs = [
    handled([
      { id: "say-so", kind: "notify", text: "Not verified", opens: "run" },
    ]),
  ];
  const view = await openRun();

  expect(screen.getByRole("status").textContent).toBe("Completed");
  const timeline = screen.getByRole("list", { name: "Steps reached" });
  const entries = within(timeline)
    .getAllByRole("listitem")
    .map((item) => within(item).getAllByRole("button")[0]!);
  expect(entries).toHaveLength(3);
  expect(entries[1]?.textContent).toMatch(/Verifier.*Failed/);
  expect(entries[2]?.textContent).toMatch(/Not verified.*Completed/);
  entries[1]?.focus();
  fireEvent.keyDown(entries[1]!, { key: "j" });
  expect(document.activeElement).toBe(entries[2]);
  fireEvent.click(entries[2]!);
  expect(entries[2]?.getAttribute("aria-current")).toBe("step");
  // Escape closes the timeline and leaves focus on the button that shows it.
  fireEvent.keyDown(entries[2]!, { key: "Escape" });
  expect(screen.queryByRole("list", { name: "Steps reached" })).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Show timeline" }),
  );
  // The failure path follows its step; the steps after the one that failed did
  // not run.
  expect(cards().slice(1)).toEqual([
    "Run agent: Verifier, step 1 of 2, Failed",
    "Notify me, Failure path, step 1 of 1, Completed",
    "If: Ticket has tag verified, step 2 of 2, Not run",
    "Notify me, Yes path, step 1 of 1, Not run",
    "Change ticket, No path, step 1 of 1, Not run",
  ]);
  fireEvent.click(
    screen.getByRole("button", { name: /^Run agent: Verifier, .*Failed$/ }),
  );
  const panel = screen.getByRole("complementary", { name: "Timeline" });
  expect(panel.textContent).toContain(
    "The agent reached its limit of 1 turns.",
  );
  expect(panel.textContent).toContain(WENT_ON);

  // A failure path with no steps handles the failure all the same.
  runs = [handled([])];
  view.rerender(page(1));
  await waitFor(() => expect(cards()).toHaveLength(5));
  expect(
    screen.getByRole("complementary", { name: "Timeline" }).textContent,
  ).toContain(WENT_ON);
});

// #387 3B4: it also says what the Chat is allowed once taken over.
const TAKE_OVER_WORDS =
  "Reply to take over. The run ends and this conversation moves to Chats. Codex uses your own approval settings.";
/** The line is set in two weights, so it is found by all of its words. */
const TAKE_OVER = (_: string, element: Element | null) =>
  !!element?.classList.contains("auto-handoff") &&
  element.textContent === TAKE_OVER_WORDS;
const failedRun = (owned: boolean) =>
  run({
    status: owned ? "needs_attention" : "taken_over",
    needs_you: owned,
    ended_at: new Date().toISOString(),
    steps: [{ ...reached("verify", "failed", "Limit"), chat_owned: owned }],
  });

test("the Chat of a step whose agent never started says it is empty instead of inviting a take-over", async () => {
  runs = [
    run({
      status: "needs_attention",
      needs_you: true,
      ended_at: new Date().toISOString(),
      steps: [
        {
          ...reached("verify", "failed", "The agent could not be started."),
          chat_id: "chat-never",
        },
      ],
    }),
  ];
  await openRun();

  fireEvent.click(screen.getByRole("button", { name: "Open Chat" }));

  expect(
    await screen.findByText("The agent never started, so this Chat is empty."),
  ).toBeTruthy();
  expect(screen.queryByText(TAKE_OVER)).toBeNull();
});

test("an undelivered automation prompt and a local note never offer takeover", async () => {
  runs = [
    run({
      status: "needs_attention",
      needs_you: true,
      ended_at: new Date().toISOString(),
      steps: [
        {
          ...reached("verify", "failed", "The harness could not start."),
          chat_id: "chat-never",
        },
      ],
    }),
  ];
  const openChat = chat.openChat.bind(chat);
  vi.spyOn(chat, "openChat").mockImplementation(async (...args) => {
    const opened = await openChat(...args);
    return {
      ...opened,
      chat: {
        ...opened.chat,
        has_composer: false,
        automation_ended_without_work: true,
      },
      earlier: true,
      items: [
        {
          id: "saved-prompt",
          at: new Date().toISOString(),
          kind: "user",
          text: "Unattended verification instructions",
          delivery: "set_aside",
          turn_id: null,
        },
        {
          id: "local-note",
          at: new Date().toISOString(),
          kind: "marker",
          reason: "note",
          message: "Stopped when its run step ended.",
          turn_id: null,
        },
      ],
    };
  });
  await openRun();
  fireEvent.click(screen.getByRole("button", { name: "Open Chat" }));

  expect(
    await screen.findByText(
      "The agent never started, so there is no agent work to take over.",
    ),
  ).toBeTruthy();
  expect(screen.queryByText(TAKE_OVER)).toBeNull();
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.getByText("Unattended verification instructions")).toBeTruthy();
});

test("a run's Chat that is still being read shows its title and says it is opening", async () => {
  runs = [failedRun(true)];
  await openRun();
  const reading = vi
    .spyOn(chat, "openChat")
    .mockReturnValue(new Promise(() => {}));

  fireEvent.click(screen.getByRole("button", { name: "Open Chat" }));

  expect(
    (await screen.findByRole("heading", { level: 2 })).textContent,
  ).toMatch(/^Verify on staging: T-\S+ /);
  expect(screen.getByText("Opening the Chat…")).toBeTruthy();
  reading.mockRestore();
});

test("a run's Chat opens in the page and says above the composer that replying takes it over", async () => {
  requestChat.mockClear();
  runs = [failedRun(true)];
  const view = await openRun();

  fireEvent.click(screen.getByRole("button", { name: "Open Chat" }));

  expect(await screen.findByText(TAKE_OVER)).toBeTruthy();
  expect(screen.getByRole("textbox")).toBeTruthy();
  expect(requestChat).not.toHaveBeenCalled();

  // The person replied: the Chat is theirs, and the line says where it came from.
  runs = [{ ...failedRun(false), status: "taken_over" }];
  await act(async () => view.rerender(page(1)));
  expect(screen.queryByText(TAKE_OVER)).toBeNull();
  expect(requestChat).toHaveBeenCalledExactlyOnceWith({
    kind: "open",
    chatId: "chat-1",
    retention: "active",
  });
  await act(async () => view.rerender(page(2)));
  expect(requestChat).toHaveBeenCalledTimes(1);
  await screen.findByRole("application", { name: "Steps" });
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.getByRole("status").textContent).toBe("Taken over");
});

test("a working run opens on its running step and counts the rounds still to come", async () => {
  const [agent] = VERIFY.steps;
  runs = [
    run({
      definition: {
        name: VERIFY.name,
        trigger: VERIFY.trigger,
        conditions: [],
        steps: [
          agent!,
          { ...agent!, id: "verify-2" },
          { ...agent!, id: "verify-3" },
        ],
      },
      steps: [reached("verify", "completed"), reached("verify-2", "running")],
    }),
  ];
  await openRun();

  const entry = within(screen.getByRole("list", { name: "Steps reached" }))
    .getAllByRole("button")
    .find((button) => button.textContent?.includes("Running"));
  expect(entry?.getAttribute("aria-current")).toBe("step");
  expect(entry?.textContent).toContain("2 of 3");
});

test("a run says a Project's own statuses by name", async () => {
  projects = [
    {
      id: "p1",
      name: "web-app",
      path: "C:\\code\\web-app",
      paths: ["C:\\code\\web-app"],
      statuses: ["Ready to publish", "Editing"].map((name) => ({
        id: `status-${name}`,
        name,
        kind: "In progress",
        color: "purple",
        default: false,
      })),
    },
  ];
  runs = [
    run({
      status: "completed",
      definition: {
        name: VERIFY.name,
        trigger: {
          kind: "status_changed",
          from: "In progress",
          to: "In progress",
          from_project_status: "status-Editing",
          to_project_status: "status-Ready to publish",
        },
        conditions: [],
        steps: [
          {
            id: "move",
            kind: "change_ticket",
            change: {
              action: "set_status",
              status: "In progress",
              project_status: "status-Editing",
            },
          },
        ],
      },
      steps: [reached("move", "completed")],
    }),
  ];
  await openRun();

  const reachedSteps = screen.getByRole("list", { name: "Steps reached" });
  expect(
    await within(reachedSteps).findByText("Moved to Ready to publish"),
  ).toBeTruthy();
  expect(within(reachedSteps).getByText("Set status to Editing")).toBeTruthy();
  const canvas = within(screen.getByRole("application", { name: "Steps" }));
  expect(canvas.getByText("From Editing")).toBeTruthy();
  expect(canvas.getByText("To Ready to publish")).toBeTruthy();
  expect(canvas.getByText("Set status to Editing")).toBeTruthy();
});

test("a step's run is made again from its ticket, not from the run", async () => {
  runs = [
    run({
      automation_id: "",
      status: "needs_attention",
      needs_you: true,
      ended_at: new Date().toISOString(),
    }),
  ];
  const openTicket = vi.fn();
  render(
    <ChatClientContext value={createMockChatClient()}>
      <TicketNavigation value={openTicket}>
        <RunView
          id="run-1"
          automationName="Iris"
          agents={[]}
          expanded={false}
          single={false}
          onExpand={() => {}}
          onReturn={() => {}}
          onClose={() => {}}
          onBack={() => {}}
          onOpenRun={() => {}}
          onRead={() => {}}
        />
      </TicketNavigation>
    </ChatClientContext>,
    { wrapper: TestReads },
  );
  fireEvent.click(await screen.findByRole("button", { name: "Open T-ZB7" }));
  expect(openTicket).toHaveBeenCalledWith("T-ZB7");
  expect(screen.queryByRole("button", { name: "Run again" })).toBeNull();
});
