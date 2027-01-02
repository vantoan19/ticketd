// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { ChatRequestsContext } from "@/features/chats/chat-contexts";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import type { StepState } from "@/lib/api/steps";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import { ticketFor } from "./open-ticket/parts/ticket-fixture";
import { StepCard } from "./StepCard";
import { useStepState } from "./step-state";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
});

const ticket = {
  ...ticketFor("T-KQ1"),
  place: {
    step: {
      name: "Needs Agent review",
      kind: "In progress",
      who: {
        kind: "agent",
        agent: "iris",
        starts: "by_hand",
        access: "check",
      },
    },
    visit: { id: "visit-1", since: "2027-01-02T00:00:00Z", came_with: null },
  },
} as ReturnType<typeof ticketFor>;

const iris = {
  id: "iris",
  name: "Iris",
  handle: "iris",
  handle_ambiguous: false,
  avatar: "cat",
  description: "Code reviewer",
  instructions: "",
  preferences: "",
  runs_with: { harness: "claude-code", model: null },
  advisers: [],
};

function answer(standing: StepState["standing"], more?: Partial<StepState>) {
  bridge.invoke.mockImplementation(async (command: string, args) => {
    if (command === "step_states")
      return [
        {
          reference: "T-KQ1",
          visit: "visit-1",
          agent: "iris",
          run: "run-1",
          chat_id: "chat-1",
          standing,
          check: false,
          own_work: [],
          ...more,
        },
      ];
    if (command === "agent_list") return [iris];
    if (command === "start_step") return { kind: "runs", run: "run-2" };
    if (command === "automation_run_dismiss") return null;
    if (command === "automation_run_stop") return {};
    return bridgeDefault(command, args);
  });
}

function Shown({
  ticket,
  active = true,
}: {
  ticket: ReturnType<typeof ticketFor>;
  active?: boolean;
}) {
  const step = useStepState(ticket, active);
  return step ? (
    <StepCard
      step={step}
      ticket={ticket}
      compact={false}
      active
      onActed={() => {}}
      select={() => {}}
    />
  ) : null;
}

const requestChat = vi.fn();
const show = (
  shown: ReturnType<typeof ticketFor> = ticket,
  active = true,
) =>
  render(
    <TestReads>
      <ChatClientContext value={createMockChatClient()}>
        <ChatRequestsContext
          value={{
            requestChat,
            openRequest: null,
            chatRequest: null,
            replaceWorkspace: () => {},
            workspaceGeneration: 0,
          }}
        >
          <SettingsNavigation value={() => {}}>
            <Shown ticket={shown} active={active} />
          </SettingsNavigation>
        </ChatRequestsContext>
      </ChatClientContext>
    </TestReads>,
  );

const calls = (command: string) =>
  bridge.invoke.mock.calls.filter(([name]) => name === command);

test("a stopped Agent says why and starts again for the same visit", async () => {
  answer({ kind: "stopped", text: "Claude Code closed." });
  show();
  expect(
    await screen.findByText(
      "Claude Code closed. The ticket stays at Needs Agent review.",
    ),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: /Open Chat/ })).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Start again" }));
  await waitFor(() => expect(calls("start_step")).toHaveLength(1));
  expect(calls("start_step")[0]![1]).toMatchObject({
    start: { reference: "T-KQ1", visit: "visit-1" },
  });
});

test("an Agent the person starts offers its Start", async () => {
  answer(
    { kind: "waits", reason: { kind: "you_start" } },
    { run: null, chat_id: null },
  );
  show();
  expect(
    await screen.findByRole("button", { name: "Start Iris" }),
  ).toBeTruthy();
  expect(screen.getByText("Iris starts when you start it.")).toBeTruthy();
});

test("work on another computer is named with the ticket and the computer", async () => {
  answer(
    {
      kind: "waits",
      reason: { kind: "work_missing", ticket: "T-52", computer: "Desk" },
    },
    { run: null, chat_id: null },
  );
  show();
  expect(
    await screen.findByText(
      "The fix of T-52 is on Desk. Push its branch, or start Iris there.",
    ),
  ).toBeTruthy();
});

