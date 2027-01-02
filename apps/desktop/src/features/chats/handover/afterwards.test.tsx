// @vitest-environment jsdom
import type { ContextType } from "react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { ChatsView } from "@/features/chats/ChatsView";
import { ChatProvider } from "@/features/chats/ChatProvider";
import {
  ChatClientContext,
  type ChatClient,
  type HarnessSnapshot,
  type TranscriptItem,
} from "@/features/chats/client";
import { handoverSituation } from "./situations";
import type { HandoverState } from "@/features/chats/handover/state";
import { ResumeDialog } from "@/features/chats/dialogs";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { StatusLineRegion } from "@/components/ui/status-line";
import { formatTime } from "@/lib/format";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { TestReads } from "@/lib/workspace-reads/testing";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string) =>
    command === "workspace_change_token" ? 1 : [],
}));
Element.prototype.scrollIntoView = () => {};
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Object.defineProperty(window, "matchMedia", {
  value: () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }),
});
afterEach(() => {
  cleanup();
  localStorage.clear();
});

const CODEX = { id: "codex", name: "Codex" };
const party = (id: string, name: string) => ({
  agent: { id, name },
  harness: CODEX,
});
const BUILDER = party("mock-builder", "Builder");

async function open(
  chat: Partial<Parameters<typeof chatState>[0]> = {},
  {
    items = [],
    client = {},
    goToSettings,
    harnesses,
  }: {
    items?: TranscriptItem[];
    client?: Partial<ChatClient>;
    goToSettings?: ContextType<typeof SettingsNavigation>;
    harnesses?: NonNullable<
      Parameters<typeof createMockChatClient>[0]
    >["harnesses"];
  } = {},
) {
  const mock = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry", ...chat }), items }],
    ...(harnesses === undefined ? {} : { harnesses }),
  });
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ChatClientContext value={{ ...mock, ...client }}>
        <ChatProvider>
          <StatusLineRegion>
            <SettingsNavigation value={goToSettings ?? null}>
              <ChatsView />
            </SettingsNavigation>
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: /^Retry/ }));
  await screen.findByRole("heading", { name: "Retry" });
  return { user, mock };
}

test("a held message is sent once, by hand, to whoever is responsible now", async () => {
  const sendHeld = vi.fn(async () => {});
  const { user } = await open(
    {
      agent_name: "Reviewer",
      held: [
        {
          id: "q1",
          text: "Publish the branch.",
          editing: false,
          to: BUILDER,
          kind: "message",
        },
      ],
    },
    { client: { sendHeld } },
  );
  await user.click(
    screen.getByRole("button", { name: "1 message for Builder is on hold" }),
  );
  await user.click(
    screen.getByRole("button", {
      name: "Send “Publish the branch.” to Reviewer",
    }),
  );
  expect(sendHeld).toHaveBeenCalledTimes(1);
  expect(sendHeld).toHaveBeenCalledWith(
    expect.objectContaining({ chat_id: "c1", message_id: "q1" }),
  );
  // The button leaves with its row, so the next key goes into the message box.
  expect(document.activeElement).toBe(screen.getByRole("textbox"));
});

test.each(["queued", "held"] as const)(
  "a %s Design message can be removed from Chat and is edited in the Design",
  async (phase) => {
    const text = "Move the checkout button.";
    const design = {
      id: "design-request",
      text,
      editing: false,
      from_design: true,
    };
    const { user } = await open({
      agent_name: "Reviewer",
      ...(phase === "queued"
        ? {
            handover: handoverSituation("runs-on", { behind: [design.id] }),
            queue: [{ ...design, refused_steer: null }],
          }
        : {
            held: [
              {
                ...design,
                to: BUILDER,
                kind: "message",
                cannot_send: "Send it from the Design.",
              },
            ],
          }),
    });
    if (phase === "held") {
      await user.click(
        screen.getByRole("button", {
          name: "1 message for Builder is on hold",
        }),
      );
      expect(screen.getByText("Send it from the Design.")).toBeTruthy();
      expect(
        screen.getByRole<HTMLButtonElement>("button", {
          name: `Send “${text}” to Reviewer`,
        }).disabled,
      ).toBe(true);
    }
    expect(
      await screen.findByRole("button", { name: `Remove “${text}”` }),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: `Edit “${text}”` })).toBeNull();
  },
);

