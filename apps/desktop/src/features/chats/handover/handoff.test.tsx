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
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import {
  showBeside,
  takeWithWords,
} from "@/features/artifacts/design/comments/beside";
import { draftOf } from "@/features/chats/drafts";
import { ChatsView } from "@/features/chats/ChatsView";
import { ChatProvider } from "@/features/chats/ChatProvider";
import {
  ChatClientContext,
  ChatError,
  type ChatClient,
  type LinkedRecord,
  type TranscriptItem,
} from "@/features/chats/client";
import { designWaiting } from "@/lib/api/design-waiting";
import { addQuote, clearQuotes } from "@/features/chats/quotes";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { notifyOwnerTerminalsChanged } from "@/features/tabs/terminal/use-owner-terminals";
import { StatusLineRegion } from "@/components/ui/status-line";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { handoverSituation, SITUATION_PARTIES } from "./situations";
import type { HandoverOutstanding, HandoverState } from "./state";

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

const BUILDER = { id: "mock-builder", name: "Builder", handle: "builder" };
const GUEST = {
  id: "security",
  name: "Security Expert",
  handle: "security",
};
const WORDS = "Check the retry for duplicate charges.";

/** A Chat on screen, with a Turn at work when `working`. */
async function open({
  working = false,
  guest = false,
  handover,
  question,
  links = [],
  send,
  preview,
  beforeStopWork,
  refreshHarnessTarget,
  sameHarnessRecipients = false,
}: {
  working?: boolean;
  guest?: boolean;
  handover?: HandoverState;
  question?: TranscriptItem;
  links?: LinkedRecord[];
  send?: ChatClient["sendHandover"];
  preview?: ChatClient["previewHandover"];
  beforeStopWork?: Promise<void>;
  refreshHarnessTarget?: ChatClient["refreshHarnessTarget"];
  sameHarnessRecipients?: boolean;
} = {}) {
  const plain = Boolean(handover && !handover.from.agent);
  const mock = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c1",
          title: "Retry",
          links,
          handover,
          activity: question
            ? "waiting"
            : guest || (working && handover)
              ? "working"
              : "idle",
          ...(guest && { agent_name: BUILDER.name }),
        }),
        ...(question && { items: [question] }),
        ...(guest && {
          items: [
            {
              id: "guest-question",
              kind: "user",
              delivery: "delivered",
              at: "2027-01-01T10:48:00Z",
              text: "Please check whether this retry can charge twice.",
            },
          ],
        }),
      },
    ],
  });
  if (working && !handover) await mock.send("c1", "Make the retry safe.", []);
  const addLink = vi.fn(mock.addLink);
  const sendHandover = vi.fn(send ?? mock.sendHandover!);
  const ordinary = vi.fn(mock.send);
  const stopWork = vi.fn(async (chatId: string, workId: string) => {
    await beforeStopWork;
    return mock.stopHandoverWork!(chatId, workId);
  });
  const stop = vi.fn(mock.stop);
  const takeOverNow = vi.fn(mock.takeOverNow!);
  const cancelHandover = vi.fn(mock.cancelHandover!);
  const client: ChatClient = {
    ...mock,
    send: ordinary,
    addLink,
    sendHandover,
    stopHandoverWork: stopWork,
    stop,
    takeOverNow,
    cancelHandover,
    ...(preview && { previewHandover: preview }),
    ...(refreshHarnessTarget && { refreshHarnessTarget }),
    ...(sameHarnessRecipients && {
      handoverChoices: async (chatId) => {
        const choices = await mock.handoverChoices!(chatId);
        return {
          ...choices,
          agents: choices.agents.map((choice) =>
            choice.to.agent?.id === "mock-security"
              ? {
                  ...choice,
                  to: {
                    ...choice.to,
                    harness: choices.from.harness,
                    permission: choices.from.permission,
                  },
                }
              : choice,
          ),
        };
      },
    }),
    // The composer names who answers only with something to preview.
    previewContext: async () => [],
    agents: async () => ({
      choices: plain ? [] : [BUILDER, ...(guest ? [GUEST] : [])],
      inputs: guest
        ? [
            {
              message_id: "guest-question",
              agent_id: GUEST.id,
              agent_name: GUEST.name,
            },
          ]
        : [],
      // The Agent who answers here, whom a handoff leaves.
      answering: plain ? null : BUILDER,
    }),
  };
  render(
    <TestReads signal={fakeChangeSignal()}>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: /^Retry/ }));
  await screen.findByRole("heading", { name: "Retry" });
  // Settled once the composer names who answers; earlier words would be lost.
  if (!plain && !question)
    await screen.findByRole("button", { name: /Choose an Agent/ });
  const box = () => screen.getByRole<HTMLTextAreaElement>("textbox");
  // As the other Chat tests write: typing key by key does not reach this box.
  const write = (text: string) =>
    fireEvent.change(box(), { target: { value: text } });
  const enter = () => fireEvent.keyDown(box(), { key: "Enter" });
  /** Through the recipient menu, as a person using the keyboard would. */
  const pickAgent = async (name: RegExp) => {
    // A Chat that is still arriving takes the cursor, which closes a menu.
    await waitFor(() => {
      if (!screen.queryByRole("menu"))
        fireEvent.keyDown(
          screen.getByRole("button", { name: /Choose an Agent/ }),
          { key: "Enter" },
        );
      expect(screen.getByRole("menu").textContent).toContain(
        "Hand off to Agent",
      );
    });
    fireEvent.keyDown(
      screen.getByRole("menuitem", { name: /Hand off to Agent/ }),
      { key: "ArrowRight" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name }));
    // The menu gives the cursor back before the box takes it: type after that.
    await waitFor(() => expect(document.activeElement).toBe(box()));
  };
  const draft = draftOf(client, "c1");
  return {
    user,
    box,
    write,
    enter,
    pickAgent,
    pickReviewer: () => pickAgent(/^Reviewer/),
    addLink,
    sendHandover,
    ordinary,
    stopWork,
    stop,
    takeOverNow,
    cancelHandover,
    draft,
  };
}