test("a page being left keeps its card and reads nothing more", async () => {
  answer({ kind: "stopped", text: "Claude Code closed." });
  show(
    {
      ...ticket,
      step_state: {
        reference: "T-KQ1",
        visit: "visit-1",
        agent: "iris",
        run: "run-1",
        chat_id: "chat-1",
        standing: { kind: "stopped", text: "Claude Code closed." },
        check: false,
        own_work: [],
      },
    } as ReturnType<typeof ticketFor>,
    false,
  );
  expect(await screen.findByText(/Claude Code closed\./)).toBeTruthy();
  expect(calls("step_states")).toHaveLength(0);
});

test("an answer for an earlier visit of the step shows nothing", async () => {
  answer({ kind: "stopped", text: "Claude Code closed." }, { visit: "old" });
  show();
  await waitFor(() => expect(calls("step_states")).toHaveLength(1));
  expect(screen.queryByRole("button")).toBeNull();
});

test("an app a person drives opens its Chat beside the ticket", async () => {
  answer(
    { kind: "waits", reason: { kind: "you_start" } },
    { run: null, chat_id: null },
  );
  const answers = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args) =>
    command === "start_step"
      ? { kind: "yours_to_drive", agent: "iris", chat_id: "chat-2" }
      : answers(command, args),
  );
  show();
  await userEvent.click(
    await screen.findByRole("button", { name: "Start Iris" }),
  );
  await waitFor(() =>
    expect(requestChat).toHaveBeenCalledWith(
      expect.objectContaining({
        kind: "open",
        chatId: "chat-2",
        beside: true,
      }),
    ),
  );
});

test("who checks this one ticket is the person's to pick, never its author", async () => {
  answer(
    { kind: "waits", reason: { kind: "own_work" } },
    { run: null, chat_id: null, check: true, own_work: ["folio"] },
  );
  const answers = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args) =>
    command === "agent_list"
      ? [
          iris,
          { ...iris, id: "folio", name: "Folio", handle: "folio" },
          { ...iris, id: "rae", name: "Rae", handle: "rae" },
        ]
      : answers(command, args),
  );
  show();
  expect(
    await screen.findByText("Iris made this change, so it can’t check it."),
  ).toBeTruthy();
  await userEvent.click(
    screen.getByRole("button", { name: "Choose another Agent" }),
  );
  expect(screen.queryByRole("menuitem", { name: /Folio/ })).toBeNull();
  expect(screen.queryByRole("menuitem", { name: /Iris/ })).toBeNull();
  await userEvent.click(screen.getByRole("menuitem", { name: /Rae/ }));
  await waitFor(() => expect(calls("start_step")).toHaveLength(1));
  expect(calls("start_step")[0]![1]).toMatchObject({
    start: { visit: "visit-1", agent: "rae" },
  });
});

test("a missing app is named with what helps, and a folder without Git is said", async () => {
  answer(
    { kind: "waits", reason: { kind: "app_missing", app: "claude-code" } },
    { run: null, chat_id: null, unchecked: true },
  );
  show();
  expect(
    await screen.findByText(
      "Claude Code isn’t set up on this computer, so Iris can’t start. This folder has no Git, so ticketd can’t tell whether files change.",
    ),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Set up Claude Code" }),
  ).toBeTruthy();
});

test("another computer that has gone quiet is named, with Start", async () => {
  answer({
    kind: "working_elsewhere",
    computer: "Desk",
    since: "2027-01-01T14:10:00Z",
    no_news: true,
  });
  show();

  expect(
    await screen.findByText(/^No news from Desk since .+\.$/),
  ).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Start Iris" }));
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith(
      "start_step",
      expect.objectContaining({
        start: { reference: "T-KQ1", visit: "visit-1" },
      }),
    ),
  );
});

test("a ticket moved on two computers says so and offers no Start", async () => {
  answer({ kind: "waits", reason: { kind: "moved_twice" } });
  show();

  expect(
    await screen.findByText(
      /moved on two computers\. Choose which move counts/,
    ),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Start/ })).toBeNull();
});

const automatic = {
  ...ticket,
  place: {
    ...ticket.place!,
    step: {
      ...ticket.place!.step,
      who: {
        kind: "agent",
        agent: "iris",
        starts: "by_itself",
        access: "check",
      },
    },
  },
} as ReturnType<typeof ticketFor>;