const FILE_WITH_TEXT = {
  id: "receipt",
  name: "receipt.txt",
  media_type: "text/plain",
};
const FILE_ALONE = {
  id: "log",
  name: "bank.log",
  media_type: "text/plain",
};

test("held messages keep queue order, original recipients and files when one is released", async () => {
  const sendHeld = vi.fn<NonNullable<ChatClient["sendHeld"]>>(async (input) => {
    await mock.sendHeld?.(input);
  });
  const { user, mock } = await open(
    {
      agent_name: "Reviewer",
      held: [
        {
          id: "q1",
          text: "Publish the branch.",
          attachments: [FILE_WITH_TEXT],
          editing: false,
          to: BUILDER,
          kind: "message",
        },
        {
          id: "q2",
          text: "Inspect the receipt.",
          editing: false,
          to: party("security", "Security Expert"),
          kind: "message",
        },
        {
          id: "q3",
          text: "Update the rules.",
          editing: false,
          to: BUILDER,
          kind: "message",
        },
        {
          id: "q4",
          text: "",
          attachments: [FILE_ALONE],
          editing: false,
          to: party("other-builder", "Builder"),
          kind: "message",
        },
      ],
    },
    { client: { sendHeld } },
  );

  const held = () => screen.getAllByRole("region", { name: /^Held for / });
  expect(held().map((one) => one.getAttribute("aria-label"))).toEqual([
    "Held for Builder",
    "Held for Security Expert",
    "Held for Builder",
    "Held for Builder",
  ]);
  for (const group of held())
    await user.click(within(group).getByRole("button"));
  expect(within(held()[0]!).getByText("Publish the branch.")).toBeTruthy();
  expect(within(held()[0]!).getByText(FILE_WITH_TEXT.name)).toBeTruthy();
  expect(within(held()[1]!).getByText("Inspect the receipt.")).toBeTruthy();
  expect(within(held()[2]!).getByText("Update the rules.")).toBeTruthy();
  expect(within(held()[3]!).getByText(FILE_ALONE.name)).toBeTruthy();

  await user.click(
    screen.getByRole("button", { name: "Send “bank.log” to Reviewer" }),
  );
  expect(sendHeld).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({ chat_id: "c1", message_id: "q4" }),
  );
  await waitFor(() => expect(held()).toHaveLength(3));
  expect(within(held()[0]!).getByText("Publish the branch.")).toBeTruthy();
  expect(within(held()[1]!).getByText("Inspect the receipt.")).toBeTruthy();
  expect(within(held()[2]!).getByText("Update the rules.")).toBeTruthy();
});

test("a reply the next Agent may not read is read by the person only, and stays until closed", async () => {
  const { user } = await open({
    agent_name: "Reviewer",
    waiting_replies: [
      {
        advice_id: "reply",
        adviser_name: "Security Expert",
        asked_by: "Builder",
        standing: { kind: "withheld", reason: "Reviewer may not ask." },
      },
    ],
  });
  expect(screen.getByText("Reviewer may not read it.")).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "Read it" }));
  const reply = await screen.findByRole("region", {
    name: "Private reply from Security Expert",
  });
  expect(reply.textContent).toContain("A retry can charge twice");
  await user.click(screen.getByRole("button", { name: "Close the reply" }));
  expect(
    screen.queryByRole("region", {
      name: "Private reply from Security Expert",
    }),
  ).toBeNull();
});