// Preserve real tab order without making jsdom's traversal speed part of the test.
async function reverseTab(user: ReturnType<typeof userEvent.setup>) {
  const clock = vi.spyOn(performance, "now").mockReturnValue(performance.now());
  try {
    await user.tab({ shift: true });
  } finally {
    clock.mockRestore();
  }
}

const line = (words: RegExp) => screen.queryByText(words);

test("a direct pointer move from the handoff opener can pick the Reviewer", async () => {
  const { user } = await open();
  const opener = await waitFor(() => {
    if (!screen.queryByRole("menu"))
      fireEvent.keyDown(
        screen.getByRole("button", { name: /Choose an Agent/ }),
        {
          key: "Enter",
        },
      );
    return screen.getByRole("menuitem", { name: "Hand off to Agent" });
  });
  fireEvent.pointerMove(opener, { pointerType: "mouse", clientX: 150 });
  fireEvent.pointerMove(opener, { pointerType: "mouse", clientX: 135 });
  fireEvent.click(opener);
  const reviewer = await screen.findByRole("menuitem", { name: /^Reviewer/ });
  const name = within(reviewer).getByText(/^Reviewer/);

  // The last move on the opener headed left. The next event lands directly
  // in its submenu on the right, as can happen when the window gets narrower.
  fireEvent.pointerOut(opener, {
    pointerType: "mouse",
    clientX: 280,
    relatedTarget: name,
  });
  fireEvent.pointerMove(name, { pointerType: "mouse", clientX: 280 });
  await user.click(screen.getByRole("menuitem", { name: /^Reviewer/ }));
  expect(
    await screen.findByText("Reviewer takes over with this message"),
  ).toBeTruthy();
});

test("picking shows who takes over and puts the cursor in the box; removing it keeps the words", async () => {
  const { user, box, pickReviewer, sendHandover, write } = await open();
  write(WORDS);
  await pickReviewer();
  expect(
    await screen.findByText("Reviewer takes over with this message"),
  ).toBeTruthy();
  await waitFor(() => expect(document.activeElement).toBe(box()));
  await user.click(screen.getByRole("button", { name: "Stay with Builder" }));
  expect(line(/takes over/)).toBeNull();
  expect(box().value).toBe(WORDS);
  expect(sendHandover).not.toHaveBeenCalled();
});

test("Send hands off once, and never as an ordinary message", async () => {
  const { box, pickReviewer, sendHandover, ordinary, write, enter } =
    await open();
  await pickReviewer();
  write(WORDS);
  enter();
  await waitFor(() => expect(box().value).toBe(""));
  expect(sendHandover).toHaveBeenCalledTimes(1);
  expect(sendHandover.mock.calls[0]![0]).toMatchObject({
    text: WORDS,
    timing: "after_turn",
    to: { agent_id: "mock-reviewer" },
  });
  expect(ordinary).not.toHaveBeenCalled();
});

test("a picked handoff keeps anchored comments for ordinary Send", async () => {
  const { user, box, pickReviewer, sendHandover, ordinary, write, enter } =
    await open();
  const comment = {
    source: "src/retry.ts:4",
    text: "Keep the original retry key.",
    record: null,
    code: {
      lineText: "charge(retryKey);",
      location: {
        source: { kind: "file", path: "src/retry.ts" },
        path: "src/retry.ts",
        revision: "viewed-revision",
        line: 4,
        side: "new",
      },
      recipient: null,
    },
  } as const;
  try {
    await pickReviewer();
    act(() => addQuote("c1", comment));
    write(WORDS);
    const send = screen.getByRole<HTMLButtonElement>("button", {
      name: "Send",
    });
    await waitFor(() => expect(send.disabled).toBe(false));
    enter();
    expect(
      await screen.findByText(/cancel the handoff and send them in this Chat/),
    ).toBeTruthy();
    expect(ordinary).not.toHaveBeenCalled();
    expect(sendHandover).not.toHaveBeenCalled();
    expect(box().value).toBe(WORDS);
    expect(
      within(screen.getByRole("list", { name: "Quotes" })).getByText(
        comment.text,
      ),
    ).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Stay with Builder" }));
    await waitFor(() => expect(line(/takes over/)).toBeNull());
    enter();
    await waitFor(() => expect(box().value).toBe(""));
    expect(ordinary).toHaveBeenCalledOnce();
    expect(ordinary.mock.calls[0]?.[1]).toContain(comment.text);
    expect(ordinary.mock.calls[0]?.[8]).toMatchObject({
      action: "send",
      lines: [comment.code],
    });
    expect(sendHandover).not.toHaveBeenCalled();
  } finally {
    act(() => clearQuotes("c1"));
  }
});

test.each(["picked", "waiting"] as const)(
  "Design comments cannot take over Send while a handoff is %s",
  async (phase) => {
    const { box, draft, enter, pickReviewer, sendHandover, write } = await open(
      phase === "waiting" ? { handover: handoverSituation("runs-on") } : {},
    );
    const carry = vi.fn(async () => {});
    const designChanges = vi
      .spyOn(designWaiting, "changed")
      .mockResolvedValue(() => {});
    let stopShowing: (() => void) | undefined;
    let stopTaking: (() => void) | undefined;
    act(() => {
      stopShowing = showBeside(draft, {
        chatId: "c1",
        artifactId: "the-design",
        versionId: "first-version",
        title: "Bag page",
      });
      stopTaking = takeWithWords(draft, carry, true);
    });
    try {
      if (phase === "picked") await pickReviewer();
      write(WORDS);
      enter();
      if (phase === "picked") {
        await waitFor(() => expect(sendHandover).toHaveBeenCalledOnce());
        expect(sendHandover.mock.calls[0]![0]).toMatchObject({ text: WORDS });
      } else {
        await screen.findByRole("button", { name: `Edit “${WORDS}”` });
        expect(sendHandover).not.toHaveBeenCalled();
      }
      expect(carry).not.toHaveBeenCalled();
      await waitFor(() => expect(box().value).toBe(""));
    } finally {
      act(() => {
        stopTaking?.();
        stopShowing?.();
      });
      designChanges.mockRestore();
    }
  },
);