test("a ticket that was already at a step that starts by itself says so", async () => {
  answer(
    { kind: "waits", reason: { kind: "you_start" } },
    { run: null, chat_id: null },
  );
  show(automatic);
  expect(
    await screen.findByText(
      "Iris starts by itself on tickets that arrive at Needs Agent review. This one was already here.",
    ),
  ).toBeTruthy();
});

test("a start behind open blockers offers to stop it, not to undo a move", async () => {
  answer({ kind: "in_line", behind: "blockers" }, { chat_id: null });
  show(automatic);
  expect(
    await screen.findByText("Iris starts when the blockers are done."),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "Don’t start" }));
  await waitFor(() => expect(calls("automation_run_stop")).toHaveLength(1));
});

test("a start in line says how many Agents are at work and can be yours now", async () => {
  answer(
    { kind: "in_line", behind: "places", holders: ["Folio", "Nightly sweep"] },
    { chat_id: null },
  );
  show(automatic);
  expect(
    await screen.findByText(
      "2 Agents are at work on this computer. Iris starts when one of them is done.",
    ),
  ).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Start Iris now" }));
  await waitFor(() => expect(calls("start_step")).toHaveLength(1));
});

test("an Agent that starts again at whoever has the ticket is shown with its Undo", async () => {
  answer({ kind: "in_line", behind: "undo" }, { chat_id: null });
  show({
    ...ticket,
    place: {
      ...ticket.place!,
      step: { ...ticket.place!.step, who: { kind: "holder" } },
    },
  } as ReturnType<typeof ticketFor>);
  expect(await screen.findByRole("button", { name: "Undo" })).toBeTruthy();
});

test("a canceled blocker of a ticket that waits is named, with no Agent", async () => {
  answer(
    {
      kind: "waits",
      reason: { kind: "blocker_ended", tickets: ["T-52"] },
    },
    { agent: null, run: null, chat_id: null },
  );
  const waits = {
    ...ticket,
    place: {
      ...ticket.place!,
      step: {
        ...ticket.place!.step,
        name: "Waiting for fix",
        who: { kind: "nobody" as const },
      },
    },
  };
  const select = vi.fn();
  function Waiting() {
    const step = useStepState(waits, true);
    return step ? (
      <StepCard
        step={step}
        ticket={waits}
        compact={false}
        active
        onActed={() => {}}
        select={select}
      />
    ) : null;
  }
  render(
    <TestReads>
      <ChatClientContext value={createMockChatClient()}>
        <Waiting />
      </ChatClientContext>
    </TestReads>,
  );
  expect(
    await screen.findByText(
      "T-52 was closed without being Done, so this ticket keeps waiting. Remove it as a blocker, or move this ticket yourself.",
    ),
  ).toBeTruthy();
  expect(screen.getByText("Waiting for fix")).toBeTruthy();
  expect(screen.queryByText("The Agent")).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "Open T-52" }));
  expect(select).toHaveBeenCalledWith("T-52");
});

test("a working Agent is stopped from its card, by keyboard too", async () => {
  answer({ kind: "working", since: "2027-01-02T00:00:00Z", driven: false });
  show();
  const stop = await screen.findByRole("button", { name: "Stop" });
  stop.focus();
  await userEvent.keyboard("{Enter}");
  await waitFor(() => expect(calls("automation_run_stop")).toHaveLength(1));
  expect(calls("automation_run_stop")[0]![1]).toMatchObject({
    id: "run-1",
  });
});

test("an Agent you stopped says so and starts again, not as working", async () => {
  answer({ kind: "waits", reason: { kind: "you_stopped" } });
  show();
  expect(await screen.findByText("You stopped Iris.")).toBeTruthy();
  expect(screen.queryByText("Working")).toBeNull();
  expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
  expect(screen.getByRole("button", { name: /Open Chat/ })).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Start again" }));
  await waitFor(() => expect(calls("start_step")).toHaveLength(1));
});

test("a Chat you write in is yours: no Working and no Stop", async () => {
  answer({ kind: "working", since: "2027-01-02T00:00:00Z", driven: true });
  show();
  expect(await screen.findByText("You are writing with Iris.")).toBeTruthy();
  expect(screen.getByText("With you")).toBeTruthy();
  expect(screen.queryByText("Working")).toBeNull();
  expect(screen.queryByRole("button", { name: "Stop" })).toBeNull();
  expect(screen.getByRole("button", { name: "Start again" })).toBeTruthy();
});