test("a handoff that was set aside leaves its mark and the words", async () => {
  const at = "2027-01-01T10:48:00Z";
  await open(
    {},
    {
      items: [
        {
          kind: "user",
          id: "m1",
          at,
          text: "Check for duplicate charges.",
          delivery: "set_aside",
          handoff: { to: party("mock-reviewer", "Reviewer"), set_aside: true },
        },
      ],
    },
  );
  const divider = screen.getByRole("separator", {
    name: `Handoff to Reviewer set aside. It may have arrived ${formatTime(new Date(at))}`,
  });
  expect(divider.textContent).toContain(
    "Handoff to Reviewer set aside. It may have arrived",
  );
  expect(screen.getByText("Check for duplicate charges.")).toBeTruthy();
  expect(screen.queryByText("Not confirmed · set aside")).toBeNull();
});
test("a handoff divider names the handoff, both Harnesses and the local time", async () => {
  const at = "2027-01-01T10:48:00Z";
  await open(
    {},
    {
      items: [
        {
          kind: "handover",
          id: "handover:cross-harness",
          handover_id: "cross-harness",
          at,
          from: BUILDER,
          to: {
            ...party("mock-reviewer", "Reviewer"),
            harness: { id: "claude-code", name: "Claude Code" },
          },
          parts: 0,
        },
      ],
    },
  );

  expect(
    screen.getByRole("separator", {
      name: `Builder (Codex) handed off to Reviewer (Claude Code) ${formatTime(new Date(at))}`,
    }),
  ).toBeTruthy();
});

test("an Automation's Chat offers neither an Agent nor another Harness", async () => {
  const blocker = { code: "automation", sentence: "An Automation's Chat." };
  const mock = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const handoverChoices = vi.fn(async (chatId: string) => {
    const choices = await mock.handoverChoices!(chatId);
    return {
      ...choices,
      agents: choices.agents.map((one) => ({ ...one, blocker })),
      harnesses: choices.harnesses.map((one) => ({ ...one, blocker })),
    };
  });
  await open({}, { client: { handoverChoices } });
  // By keyboard, as handoff.test.tsx opens its menu. A Chat that is still
  // arriving takes the cursor, which closes a menu: open it again then.
  await waitFor(() => {
    if (!screen.queryByRole("menu"))
      fireEvent.keyDown(screen.getByRole("button", { name: "Chat actions" }), {
        key: "Enter",
      });
    expect(handoverChoices).toHaveBeenCalled();
    expect(screen.getByRole("menuitem", { name: "Rename…" })).toBeTruthy();
  });
  // Not before the choices have been answered, or the rows are only not there yet.
  await handoverChoices.mock.results[0]!.value;
  await waitFor(() =>
    expect(
      screen.queryByRole("menuitem", {
        name: /Hand off to Agent|Switch Harness/,
      }),
    ).toBeNull(),
  );
  expect(screen.getByRole("menuitem", { name: "Rename…" })).toBeTruthy();
});

test("a fresh session of a handed over Chat offers only what came since", () => {
  render(
    <ResumeDialog
      open
      onOpenChange={() => {}}
      harness="Codex"
      messageCount={40}
      sinceHandover={3}
      onResume={async () => {}}
      onPickMessages={() => {}}
    />,
  );
  expect(
    screen.getByRole("radio", { name: /Text since the handoff/ }),
  ).toBeTruthy();
  expect(screen.getByText("3 messages since then")).toBeTruthy();
  expect(screen.queryByText(/whole conversation/)).toBeNull();
});

const WAITING_HANDOFF = {
  id: "handoff-1",
  from: BUILDER,
  to: party("mock-reviewer", "Reviewer"),
  phase: "waiting",
  timing: "stop",
  running: false,
  outstanding: [],
  message: "Check for duplicate charges.",
  files: [],
  behind: [],
  since: "2027-01-01T10:48:00Z",
} satisfies HandoverState;

test("waiting messages show their original recipients and files in queue order", async () => {
  const { user } = await open(
    {
      handover: WAITING_HANDOFF,
      queue: [
        {
          id: "q1",
          text: "Publish the branch.",
          attachments: [FILE_WITH_TEXT],
        },
        { id: "q2", text: "", attachments: [FILE_ALONE] },
        { id: "q3", text: "Update the rules." },
      ],
    },
    {
      client: {
        agents: async () => ({
          choices: [],
          answering: { id: "mock-builder", name: "Builder", handle: "builder" },
          inputs: [
            {
              message_id: "q2",
              agent_id: "security",
              agent_name: "Security Expert",
            },
          ],
        }),
      },
    },
  );

  expect(
    await screen.findByRole("region", { name: "Held for Security Expert" }),
  ).toBeTruthy();
  const held = screen.getAllByRole("region", { name: /^Held for / });
  expect(held.map((one) => one.getAttribute("aria-label"))).toEqual([
    "Held for Builder",
    "Held for Security Expert",
    "Held for Builder",
  ]);
  for (const group of held) await user.click(within(group).getByRole("button"));
  expect(within(held[0]!).getByText("Publish the branch.")).toBeTruthy();
  expect(within(held[0]!).getByText(FILE_WITH_TEXT.name)).toBeTruthy();
  expect(within(held[1]!).getByText(FILE_ALONE.name)).toBeTruthy();
  expect(within(held[2]!).getByText("Update the rules.")).toBeTruthy();
});