test("Full access names the chosen Agent and stays with them when the next pick uses the same Harness", async () => {
  const { enter, pickAgent, pickReviewer, sendHandover, write } = await open({
    sameHarnessRecipients: true,
  });
  await pickReviewer();
  const permission = await screen.findByRole("button", {
    name: /^Permissions: Codex settings/,
  });
  fireEvent.keyDown(permission, { key: "Enter" });
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: /^Full access/ }),
  );
  const confirmation = await screen.findByRole("alertdialog", {
    name: "Allow full access?",
  });
  expect
    .soft(confirmation.textContent)
    .toContain("Reviewer could change files and run commands without asking");
  fireEvent.click(screen.getByRole("button", { name: "Allow full access" }));
  expect(
    await screen.findByRole("button", { name: /^Permissions: Full access/ }),
  ).toBeTruthy();

  await pickAgent(/^Security Expert/);
  expect
    .soft(
      screen.queryByRole("button", {
        name: /^Permissions: Codex settings/,
      }),
    )
    .toBeTruthy();
  write(WORDS);
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "Send" })).toHaveProperty(
      "disabled",
      false,
    ),
  );
  enter();
  await waitFor(() => expect(sendHandover).toHaveBeenCalledOnce());
  expect(sendHandover.mock.calls[0]![0].to).toMatchObject({
    agent_id: "mock-security",
    permission: "own",
  });
});

test.each([
  {
    name: "Security Expert",
    needs: {
      kind: "not_signed_in" as const,
      title: "Claude Code is signed out",
      blocks_send: true,
    },
    over: 0,
    reason: "Claude Code is signed out",
  },
  {
    name: "Reviewer",
    needs: undefined,
    over: 1240,
    reason: "1,240 characters too long for Reviewer",
  },
])(
  "the first destination preview prevents sending before $reason",
  async ({ name, needs, over, reason }) => {
    const release = deferred<void>();
    const plain = createMockChatClient({
      chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
    });
    const preview = vi.fn<NonNullable<ChatClient["previewHandover"]>>(
      async (input) => {
        await release.promise;
        const read = await plain.previewHandover!(input);
        return {
          ...read,
          ...(needs && { needs }),
          over,
          room: { ...read.room, over },
        };
      },
    );
    const { box, enter, ordinary, pickAgent, sendHandover, write } = await open(
      { preview },
    );

    write(WORDS);
    await pickAgent(new RegExp(`^${name}`));
    await waitFor(() => expect(preview).toHaveBeenCalled());
    const send = screen.getByRole<HTMLButtonElement>("button", {
      name: "Send",
    });
    expect(send.disabled).toBe(true);
    enter();
    expect(sendHandover).not.toHaveBeenCalled();
    expect(ordinary).not.toHaveBeenCalled();
    expect(box().value).toBe(WORDS);

    await act(async () => release.resolve());
    await screen.findByText(reason);
    expect(send.disabled).toBe(true);
    expect(sendHandover).not.toHaveBeenCalled();
  },
);

test("a checked handoff can send while the preview refreshes for new words", async () => {
  const release = deferred<void>();
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const preview = vi.fn<NonNullable<ChatClient["previewHandover"]>>(
    async (input) => {
      if (input.text) await release.promise;
      return plain.previewHandover!(input);
    },
  );
  const { enter, pickReviewer, sendHandover, user, write } = await open({
    preview,
  });
  await pickReviewer();
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  await screen.findByText("Sent with your message");
  await user.keyboard("{Escape}");

  write(WORDS);
  await waitFor(() =>
    expect(preview).toHaveBeenCalledWith(
      expect.objectContaining({ text: WORDS }),
    ),
  );
  enter();
  await waitFor(() => expect(sendHandover).toHaveBeenCalledTimes(1));
  await act(async () => release.resolve());
});

test("notes cannot go with a handoff: Send waits until they are gone", async () => {
  const { box, pickReviewer, write, enter, draft, sendHandover, ordinary } =
    await open();
  await pickReviewer();
  write(WORDS);
  act(() =>
    draft.hold([
      {
        note_id: "n1",
        board_id: "b1",
        body: "Charge once",
        color: null,
        changed: false,
        gone: false,
      },
    ]),
  );
  expect(
    await screen.findByText(
      "Notes can’t go with a handoff. Send or remove them first.",
    ),
  ).toBeTruthy();
  enter();
  expect(sendHandover).not.toHaveBeenCalled();
  expect(ordinary).not.toHaveBeenCalled();
  expect(box().value).toBe(WORDS);
  expect(draft.snapshot().notes).toEqual(["n1"]);

  act(() => draft.removeNote("n1"));
  enter();
  await waitFor(() => expect(sendHandover).toHaveBeenCalledTimes(1));
});

test("a failed send keeps the words and the pick, and says why", async () => {
  const { box, pickReviewer, write, enter } = await open({
    send: async () => {
      throw new ChatError("failed", "The Chat Host is not running.");
    },
  });
  await pickReviewer();
  write(WORDS);
  enter();
  // Said as every other send that failed is, above the box.
  expect((await screen.findByRole("alert")).textContent).toMatch(
    /send the message/,
  );
  expect(box().value).toBe(WORDS);
  expect(
    screen.getByRole("button", { name: "Stay with Builder" }),
  ).toBeTruthy();
});

test("while a Turn runs the message waits above the box, and Edit brings it back", async () => {
  const { user, box, pickReviewer, write, enter } = await open({
    working: true,
  });
  await pickReviewer();
  expect(
    await screen.findByText("Reviewer takes over after this turn"),
  ).toBeTruthy();
  write(WORDS);
  enter();
  const waiting = await screen.findByRole("region", {
    name: "Handoff to Reviewer",
  });
  expect(waiting.textContent).toContain(WORDS);
  expect(box().value).toBe("");
  await user.click(
    screen.getByRole("button", { name: "Edit in the message box" }),
  );
  await waitFor(() => expect(box().value).toBe(WORDS));
  expect(
    screen.queryByRole("region", { name: "Handoff to Reviewer" }),
  ).toBeNull();
  expect(line(/Reviewer takes over/)).toBeTruthy();
});

test.each([
  {
    name: "Claude Code",
    region: "Switch to Claude Code",
    handover: handoverSituation("runs-on", {
      from: { harness: SITUATION_PARTIES.builder.harness },
      to: { harness: SITUATION_PARTIES.switched.harness },
    }),
  },
  {
    name: "Reviewer",
    region: "Handoff to Reviewer",
    handover: handoverSituation("runs-on"),
  },
])(
  "the waiting composer names $name and keeps the follow-up behind the handoff",
  async ({ name, region, handover }) => {
    const { box, enter, sendHandover, write } = await open({ handover });
    const waiting = await screen.findByRole("region", {
      name: region,
    });
    expect.soft(box().placeholder).toBe(`Reply to ${name}…`);
    expect.soft(box().getAttribute("aria-label")).toBe(`Reply to ${name}…`);
    write("Check the audit log as well.");
    enter();
    expect(
      await within(waiting).findByRole("button", {
        name: "Edit “Check the audit log as well.”",
      }),
    ).toBeTruthy();
    expect(sendHandover).not.toHaveBeenCalled();
  },
);

test("a pending handoff leaves the outgoing question's answer prompt available", async () => {
  const question = {
    id: "retry-question",
    at: "2027-01-01T10:48:00Z",
    kind: "request",
    request: "question",
    title: "Builder is asking you",
    subject: "Which retry should Builder keep?",
    options: [],
    free_text: true,
    state: "pending",
  } satisfies TranscriptItem;
  const { box, enter, ordinary, sendHandover, write } = await open({
    handover: handoverSituation("queued"),
    question,
  });
  await screen.findByRole("group", { name: question.subject });
  expect(box().placeholder).toBe("Answer, or pick above");
  expect(box().getAttribute("aria-label")).toBe("Answer, or pick above");
  write("Keep the charge retry.");
  enter();
  expect(
    await screen.findByText("Answered · Keep the charge retry."),
  ).toBeTruthy();
  expect(ordinary).not.toHaveBeenCalled();
  expect(sendHandover).not.toHaveBeenCalled();
});

test("cancelling a waiting handoff returns the composer to Builder", async () => {
  const { box, enter, pickReviewer, user, write } = await open({
    working: true,
  });
  await pickReviewer();
  await screen.findByText("Reviewer takes over after this turn");
  write(WORDS);
  enter();
  const cancel = await screen.findByRole("button", {
    name: "Remove. Builder stays",
  });
  expect.soft(box().placeholder).toBe("Reply to Reviewer…");
  await user.click(cancel);
  await waitFor(() => expect(box().placeholder).toBe("Reply to Builder…"));
});

test("a guest's answer leaves Builder responsible for the handoff", async () => {
  const { pickReviewer, write, enter, ordinary } = await open({ guest: true });
  await pickReviewer();
  const words = "Reviewer takes over from Builder after this answer";
  expect(await screen.findByText(words)).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Stay with Builder" }),
  ).toBeTruthy();
  write(WORDS);
  enter();
  const waiting = await screen.findByRole("region", {
    name: "Handoff to Reviewer",
  });
  expect(waiting.textContent).toContain(words);
  expect(ordinary).not.toHaveBeenCalled();
});

test.each([
  [1, "Withdraws an unanswered Advice question."],
  [2, "Withdraws 2 unanswered Advice questions."],
])(
  "Take over now explains stopped work with %i Advice questions on keyboard focus",
  async (advice, withdrawal) => {
    const { user } = await open({
      handover: handoverSituation("queued", {
        would_stop: {
          turn: true,
          sub_agents: 1,
          background_tasks: 2,
          advice,
          stay_running: 0,
        },
      }),
    });
    const takeOver = await screen.findByRole("button", {
      name: "Take over now",
    });
    screen.getByRole("button", { name: "Edit in the message box" }).focus();
    await reverseTab(user);

    expect(document.activeElement).toBe(takeOver);
    expect((await screen.findByRole("tooltip")).textContent).toBe(
      `Stops Builder, a Sub-agent and 2 commands first. ${withdrawal} Edits and changes already made in outside services stay.`,
    );
  },
);

const GROUP_COMMAND = {
  id: "task",
  kind: "background_task",
  title: "Run the bank simulator",
  stoppable: false,
  stopping: false,
} satisfies HandoverOutstanding;
const GROUP_SUB_AGENT = {
  ...GROUP_COMMAND,
  id: "worker",
  kind: "sub_agent",
  title: "Check the refund path",
} satisfies HandoverOutstanding;
const SERVICE = {
  ...GROUP_COMMAND,
  id: "linear",
  kind: "service_change",
  title: "Linear",
} satisfies HandoverOutstanding;