test("a private reply arriving while a handoff waits is announced without identifying the sender", async () => {
  const handover: HandoverState = {
    ...WAITING_HANDOFF,
    timing: "after_turn",
    running: true,
  };
  const readWaitingReply = vi.fn(async () => "A retry can charge twice");
  const { mock } = await open({ handover }, { client: { readWaitingReply } });
  const notice = "A private reply is waiting.";
  const composer = await screen.findByRole("textbox");
  composer.focus();
  const hiddenStatuses = screen
    .getAllByRole("status")
    .filter((status) => status.classList.contains("sr-only"));
  expect(hiddenStatuses.length).toBeGreaterThan(0);
  expect(screen.queryByText(notice)).toBeNull();

  act(() =>
    mock.patch("c1", {
      handover: {
        ...handover,
        replies: [
          {
            advice_id: "reply",
            adviser_name: "Security Expert",
            asked_by: "Builder",
            standing: { kind: "held" },
          },
        ],
      },
    }),
  );

  const announcement = (await screen.findByText(notice)).closest(
    '[role="status"]',
  );
  expect(hiddenStatuses).toContain(announcement);
  expect(announcement?.classList.contains("sr-only")).toBe(false);
  expect(announcement?.textContent).toBe(notice);
  expect(document.activeElement).toBe(composer);
  expect(
    screen.queryByText(/Security Expert|A retry can charge twice/),
  ).toBeNull();
  expect(screen.queryByRole("button", { name: "Read it" })).toBeNull();
  expect(readWaitingReply).not.toHaveBeenCalled();

  act(() => mock.patch("c1", { handover: undefined }));
  await waitFor(() => expect(screen.queryByText(notice)).toBeNull());
  expect(announcement?.classList.contains("sr-only")).toBe(true);
  expect(document.activeElement).toBe(composer);
});

test("Start sends the displayed wait revision and ignores a second click in flight", async () => {
  const pending = new Promise<void>(() => {});
  const startHandover = vi.fn(() => pending);
  const waits = {
    why: "changed" as const,
    sentence: "The Chat's linked records changed since you sent this.",
    revision: "linked-records-reviewed",
  };
  const { user } = await open(
    { handover: { ...WAITING_HANDOFF, waits } },
    { client: { startHandover } },
  );

  expect(screen.getByText(waits.sentence)).toBeTruthy();
  const start = screen.getByRole("button", { name: "Start Reviewer" });
  await user.click(start);
  await user.click(start);

  expect(startHandover.mock.calls).toEqual([
    [WAITING_HANDOFF.id, waits.revision],
  ]);
});

test("reviewing a changed account offers Edit and preserves the waiting message", async () => {
  const notice =
    "Edit the message to review the account and choose access again.";
  const takeBackHandover = vi.fn(async () => ({
    chat_id: "c1",
    text: WAITING_HANDOFF.message,
    to: { agent_id: "mock-reviewer" },
    attachments: [],
    left_out: [],
    edits: [],
  }));
  const { user } = await open(
    {
      handover: {
        ...WAITING_HANDOFF,
        phase: "review",
        waits: {
          why: "account_review",
          sentence: notice,
          revision: "review-login",
        },
      },
    },
    { client: { takeBackHandover } },
  );

  expect(screen.getByText(notice)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Start Reviewer" })).toBeNull();
  await user.click(
    screen.getByRole("button", { name: "Edit in the message box" }),
  );
  expect(takeBackHandover).toHaveBeenCalledExactlyOnceWith(WAITING_HANDOFF.id);
  await waitFor(() =>
    expect(screen.getByRole("textbox").textContent).toContain(
      WAITING_HANDOFF.message,
    ),
  );
});

test("an unconfirmed exit leaves the message editable and removable", async () => {
  const checkHandover = vi.fn(async () => ({ outstanding: [] }));
  const startHandover = vi.fn(async () => {});
  const { user } = await open(
    {
      handover: {
        ...WAITING_HANDOFF,
        outstanding: [
          {
            id: "program",
            kind: "program",
            title: "The program running this Chat",
            stoppable: false,
            stopping: false,
          },
        ],
      },
    },
    { client: { checkHandover, startHandover } },
  );

  expect(
    screen.getByText("ticketd can’t tell whether Builder’s work has ended"),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Edit in the message box" }),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Remove. Builder stays" }),
  ).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "Check again" }));
  expect(checkHandover).toHaveBeenCalledWith("c1");
  expect(startHandover).not.toHaveBeenCalled();
});