function waitingForWork(
  outstanding: HandoverOutstanding[],
  harness = { id: "antigravity", name: "Antigravity" },
) {
  const queued = handoverSituation("queued");
  return handoverSituation("queued", {
    from: { ...queued.from, harness },
    running: false,
    outstanding,
  });
}

test("Stop them names Antigravity’s group and asks once while the service still holds the handoff", async () => {
  let confirmStop!: () => void;
  const beforeStopWork = new Promise<void>((resolve) => {
    confirmStop = resolve;
  });
  const { user, stopWork, sendHandover } = await open({
    handover: waitingForWork([GROUP_COMMAND, GROUP_SUB_AGENT, SERVICE]),
    beforeStopWork,
  });
  const warning =
    "Antigravity can only stop everything at once: Run the bank simulator, Check the refund path";
  const button = screen.getByRole("button", { name: "Stop them" });
  expect(button.getAttribute("aria-description")).toBe(warning);
  const edit = screen.getByRole("button", { name: "Edit in the message box" });
  edit.focus();
  await reverseTab(user);
  expect(document.activeElement).toBe(button);
  expect((await screen.findByRole("tooltip")).textContent).toBe(warning);
  await user.keyboard("{Enter}{Enter}");
  expect(stopWork.mock.calls).toEqual([["c1", "all"]]);
  expect(
    screen.getByRole("region", { name: "Handoff to Reviewer" }),
  ).toBeTruthy();
  await act(async () => confirmStop());
  expect(
    await screen.findByText("Reviewer takes over when Linear answers"),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Stop them" })).toBeNull();
  expect(sendHandover).not.toHaveBeenCalled();
});

test("one Antigravity helper still requires Stop them", async () => {
  const { user, stopWork } = await open({
    handover: waitingForWork([GROUP_COMMAND]),
  });
  const button = screen.getByRole("button", { name: "Stop them" });
  await user.hover(button);
  expect((await screen.findByRole("tooltip")).textContent).toBe(
    "Antigravity can only stop everything at once: Run the bank simulator",
  );
  await user.click(button);
  expect(stopWork.mock.calls).toEqual([["c1", "all"]]);
});

test.each([
  { kind: "service only", outstanding: [SERVICE] },
  {
    kind: "starting sub-agent",
    outstanding: [{ ...GROUP_SUB_AGENT, id: "starting" }],
  },
  {
    kind: "saving",
    outstanding: [GROUP_COMMAND, { ...SERVICE, kind: "saving" as const }],
  },
  {
    kind: "unconfirmed exit",
    outstanding: [GROUP_COMMAND, { ...SERVICE, kind: "program" as const }],
  },
  {
    kind: "unconfirmed message",
    outstanding: [GROUP_COMMAND, { ...SERVICE, kind: "message" as const }],
  },
])("group-only stop is unavailable for $kind", async ({ outstanding }) => {
  const { stopWork } = await open({ handover: waitingForWork(outstanding) });
  expect(screen.queryByRole("button", { name: /^Stop (it|them)$/ })).toBeNull();
  expect(stopWork).not.toHaveBeenCalled();
});

test("an ordinary individually stoppable task still stops on its own", async () => {
  const { user, stopWork } = await open({
    handover: waitingForWork([{ ...GROUP_COMMAND, stoppable: true }, SERVICE], {
      id: "codex",
      name: "Codex",
    }),
  });
  await user.click(screen.getByRole("button", { name: "Stop it" }));
  expect(stopWork.mock.calls).toEqual([["c1", GROUP_COMMAND.id]]);
  expect(
    await screen.findByText("Reviewer takes over when Linear answers"),
  ).toBeTruthy();
});

test("Take over now explains what keeps running on Antigravity", async () => {
  const queued = handoverSituation("queued");
  const { user, stop, takeOverNow, cancelHandover } = await open({
    working: true,
    handover: handoverSituation("queued", {
      from: {
        ...queued.from,
        harness: { id: "antigravity", name: "Antigravity" },
      },
      would_stop: {
        turn: true,
        sub_agents: 1,
        background_tasks: 1,
        advice: 0,
        stay_running: 2,
      },
    }),
  });
  const warning =
    "Stops Builder first. 2 Sub-agents or commands stay running. Use Stop them after the Turn ends. Edits and changes already made in outside services stay.";
  const button = screen.getByRole("button", { name: "Take over now" });
  expect(button.getAttribute("aria-description")).toBe(warning);
  const edit = screen.getByRole("button", { name: "Edit in the message box" });
  edit.focus();
  await reverseTab(user);
  expect(document.activeElement).toBe(button);
  expect((await screen.findByRole("tooltip")).textContent).toBe(warning);
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("tooltip")).toBeNull();
  expect(document.activeElement).toBe(button);
  expect(stop).not.toHaveBeenCalled();
  expect(takeOverNow).not.toHaveBeenCalled();
  expect(cancelHandover).not.toHaveBeenCalled();
  await user.tab();
  expect(document.activeElement).toBe(edit);
});

test("a message made too long holds Send until it is shortened", async () => {
  const LIMIT = 20;
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const { pickReviewer, sendHandover, write, enter } = await open({
    // The words count against what one message can carry.
    preview: async (input) => {
      const read = await plain.previewHandover!(input);
      const over = Math.max(0, input.text.length - LIMIT);
      return {
        ...read,
        room: { limit: LIMIT, used: input.text.length, over },
        over,
      };
    },
  });
  await pickReviewer();
  write(WORDS);
  expect(await screen.findByText(/characters too long/)).toBeTruthy();
  enter();
  expect(sendHandover).not.toHaveBeenCalled();

  write("Check it.");
  await waitFor(() => expect(line(/characters too long/)).toBeNull());
  enter();
  await waitFor(() => expect(sendHandover).toHaveBeenCalledTimes(1));
});

test("typing while the first preview waits checks only the latest draft after the pause", async () => {
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const initial = deferred<void>();
  const latest = deferred<void>();
  const preview = vi.fn<NonNullable<ChatClient["previewHandover"]>>(
    async (input) => {
      await (input.text ? latest.promise : initial.promise);
      const result = await plain.previewHandover!(input);
      return {
        ...result,
        sections: [
          {
            ...result.sections[0]!,
            id: "memory:match",
            body: input.text ? "Latest matching fact." : "First matching fact.",
          },
          ...result.sections,
        ],
      };
    },
  );
  const { enter, pickReviewer, sendHandover, user, write } = await open({
    preview,
  });
  await pickReviewer();
  await waitFor(() => expect(preview).toHaveBeenCalledOnce());
  vi.useFakeTimers();
  try {
    for (let length = 1; length <= 6; length += 1) {
      write("review".slice(0, length));
      await act(() => vi.advanceTimersByTimeAsync(150));
    }
    expect.soft(preview.mock.calls.map(([input]) => input.text)).toEqual([""]);
    enter();
    expect(sendHandover).not.toHaveBeenCalled();
    await act(() => vi.advanceTimersByTimeAsync(150));
    expect(preview.mock.calls.map(([input]) => input.text)).toEqual([
      "",
      "review",
    ]);
  } finally {
    vi.useRealTimers();
  }

  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  await act(async () => {
    initial.resolve();
    await preview.mock.results[0]?.value;
  });
  expect(screen.queryByText("First matching fact.")).toBeNull();
  expect(screen.getByText("Refreshing preview…")).toBeTruthy();
  await user.keyboard("{Escape}");
  enter();
  expect(sendHandover).not.toHaveBeenCalled();

  await act(async () => {
    latest.resolve();
    await preview.mock.results.at(-1)?.value;
  });
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  expect(screen.getByText("Latest matching fact.")).toBeTruthy();
  await user.keyboard("{Escape}");
  enter();
  await waitFor(() => expect(sendHandover).toHaveBeenCalledOnce());
  expect(sendHandover.mock.calls[0]![0].text).toBe("review");
});

test("the preview follows new words and ignores a late answer for an older draft", async () => {
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  let releaseOutdated: () => void = () => {};
  const outdated = new Promise<void>((resolve) => {
    releaseOutdated = resolve;
  });
  const preview = vi.fn<NonNullable<ChatClient["previewHandover"]>>(
    async (input) => {
      if (input.text === "Check charges") await outdated;
      const result = await plain.previewHandover!(input);
      const fact =
        input.text === "Check refund"
          ? "Refunds are retried."
          : "Charges are batched.";
      const first = result.sections[0]!;
      return {
        ...result,
        sections: input.text
          ? [
              { ...first, id: "memory:match", title: "Saved fact", body: fact },
              ...result.sections,
            ]
          : result.sections,
      };
    },
  );
  const { user, pickReviewer, write } = await open({ preview });
  await pickReviewer();
  await waitFor(() =>
    expect(preview).toHaveBeenCalledWith(expect.objectContaining({ text: "" })),
  );
  write("Check charges");
  await waitFor(() =>
    expect(preview).toHaveBeenCalledWith(
      expect.objectContaining({ text: "Check charges" }),
    ),
  );
  const oldReply = preview.mock.results.at(-1)?.value;
  write("Check refund");
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  expect(await screen.findByText("Refunds are retried.")).toBeTruthy();
  await act(async () => {
    releaseOutdated();
    await oldReply;
  });
  expect(screen.getByText("Refunds are retried.")).toBeTruthy();
  expect(screen.queryByText("Charges are batched.")).toBeNull();
});

test("an empty excerpt keeps its editor available after the preview rejects it", async () => {
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const preview = vi.fn<NonNullable<ChatClient["previewHandover"]>>(
    async (input) => {
      if (
        input.edits.some((edit) => edit.action === "text" && !edit.text.trim())
      )
        throw new ChatError(
          "failed",
          "Remove the excerpt instead of emptying it.",
        );
      return plain.previewHandover!(input);
    },
  );
  const { enter, pickReviewer, sendHandover, user, write } = await open({
    preview,
  });
  await pickReviewer();
  write(WORDS);
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  await user.click(
    await screen.findByRole("button", { name: /^Your request/ }),
  );
  const excerpt = () =>
    screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Your request" });
  fireEvent.change(excerpt(), { target: { value: "" } });
  await waitFor(() =>
    expect(preview).toHaveBeenCalledWith(
      expect.objectContaining({
        edits: [{ action: "text", id: "message:request", text: "" }],
      }),
    ),
  );
  expect(excerpt().value).toBe("");
  expect(
    screen.getByText("Remove the excerpt instead of emptying it."),
  ).toBeTruthy();
  expect(screen.queryByText("Reviewer can also open")).toBeNull();
  await user.keyboard("{Escape}");
  enter();
  expect(sendHandover).not.toHaveBeenCalled();

  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  if (!screen.queryByRole("textbox", { name: "Your request" }))
    await user.click(screen.getByRole("button", { name: /^Your request/ }));
  fireEvent.change(excerpt(), {
    target: { value: "Make only the charge retry safe." },
  });
  await screen.findByText("Reviewer can also open");
  await user.keyboard("{Escape}");
  enter();
  await waitFor(() => expect(sendHandover).toHaveBeenCalledOnce());
  expect(sendHandover.mock.calls[0]![0].edits).toEqual([
    {
      action: "text",
      id: "message:request",
      text: "Make only the charge retry safe.",
    },
  ]);
});