test.each([
  { id: "claude-code", name: "Claude Code" },
  { id: "antigravity", name: "Antigravity" },
])(
  "signing in from Settings exposes deliberate Start for $name",
  async (harness) => {
    const startHandover = vi.fn(async () => {});
    const goToSettings = vi.fn();
    let pushSnapshot: ((snapshot: HarnessSnapshot) => void) | undefined;
    const { user } = await open(
      {
        handover: {
          ...WAITING_HANDOFF,
          timing: "after_turn",
          to: { agent: { id: "mock-reviewer", name: "Reviewer" }, harness },
          outstanding: [],
          waits: { why: "sign_in", revision: "sign-in-reviewed" },
        },
      },
      {
        goToSettings,
        harnesses: [{ ...harness, status: "not_signed_in" }],
        client: {
          startHandover,
          onHarnessSnapshot: (listener) => {
            pushSnapshot = listener;
            return () => {
              pushSnapshot = undefined;
            };
          },
        },
      },
    );
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(goToSettings).toHaveBeenCalled();
    act(() =>
      pushSnapshot?.({
        seq: 100,
        target_seq: 100,
        harness_id: harness.id,
        status: {
          ...harness,
          status: "ready",
          usable: true,
          supports_usage: false,
          path: "/bin/example",
        },
        usage: null,
        catalog: { options: null, error: null, stale: false, version: null },
        paused: false,
        removed: false,
      }),
    );
    expect(startHandover).not.toHaveBeenCalled();
    await user.click(
      await screen.findByRole(
        "button",
        { name: "Start Reviewer" },
        { timeout: 2000 },
      ),
    );
    expect(startHandover).toHaveBeenCalledWith(
      WAITING_HANDOFF.id,
      "sign-in-reviewed",
    );
  },
);

test("the first message retains the access list recorded at Send", async () => {
  const reviewer = party("mock-reviewer", "Reviewer");
  const reply = {
    sections: [{ id: "guide", label: "Workflow guide", text: "Write a test." }],
    access: {
      folder: { path: "/tmp/synthetic", available: true, worktree: null },
      records: [
        {
          kind: "plan" as const,
          id: "plan",
          title: "Omitted plan",
          reference: null,
        },
      ],
      terminals: [
        {
          id: "term",
          title: "Planning terminal",
          shell_name: "sh",
          running: true,
        },
      ],
      services: [],
      unknown: [],
    },
  };
  const handoverSent = vi.fn(async () => reply);
  const { user } = await open(
    {},
    {
      client: { handoverSent },
      items: [
        {
          kind: "handover",
          id: "handover:handoff-1",
          handover_id: "handoff-1",
          at: "2027-01-01T10:48:00Z",
          from: BUILDER,
          to: reviewer,
          parts: 1,
        },
        {
          kind: "user",
          id: "m1",
          at: "2027-01-01T10:48:01Z",
          text: "Check for duplicate charges.",
          delivery: "delivered",
        },
      ],
    },
  );

  await user.click(
    screen.getByRole("button", { name: "1 thing sent with this" }),
  );
  const access = await screen.findByRole(
    "region",
    { name: "Access when approved" },
    { timeout: 2000 },
  );
  expect(access.textContent).toContain("Omitted plan");
  expect(access.textContent).toContain("Planning terminal");
  expect(screen.getByText("Write a test.")).toBeTruthy();
  expect(handoverSent).toHaveBeenCalledWith("handoff-1");
});