test("earlier files and Whiteboard notes are listed without offering to add them", async () => {
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const preview = vi.fn<NonNullable<ChatClient["previewHandover"]>>(
    async (input) => {
      const result = await plain.previewHandover!(input);
      const template = result.sections[0]!;
      return {
        ...result,
        left_out: [
          ...result.left_out,
          {
            why: "not_copied",
            section: {
              ...template,
              id: "attachment:request:0",
              kind: "attachment",
              title: "earlier-file.txt",
              body: "",
            },
          },
          {
            why: "not_copied",
            section: {
              ...template,
              id: "note:request:0",
              kind: "whiteboard",
              title: "Whiteboard note",
              body: "",
            },
          },
        ],
      };
    },
  );
  const { pickReviewer, user } = await open({ preview });
  await pickReviewer();
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  await user.click(
    await screen.findByRole("button", {
      name: "3 earlier messages are left out",
    }),
  );
  expect.soft(screen.queryByText("earlier-file.txt")).toBeTruthy();
  expect.soft(screen.queryByText("Whiteboard note")).toBeTruthy();
  expect.soft(screen.getAllByRole("button", { name: /^Add / })).toHaveLength(1);
  await user.click(
    screen.getByRole("button", {
      name: "Add “The first write now records its key.”",
    }),
  );
  await waitFor(() =>
    expect(preview).toHaveBeenCalledWith(
      expect.objectContaining({
        edits: [{ action: "include", id: "message:earlier" }],
      }),
    ),
  );
});

test("a shortened omission list explains that it does not show every earlier message", async () => {
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const { user, pickReviewer } = await open({
    preview: async (input) => ({
      ...(await plain.previewHandover!(input)),
      more_left_out: true,
    }),
  });
  await pickReviewer();
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  await screen.findByText("Sent with your message");

  await user.click(
    screen.getByRole("button", { name: "Earlier messages are left out" }),
  );
  expect(screen.getByText("Some older messages aren’t listed.")).toBeTruthy();
  expect(
    screen.getByRole("button", {
      name: "Add “The first write now records its key.”",
    }),
  ).toBeTruthy();
});

test("the previewed account can receive the first Send without a separate confirmation", async () => {
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const review = { harness: "codex", identity: "synthetic-alpha" };
  const { user, box, enter, pickReviewer, sendHandover, write } = await open({
    preview: async (input) => {
      const result = await plain.previewHandover!(input);
      return {
        ...result,
        to: { ...result.to, account: "QA Alpha" },
        account_review: review,
      };
    },
  });
  await pickReviewer();
  write(WORDS);
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  expect(await screen.findByText("Account: QA Alpha")).toBeTruthy();
  expect(sendHandover).not.toHaveBeenCalled();
  await user.keyboard("{Escape}");
  enter();
  await waitFor(() => expect(box().value).toBe(""));
  expect(sendHandover).toHaveBeenCalledOnce();
  expect(sendHandover.mock.calls[0]![0]).toMatchObject({
    text: WORDS,
    account_review: review,
  });
  expect(screen.queryByRole("button", { name: "Review account" })).toBeNull();
});

test("a changed account keeps the draft and requires another review and Send", async () => {
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const alpha = { harness: "codex", identity: "synthetic-alpha" };
  const beta = { harness: "codex", identity: "synthetic-beta" };
  let shown: typeof alpha | null = alpha;
  let active = alpha;
  let checks = 0;
  const { box, user, enter, pickReviewer, write, sendHandover, ordinary } =
    await open({
      preview: async (input) => {
        const result = await plain.previewHandover!(input);
        if (!shown) return result;
        return {
          ...result,
          to: {
            ...result.to,
            account: shown === alpha ? "QA Alpha" : "QA Beta",
          },
          account_review: shown,
        };
      },
      refreshHarnessTarget: async (harness, options) => {
        if (options?.force && options.withUsage) {
          checks++;
          shown = checks === 1 ? null : active;
        }
        return plain.refreshHarnessTarget!(harness, options);
      },
      send: async (input) => {
        if (input.account_review?.identity !== active.identity)
          throw new ChatError(
            "handover_account_changed",
            "The account changed.",
          );
        return "sent";
      },
    });
  const allowFullAccess = async () => {
    fireEvent.keyDown(
      await screen.findByRole("button", {
        name: /^Permissions: Codex settings/,
      }),
      { key: "Enter" },
    );
    fireEvent.click(
      await screen.findByRole("menuitemradio", { name: /^Full access/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Allow full access" }),
    );
  };

  await pickReviewer();
  write(WORDS);
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  expect(await screen.findByText("Account: QA Alpha")).toBeTruthy();
  await user.keyboard("{Escape}");
  await allowFullAccess();
  active = beta;
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "Send" })).toHaveProperty(
      "disabled",
      false,
    ),
  );
  enter();

  await waitFor(() => expect(sendHandover).toHaveBeenCalledOnce());
  expect(sendHandover.mock.calls[0]![0]).toMatchObject({
    text: WORDS,
    to: { agent_id: "mock-reviewer", permission: "full-access" },
    account_review: alpha,
  });
  const check = await screen.findByRole("button", { name: "Check account" });
  expect(box().value).toBe(WORDS);
  expect(screen.getByRole("button", { name: "Send" })).toHaveProperty(
    "disabled",
    true,
  );
  expect(
    screen.queryByRole("button", { name: /^Permissions: Full access/ }),
  ).toBeNull();
  enter();
  expect(sendHandover).toHaveBeenCalledOnce();

  await user.click(check);
  const review = await screen.findByRole("button", { name: "Review account" });
  expect(screen.getByRole("button", { name: "Send" })).toHaveProperty(
    "disabled",
    true,
  );
  await user.click(review);
  expect(await screen.findByText("Account: QA Beta")).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(sendHandover).toHaveBeenCalledOnce();
  await allowFullAccess();
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "Send" })).toHaveProperty(
      "disabled",
      false,
    ),
  );
  enter();
  await waitFor(() => expect(box().value).toBe(""));
  expect(sendHandover).toHaveBeenCalledTimes(2);
  expect(sendHandover.mock.calls[1]![0]).toMatchObject({
    text: WORDS,
    to: { agent_id: "mock-reviewer", permission: "full-access" },
    account_review: beta,
  });
  expect(ordinary).not.toHaveBeenCalled();
});

test("the preview identifies different service choices and checks it could not make", async () => {
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const { user, pickReviewer } = await open({
    preview: async (input) => {
      const result = await plain.previewHandover!(input);
      return {
        ...result,
        access: {
          folder: null,
          records: null,
          terminals: null,
          services: [
            {
              connector: "mail",
              name: "Mail",
              state: "signed_out",
              choices: {
                read: "allow",
                send: "ask",
                change: null,
                delete: "block",
              },
            },
          ],
          unknown: [
            {
              kind: "harness_tools",
              sentence: "Harness tools could not be checked.",
            },
          ],
        },
      };
    },
  });
  await pickReviewer();
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  const access = await screen.findByRole("region", {
    name: "Reviewer can also open",
  });
  expect(screen.queryByText(/^Account: /)).toBeNull();
  expect(access.textContent).toContain(
    "Read: Allow · Send: Ask · Delete: Block",
  );
  expect(access.textContent).toContain("Signed out");
  expect(access.textContent).toContain(
    "Couldn’t check folder, linked records or terminals.",
  );
  expect(access.textContent).toContain("Harness tools could not be checked.");
});

test("opening the preview while a new draft is checked does not show the old facts", async () => {
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  let refreshed: () => void = () => {};
  const waiting = new Promise<void>((resolve) => {
    refreshed = resolve;
  });
  const preview = vi.fn<NonNullable<ChatClient["previewHandover"]>>(
    async (input) => {
      if (input.text) await waiting;
      const result = await plain.previewHandover!(input);
      const first = result.sections[0]!;
      return {
        ...result,
        sections: [
          {
            ...first,
            id: "memory:match",
            body: input.text ? "New matching fact." : "Old matching fact.",
          },
          ...result.sections,
        ],
      };
    },
  );
  const { user, pickReviewer, write } = await open({ preview });
  await pickReviewer();
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  await screen.findByText("Old matching fact.", {}, { timeout: 2000 });
  await user.keyboard("{Escape}");

  write("Check the refunds.");
  await user.click(screen.getByRole("button", { name: "What Reviewer gets" }));
  expect(screen.getByText("Refreshing preview…")).toBeTruthy();
  expect(screen.queryByText("Old matching fact.")).toBeNull();
  await act(async () => {
    refreshed();
  });
  expect(
    await screen.findByText("New matching fact.", {}, { timeout: 2000 }),
  ).toBeTruthy();
});

test.each([
  { kind: "chat", id: "c1" },
  { kind: "ticket", id: "T-CK42" },
] as const)(
  "a terminal for $kind that becomes visible refreshes the access list",
  async (owner) => {
    const plain = createMockChatClient({
      chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
    });
    let visible = false;
    const { user, pickReviewer } = await open({
      links: [
        {
          kind: "ticket",
          id: "ticket-uuid",
          reference: "T-CK42",
          title: "Check retries",
          status: "Todo",
        },
      ],
      preview: async (input) => {
        const result = await plain.previewHandover!(input);
        return {
          ...result,
          access: {
            ...result.access,
            terminals: visible
              ? [
                  {
                    id: "term",
                    title: "Retry logs",
                    shell_name: "sh",
                    running: true,
                  },
                ]
              : [],
          },
        };
      },
    });
    await pickReviewer();
    await user.click(
      screen.getByRole("button", { name: "What Reviewer gets" }),
    );
    await screen.findByRole("region", { name: "Reviewer can also open" });
    expect(screen.queryByText("Retry logs")).toBeNull();
    act(() => {
      visible = true;
      notifyOwnerTerminalsChanged(owner);
    });
    expect(
      await screen.findByText("Retry logs", {}, { timeout: 2000 }),
    ).toBeTruthy();
  },
);

test("a refused handoff keeps quoted and mentioned records in the draft", async () => {
  const plain = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Retry" }) }],
  });
  const preview = vi.fn(plain.previewHandover!);
  const refuse = deferred<void>();
  const { addLink, box, draft, pickReviewer, sendHandover, user } = await open({
    preview,
    send: async () => {
      await refuse.promise;
      throw new ChatError("failed", "The destination is unavailable.");
    },
  });
  const record = {
    kind: "ticket" as const,
    id: "mentioned-ticket",
    title: "Retry behavior",
    reference: "T-QA7",
    status: "Todo",
  };
  const quoted = { kind: "document" as const, id: "quoted-document" };
  try {
    await pickReviewer();
    act(() => {
      draft.setText(record.reference, [
        { kind: "record", start: 0, end: 5, text: record.reference, record },
      ]);
      addQuote("c1", {
        source: "QA notes",
        text: "Retry once.",
        record: quoted,
      });
    });
    const send = screen.getByRole<HTMLButtonElement>("button", {
      name: "Send",
    });
    await waitFor(() => expect(send.disabled).toBe(false));
    await user.click(send);
    await waitFor(() => expect(sendHandover).toHaveBeenCalledTimes(1));
    expect(addLink).not.toHaveBeenCalled();
    const expected = {
      text: "> From QA notes:\n> Retry once.\n\nT-QA7",
      links: [{ kind: "ticket", id: record.id }, quoted],
    };
    expect(sendHandover).toHaveBeenCalledWith(
      expect.objectContaining(expected),
    );
    await waitFor(() =>
      expect(preview).toHaveBeenCalledWith(expect.objectContaining(expected)),
    );
    await act(async () => refuse.resolve());
    expect(box().value).toBe(record.reference);
  } finally {
    await act(async () => {
      refuse.resolve();
      clearQuotes("c1");
    });
  }
});
